#![cfg(unix)]

//! Lot D1 — mode `--simulation` du moteur (dry-run), docs/plan-dry-run.md.
//!
//! Critères couverts côté moteur : CA1 (arborescence strictement identique
//! avant/après, historique et fichiers cachés inclus), CA2 (événements
//! « action » avec chemins exacts, renommage sur conflit « renommer » et
//! suppressions miroir compris), CA3 (code de retour identique simulation /
//! réel pour tout échec détectable SANS écrire — une simulation suppose que
//! les écritures réussiraient : permissions en écriture, disque plein et
//! stockage défaillant ne sont pas détectés), CA6 (verrou de destination pris pendant
//! toute la simulation), CA7 (`verifier --simulation` refusé code 64 ;
//! `deplacer --simulation` n'a pas supprimé la source et a émis l'action),
//! CA8 (miroir : question posée, suppressions émises non exécutées, refus =
//! aucune action). S'y ajoutent les backups orphelins en simulation (choix 8
//! du plan : question posée, actions « aurait fait », rien exécuté) et la
//! combinaison `--liste` (acceptée, documentée).
//!
//! Invariant tested : en `--simulation`, aucune écriture persistante hors
//! fichiers de verrou (seul effet de bord accepté, choix 4 du plan).
//!
//! Preuve rouge : sur le moteur sans `--simulation`, chaque scénario échoue
//! (option inconnue → code 64, aucun événement « fin » observable, message
//! de refus absent).

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

/// Délai maximal d'observation d'un événement attendu (large : seul un
/// dépassement est un échec, avec message explicite listant les lignes).
const DUREE_EVENEMENT: Duration = Duration::from_secs(30);
/// Délai maximal pour une opération rapide.
const DUREE_RAPIDE: Duration = Duration::from_secs(30);
/// Délai maximal pour une opération lente (copie limitée en débit).
const DUREE_LENTE: Duration = Duration::from_secs(90);

struct BacASable {
    racine: PathBuf,
}

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let numero = COMPTEUR.fetch_add(1, Ordering::Relaxed);
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-simulation-{}-{}-{}",
            std::process::id(),
            numero,
            nom
        ));
        fs::create_dir_all(&racine).expect("création du bac à sable");
        for sous_dossier in ["home", "data", "config", "runtime"] {
            fs::create_dir_all(racine.join(sous_dossier)).expect("création des dossiers XDG");
        }
        Self { racine }
    }

    fn chemin(&self) -> &Path {
        &self.racine
    }
}

impl Drop for BacASable {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.racine);
    }
}

fn ecrire(chemin: &Path, contenu: &[u8]) {
    fs::create_dir_all(chemin.parent().expect("parent du fichier")).expect("création du parent");
    fs::write(chemin, contenu).expect("écriture du fichier de test");
}

/// Fichier de `mio` Mio au contenu déterministe.
fn ecrire_gros(chemin: &Path, mio: usize) {
    let mut donnees = Vec::with_capacity(mio * 1024 * 1024);
    for i in 0..mio {
        let octet = b'A' + (i as u8) % 26;
        donnees.extend_from_slice(&[octet; 1024 * 1024]);
    }
    ecrire(chemin, &donnees);
}

fn commande(bac: &BacASable) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mimicopy-moteur"));
    cmd.env("HOME", bac.chemin().join("home"))
        .env("XDG_DATA_HOME", bac.chemin().join("data"))
        .env("XDG_CONFIG_HOME", bac.chemin().join("config"))
        .env("XDG_RUNTIME_DIR", bac.chemin().join("runtime"))
        .env_remove("CS_TEST_CORROMPRE")
        .env_remove("CS_TEST_TOUJOURS")
        .env_remove("CS_TEST_DIRECT")
        .env_remove("CS_TEST_ECHEC_REPRISE")
        .env_remove("CS_TEST_CONFLIT_BRUT");
    cmd
}

/// Exécute le moteur et capture stdout/stderr (cas sans événements à
/// piloter : refus code 64 notamment).
fn executer_sortie(bac: &BacASable, args: &[&str]) -> Output {
    commande(bac)
        .args(args)
        .output()
        .expect("exécution du moteur")
}

/// Un moteur lancé, piloté par ses événements JSON lus en continu (même
/// harnais que verrou.rs).
struct Moteur {
    enfant: Child,
    stdin: ChildStdin,
    rx: Receiver<(Instant, String)>,
    journal: Arc<Mutex<Vec<(Instant, String)>>>,
    stderr: Arc<Mutex<String>>,
    fils: Vec<JoinHandle<()>>,
}

impl Moteur {
    fn lancer(bac: &BacASable, args: &[&str]) -> Self {
        Self::lancer_env(bac, args, &[])
    }

    fn lancer_env(bac: &BacASable, args: &[&str], envs: &[(&str, &str)]) -> Self {
        let mut cmd = commande(bac);
        for (cle, valeur) in envs {
            cmd.env(cle, valeur);
        }
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut enfant = cmd.spawn().expect("lancement du moteur");
        let stdin = enfant.stdin.take().expect("stdin du moteur");
        let stdout = enfant.stdout.take().expect("stdout du moteur");
        let stderr = enfant.stderr.take().expect("stderr du moteur");
        let journal = Arc::new(Mutex::new(Vec::new()));
        let erreurs = Arc::new(Mutex::new(String::new()));
        let (tx, rx) = channel::<(Instant, String)>();
        let j = Arc::clone(&journal);
        let fil_stdout = thread::spawn(move || {
            for ligne in BufReader::new(stdout).lines() {
                let Ok(ligne) = ligne else { break };
                let instant = Instant::now();
                j.lock().unwrap().push((instant, ligne.clone()));
                if tx.send((instant, ligne)).is_err() {
                    break;
                }
            }
        });
        let e = Arc::clone(&erreurs);
        let fil_stderr = thread::spawn(move || {
            for ligne in BufReader::new(stderr).lines() {
                let Ok(ligne) = ligne else { break };
                e.lock().unwrap().push_str(&ligne);
                e.lock().unwrap().push('\n');
            }
        });
        Moteur {
            enfant,
            stdin,
            rx,
            journal,
            stderr: erreurs,
            fils: vec![fil_stdout, fil_stderr],
        }
    }

    fn journal_texte(&self) -> String {
        let lignes: Vec<String> = self
            .journal
            .lock()
            .unwrap()
            .iter()
            .map(|(_, l)| l.clone())
            .collect();
        format!(
            "{}\nstderr:\n{}",
            lignes.join("\n"),
            self.stderr.lock().unwrap()
        )
    }

    fn attendre_sur(
        &mut self,
        description: &str,
        timeout: Duration,
        predicat: impl Fn(&str) -> bool,
    ) -> (Instant, String) {
        let limite = Instant::now() + timeout;
        loop {
            let maintenant = Instant::now();
            if maintenant >= limite {
                panic!(
                    "« {} » non observé en {:?} ; lignes reçues :\n{}",
                    description,
                    timeout,
                    self.journal_texte()
                );
            }
            match self.rx.recv_timeout(limite - maintenant) {
                Ok((t, ligne)) => {
                    if predicat(&ligne) {
                        return (t, ligne);
                    }
                }
                Err(_) => panic!(
                    "« {} » non observé en {:?} ; lignes reçues :\n{}",
                    description,
                    timeout,
                    self.journal_texte()
                ),
            }
        }
    }

    fn attendre_motif(&mut self, motif: &str, timeout: Duration) -> (Instant, String) {
        self.attendre_sur(&format!("motif {:?}", motif), timeout, |l| {
            l.contains(motif)
        })
    }

    fn a_fini(&self) -> bool {
        self.journal
            .lock()
            .unwrap()
            .iter()
            .any(|(_, l)| l.contains("\"t\":\"fin\"") || l.contains("\"t\":\"erreur\""))
    }

    fn journal_contient(&self, motif: &str) -> bool {
        self.journal
            .lock()
            .unwrap()
            .iter()
            .any(|(_, l)| l.contains(motif))
    }

    fn envoyer(&mut self, commande: &str) {
        writeln!(self.stdin, "{}", commande).expect("écriture sur stdin du moteur");
        self.stdin.flush().expect("flush de stdin du moteur");
    }

    fn attendre_sortie(&mut self, timeout: Duration) -> i32 {
        let limite = Instant::now() + timeout;
        loop {
            if let Ok(Some(statut)) = self.enfant.try_wait() {
                return statut.code().unwrap_or(-1);
            }
            if Instant::now() >= limite {
                let _ = self.enfant.kill();
                panic!(
                    "moteur toujours vivant après {:?} ; lignes reçues :\n{}",
                    timeout,
                    self.journal_texte()
                );
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn attendre_fin(&mut self, timeout: Duration) -> (Instant, String, i32) {
        let (t, ligne) = self.attendre_sur("événement final", timeout, |l| {
            l.contains("\"t\":\"fin\"") || l.contains("\"t\":\"erreur\"")
        });
        let code = self.attendre_sortie(timeout);
        for fil in self.fils.drain(..) {
            let _ = fil.join();
        }
        (t, ligne, code)
    }
}

impl Drop for Moteur {
    fn drop(&mut self) {
        let _ = self.enfant.kill();
        let _ = self.enfant.wait();
    }
}

/// Valeur numérique d'un champ d'une ligne d'événement (« "cle":123 »).
fn champ_n(ligne: &str, cle: &str) -> Option<u64> {
    let marqueur = format!("\"{}\":", cle);
    let reste = ligne.split(&marqueur).nth(1)?;
    let chiffres: String = reste.chars().take_while(|c| c.is_ascii_digit()).collect();
    chiffres.parse().ok()
}

/// Valeur chaîne d'un champ d'une ligne d'événement (« "cle":"valeur" »).
fn champ_s(ligne: &str, cle: &str) -> Option<String> {
    let marqueur = format!("\"{}\":\"", cle);
    let reste = ligne.split(&marqueur).nth(1)?;
    let fin = reste.find('"')?;
    Some(reste[..fin].to_string())
}

/// Première ligne du journal portant un événement « action » du type donné.
fn ligne_action(journal: &str, type_action: &str) -> Option<String> {
    let motif = format!("\"action\":\"{}\"", type_action);
    journal
        .lines()
        .find(|l| l.contains("\"t\":\"action\"") && l.contains(&motif))
        .map(String::from)
}

/// Instantané récursif de l'arborescence (chemin relatif → contenu, liens
/// symboliques inclus). Le dossier `runtime/` est EXCLU : il ne contient que
/// les fichiers de verrou, seul effet de bord accepté en simulation
/// (choix 4 du plan, vérifié par CA6).
fn instantane(racine: &Path) -> Vec<(String, Vec<u8>)> {
    let mut entries = Vec::new();
    let mut pile = vec![racine.to_path_buf()];
    while let Some(dossier) = pile.pop() {
        let Ok(lecteur) = fs::read_dir(&dossier) else {
            continue;
        };
        for entree in lecteur.flatten() {
            let chemin = entree.path();
            let rel = chemin
                .strip_prefix(racine)
                .expect("préfixe du bac")
                .to_string_lossy()
                .into_owned();
            if rel == "runtime" || rel.starts_with("runtime/") {
                continue;
            }
            let meta = fs::symlink_metadata(&chemin).expect("métadonnées de l'instantané");
            if meta.is_dir() {
                entries.push((format!("{}/", rel), Vec::new()));
                pile.push(chemin);
            } else if meta.file_type().is_symlink() {
                let cible = fs::read_link(&chemin).expect("lecture du lien");
                entries.push((rel, format!("lien:{}", cible.display()).into_bytes()));
            } else {
                entries.push((rel, fs::read(&chemin).expect("lecture de l'instantané")));
            }
        }
    }
    entries.sort();
    entries
}

// ---------------------------------------------------------------------------
// CA1 — aucune trace laissée par la simulation.
// ---------------------------------------------------------------------------

#[test]
fn ca1_simulation_ne_laisse_aucune_trace() {
    let bac = BacASable::nouveau("ca1");
    // Source : fichier, fichier CACHÉ, sous-dossier, lien symbolique.
    let src = bac.chemin().join("src");
    ecrire(&src.join("rapport.txt"), b"contenu\n");
    ecrire(&src.join(".cache"), b"cache\n");
    ecrire(&src.join("sous/donnees.bin"), &[b'D'; 4096]);
    std::os::unix::fs::symlink("rapport.txt", src.join("lien")).expect("lien de test");
    // Destination avec de l'existant (dont un fichier caché) : la politique
    // « ecraser » devrait le remplacer en mode réel.
    let dest = bac.chemin().join("dest");
    ecrire(&dest.join("rapport.txt"), b"ANCIEN\n");
    ecrire(&dest.join(".cache"), b"ANCIEN CACHE\n");
    ecrire(&dest.join("existant.txt"), b"existant\n");

    let avant = instantane(bac.chemin());

    // Simulation SANS --historique : l'historique par défaut
    // ($XDG_DATA_HOME/mimicopy/historique/) ne doit pas être créé.
    let dest_s = dest.to_str().expect("chemin UTF-8");
    let mut args: Vec<String> = vec![
        "copier".into(),
        "--simulation".into(),
        "--conflit".into(),
        "ecraser".into(),
        "--vers".into(),
        dest_s.into(),
        "--".into(),
    ];
    for nom in ["rapport.txt", ".cache", "sous", "lien"] {
        args.push(src.join(nom).to_str().expect("chemin UTF-8").into());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut m = Moteur::lancer(&bac, &refs);
    let (_, ligne_fin, code) = m.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code, 0, "échec de la simulation :\n{}", m.journal_texte());
    assert!(
        ligne_fin.contains("\"resultat\":\"ok\""),
        "la simulation nominale doit réussir :\n{}",
        m.journal_texte()
    );
    // Des actions ont bien été émises (copies + lien simulés)…
    assert!(
        m.journal_contient("\"t\":\"action\""),
        "des événements « action » sont attendus :\n{}",
        m.journal_texte()
    );
    // … et l'arborescence est STRICTEMENT identique (contenus compris).
    let apres = instantane(bac.chemin());
    assert_eq!(
        avant, apres,
        "la simulation a laissé des traces dans l'arborescence"
    );
    // L'historique par défaut n'a pas été créé.
    assert!(
        !bac.chemin().join("data/mimicopy").exists(),
        "l'historique par défaut ne doit pas être créé en simulation"
    );
    // Ni backup, ni temporaire, ni fichier copié dans la destination.
    for entree in fs::read_dir(&dest).expect("lecture de la destination") {
        let nom = entree
            .expect("entrée")
            .file_name()
            .to_string_lossy()
            .into_owned();
        assert!(
            !nom.contains(".mimicopy-backup-") && !nom.ends_with(".mimicopy-tmp"),
            "fichier interne créé en simulation : {}",
            nom
        );
    }
    assert!(
        !dest.join("sous").exists(),
        "le dossier ne doit pas être créé"
    );
    assert!(!dest.join("lien").exists(), "le lien ne doit pas être créé");
    assert_eq!(
        fs::read(dest.join("rapport.txt")).unwrap(),
        b"ANCIEN\n",
        "le fichier existant ne doit pas être écrasé"
    );
}

// ---------------------------------------------------------------------------
// CA2 — événements « action » avec chemins exacts.
// ---------------------------------------------------------------------------

#[test]
fn ca2_actions_emises_avec_chemins_exacts() {
    let bac = BacASable::nouveau("ca2");
    let src = bac.chemin().join("src/fichier.txt");
    ecrire(&src, b"nouveau\n");
    let dest = bac.chemin().join("dest");
    ecrire(&dest.join("fichier.txt"), b"ancien\n");
    let hist = bac.chemin().join("historique");

    // Conflit « renommer » : l'action doit porter le nom renommé exact.
    let src_s = src.to_str().expect("chemin UTF-8");
    let dest_s = dest.to_str().expect("chemin UTF-8");
    let hist_s = hist.to_str().expect("chemin UTF-8");
    let mut m = Moteur::lancer(
        &bac,
        &[
            "copier",
            "--simulation",
            "--conflit",
            "renommer",
            "--historique",
            hist_s,
            "--id",
            "ca2",
            "--vers",
            dest_s,
            "--",
            src_s,
        ],
    );
    let (_, _, code) = m.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code, 0, "échec :\n{}", m.journal_texte());
    let journal = m.journal_texte();
    let renom = dest.join("fichier (2).txt");
    let ligne = ligne_action(&journal, "renommer")
        .unwrap_or_else(|| panic!("action « renommer » attendue :\n{}", journal));
    assert!(
        ligne.contains(&format!("\"source\":\"{}\"", src_s)),
        "source exacte attendue dans : {}",
        ligne
    );
    assert!(
        ligne.contains(&format!(
            "\"destination\":\"{}\"",
            renom.to_str().expect("chemin UTF-8")
        )),
        "destination renommée exacte attendue dans : {}",
        ligne
    );
    // L'empreinte de l'action est celle du fichier « copié » (événement
    // « fichier » de la même opération).
    let empreinte_action = champ_s(&ligne, "empreinte").expect("empreinte de l'action");
    let ligne_fichier = journal
        .lines()
        .find(|l| l.contains("\"t\":\"fichier\"") && l.contains("fichier (2).txt"))
        .expect("événement fichier du renommage");
    assert_eq!(
        champ_s(ligne_fichier, "h_src").as_deref(),
        Some(empreinte_action.as_str()),
        "l'empreinte de l'action doit être celle de la copie simulée"
    );
    // Rien n'a été écrit.
    assert!(!renom.exists(), "le fichier renommé ne doit pas exister");
    assert_eq!(
        fs::read(dest.join("fichier.txt")).unwrap(),
        b"ancien\n",
        "l'existant ne doit pas être touché"
    );
    assert!(
        !hist.exists(),
        "aucun historique ne doit être écrit en simulation"
    );

    // Miroir : suppressions émises avec chemins exacts, non exécutées.
    let bac2 = BacASable::nouveau("ca2-miroir");
    let srcdir = bac2.chemin().join("srcdir");
    ecrire(&srcdir.join("a.txt"), b"aa\n");
    let dest2 = bac2.chemin().join("dest");
    ecrire(&dest2.join("srcdir/a.txt"), b"ANCIEN\n");
    ecrire(&dest2.join("srcdir/b.txt"), b"en trop\n");
    let hist2 = bac2.chemin().join("historique");
    let mut m2 = Moteur::lancer(
        &bac2,
        &[
            "copier",
            "--simulation",
            "--miroir",
            "--conflit",
            "ecraser",
            "--historique",
            hist2.to_str().expect("chemin UTF-8"),
            "--id",
            "ca2m",
            "--vers",
            dest2.to_str().expect("chemin UTF-8"),
            "--",
            srcdir.to_str().expect("chemin UTF-8"),
        ],
    );
    m2.attendre_motif("\"q\":\"miroir\"", DUREE_EVENEMENT);
    m2.envoyer("miroir oui");
    let (_, ligne_fin2, code2) = m2.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code2, 0, "échec :\n{}", m2.journal_texte());
    let journal2 = m2.journal_texte();
    let ligne = ligne_action(&journal2, "supprimer-miroir")
        .unwrap_or_else(|| panic!("action « supprimer-miroir » attendue :\n{}", journal2));
    assert!(
        ligne.contains(&format!(
            "\"destination\":\"{}\"",
            dest2.join("srcdir/b.txt").to_str().expect("chemin UTF-8")
        )),
        "chemin exact de la suppression miroir attendu dans : {}",
        ligne
    );
    assert!(
        ligne_action(&journal2, "copier").is_some(),
        "la copie de a.txt doit aussi être émise :\n{}",
        journal2
    );
    assert!(
        ligne_fin2.contains("\"supprimes_miroir\":1"),
        "le résumé final doit compter la suppression simulée :\n{}",
        ligne_fin2
    );
    // Rien n'a été supprimé ni écrit.
    assert_eq!(
        fs::read(dest2.join("srcdir/b.txt")).unwrap(),
        b"en trop\n",
        "la suppression miroir ne doit pas être exécutée"
    );
    assert_eq!(
        fs::read(dest2.join("srcdir/a.txt")).unwrap(),
        b"ANCIEN\n",
        "la copie simulée ne doit pas écraser l'existant"
    );
}

// ---------------------------------------------------------------------------
// CA3 — code de retour identique entre simulation et mode réel.
// ---------------------------------------------------------------------------

struct Cas {
    code: i32,
    journal: String,
}

fn executer_cas(
    bac: &BacASable,
    args: &[String],
    envs: &[(&str, &str)],
    reponses: &[(&str, &str)],
) -> Cas {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut m = Moteur::lancer_env(bac, &refs, envs);
    for (motif, commande) in reponses {
        m.attendre_motif(motif, DUREE_EVENEMENT);
        m.envoyer(commande);
    }
    let (_, _, code) = m.attendre_fin(DUREE_LENTE);
    Cas {
        code,
        journal: m.journal_texte(),
    }
}

/// Exécute le même cas en mode réel (bac « -reel ») et en `--simulation`
/// (bac « -sim »), sur des arborescences initiales identiques construites
/// par `preparer`, et compare les codes de retour (CA3 — périmètre : échecs
/// détectables SANS écrire ; une simulation suppose que les écritures
/// réussiraient, cf. docs/plan-dry-run.md). Vérifie aussi que le flux JSON
/// du mode réel ne contient AUCUN événement « action ».
fn comparer_reel_simulation(
    nom: &str,
    preparer: impl Fn(&BacASable) -> Vec<String>,
    envs: &[(&str, &str)],
    reponses: &[(&str, &str)],
) -> (Cas, Cas) {
    let bac_reel = BacASable::nouveau(&format!("{}-reel", nom));
    let bac_sim = BacASable::nouveau(&format!("{}-sim", nom));
    let args_reel = preparer(&bac_reel);
    let args_sim_bruts = preparer(&bac_sim);
    // Insère --simulation juste après le mode.
    let mut args_sim: Vec<String> = Vec::with_capacity(args_sim_bruts.len() + 1);
    args_sim.push(args_sim_bruts[0].clone());
    args_sim.push("--simulation".to_string());
    args_sim.extend(args_sim_bruts.into_iter().skip(1));
    let reel = executer_cas(&bac_reel, &args_reel, envs, reponses);
    let sim = executer_cas(&bac_sim, &args_sim, envs, reponses);
    assert_eq!(
        reel.code, sim.code,
        "cas « {} » : code réel {} ≠ code simulation {}\n--- réel ---\n{}\n--- simulation ---\n{}",
        nom, reel.code, sim.code, reel.journal, sim.journal
    );
    assert!(
        !reel.journal.contains("\"t\":\"action\""),
        "cas « {} » : le mode réel ne doit émettre aucun événement « action » :\n{}",
        nom,
        reel.journal
    );
    (reel, sim)
}

#[test]
fn ca3_codes_identiques_au_mode_reel() {
    // 1) Nominal : copie simple vers destination vide.
    let (_, sim) = comparer_reel_simulation(
        "nominal",
        |bac| {
            let src = bac.chemin().join("src/fichier.txt");
            ecrire(&src, b"contenu\n");
            let dest = bac.chemin().join("dest");
            fs::create_dir_all(&dest).unwrap();
            vec![
                "copier".into(),
                "--conflit".into(),
                "ecraser".into(),
                "--vers".into(),
                dest.to_str().unwrap().into(),
                "--".into(),
                src.to_str().unwrap().into(),
            ]
        },
        &[],
        &[],
    );
    assert_eq!(sim.code, 0);
    assert!(
        sim.journal.contains("\"action\":\"copier\""),
        "l'action de copie doit être émise :\n{}",
        sim.journal
    );

    // 2) Source absente.
    let (reel, _) = comparer_reel_simulation(
        "source-absente",
        |bac| {
            let dest = bac.chemin().join("dest");
            fs::create_dir_all(&dest).unwrap();
            vec![
                "copier".into(),
                "--vers".into(),
                dest.to_str().unwrap().into(),
                "--".into(),
                bac.chemin().join("inexistant").to_str().unwrap().into(),
            ]
        },
        &[],
        &[],
    );
    assert_eq!(
        reel.code, 1,
        "source absente : code 1 attendu dans les deux modes"
    );

    // 3) Destination racine invalide (échec détectable en lecture) : chemin
    //    inexistant.
    let (reel, _) = comparer_reel_simulation(
        "destination-inexistante",
        |bac| {
            let src = bac.chemin().join("src/fichier.txt");
            ecrire(&src, b"contenu\n");
            vec![
                "copier".into(),
                "--vers".into(),
                bac.chemin().join("inexistant").to_str().unwrap().into(),
                "--".into(),
                src.to_str().unwrap().into(),
            ]
        },
        &[],
        &[],
    );
    assert_eq!(reel.code, 3, "destination inexistante : code 3 attendu");

    // 4) Destination racine invalide (détectable en lecture) : un fichier
    //    régulier.
    let (reel, _) = comparer_reel_simulation(
        "destination-fichier",
        |bac| {
            let src = bac.chemin().join("src/fichier.txt");
            ecrire(&src, b"contenu\n");
            let faux = bac.chemin().join("pas-un-dossier");
            ecrire(&faux, b"x\n");
            vec![
                "copier".into(),
                "--vers".into(),
                faux.to_str().unwrap().into(),
                "--".into(),
                src.to_str().unwrap().into(),
            ]
        },
        &[],
        &[],
    );
    assert_eq!(reel.code, 3, "destination fichier : code 3 attendu");

    // 5) Corruption détectée (hooks de test debug CS_TEST_CORROMPRE /
    //    CS_TEST_TOUJOURS) : copie abîmée puis recopies abîmées → échec
    //    dans les deux modes.
    let (reel, sim) = comparer_reel_simulation(
        "corruption",
        |bac| {
            let src = bac.chemin().join("src/fichier.txt");
            ecrire(&src, b"contenu\n");
            let dest = bac.chemin().join("dest");
            fs::create_dir_all(&dest).unwrap();
            vec![
                "copier".into(),
                "--conflit".into(),
                "ecraser".into(),
                "--vers".into(),
                dest.to_str().unwrap().into(),
                "--".into(),
                src.to_str().unwrap().into(),
            ]
        },
        &[
            ("CS_TEST_CORROMPRE", "fichier.txt"),
            ("CS_TEST_TOUJOURS", "1"),
        ],
        &[],
    );
    assert_eq!(
        reel.code, 1,
        "corruption : code 1 attendu dans les deux modes"
    );
    assert!(
        sim.journal.contains("\"action\":\"copier\""),
        "les tentatives de copie simulées doivent être émises :\n{}",
        sim.journal
    );

    // 6) Conflit « ignorer » : saut, code 0, aucune action émise.
    let (reel, sim) = comparer_reel_simulation(
        "conflit-ignorer",
        |bac| {
            let src = bac.chemin().join("src/fichier.txt");
            ecrire(&src, b"nouveau\n");
            let dest = bac.chemin().join("dest");
            ecrire(&dest.join("fichier.txt"), b"ancien\n");
            vec![
                "copier".into(),
                "--conflit".into(),
                "ignorer".into(),
                "--vers".into(),
                dest.to_str().unwrap().into(),
                "--".into(),
                src.to_str().unwrap().into(),
            ]
        },
        &[],
        &[],
    );
    assert_eq!(reel.code, 0);
    assert!(
        !sim.journal.contains("\"t\":\"action\""),
        "« ignorer » ne doit émettre aucune action :\n{}",
        sim.journal
    );

    // 7) Conflit « ecraser ».
    let (reel, sim) = comparer_reel_simulation(
        "conflit-ecraser",
        |bac| {
            let src = bac.chemin().join("src/fichier.txt");
            ecrire(&src, b"nouveau\n");
            let dest = bac.chemin().join("dest");
            ecrire(&dest.join("fichier.txt"), b"ancien\n");
            vec![
                "copier".into(),
                "--conflit".into(),
                "ecraser".into(),
                "--vers".into(),
                dest.to_str().unwrap().into(),
                "--".into(),
                src.to_str().unwrap().into(),
            ]
        },
        &[],
        &[],
    );
    assert_eq!(reel.code, 0);
    assert!(sim.journal.contains("\"action\":\"copier\""));

    // 8) Conflit « renommer ».
    let (reel, sim) = comparer_reel_simulation(
        "conflit-renommer",
        |bac| {
            let src = bac.chemin().join("src/fichier.txt");
            ecrire(&src, b"nouveau\n");
            let dest = bac.chemin().join("dest");
            ecrire(&dest.join("fichier.txt"), b"ancien\n");
            vec![
                "copier".into(),
                "--conflit".into(),
                "renommer".into(),
                "--vers".into(),
                dest.to_str().unwrap().into(),
                "--".into(),
                src.to_str().unwrap().into(),
            ]
        },
        &[],
        &[],
    );
    assert_eq!(reel.code, 0);
    assert!(sim.journal.contains("\"action\":\"renommer\""));

    // 9) Conflit « demander » (défaut), réponse « ecraser » : la question
    //    est posée dans les DEUX modes et la réponse est honorée (CA5 côté
    //    moteur).
    let (reel, sim) = comparer_reel_simulation(
        "conflit-demander",
        |bac| {
            let src = bac.chemin().join("src/fichier.txt");
            ecrire(&src, b"nouveau\n");
            let dest = bac.chemin().join("dest");
            ecrire(&dest.join("fichier.txt"), b"ancien\n");
            vec![
                "copier".into(),
                "--vers".into(),
                dest.to_str().unwrap().into(),
                "--".into(),
                src.to_str().unwrap().into(),
            ]
        },
        &[],
        &[("\"q\":\"conflits\"", "conflit ecraser")],
    );
    assert_eq!(reel.code, 0);
    assert!(
        sim.journal.contains("\"q\":\"conflits\""),
        "la question « conflits » doit être posée en simulation :\n{}",
        sim.journal
    );
    assert!(
        sim.journal.contains("\"action\":\"copier\""),
        "la réponse « ecraser » doit être honorée par une action émise :\n{}",
        sim.journal
    );
}

// ---------------------------------------------------------------------------
// CA6 — le verrou de destination est pris pendant toute la simulation.
// ---------------------------------------------------------------------------

#[test]
fn ca6_le_verrou_est_pris_pendant_la_simulation() {
    let bac = BacASable::nouveau("ca6");
    let gros = bac.chemin().join("src/gros.bin");
    ecrire_gros(&gros, 6);
    let petit = bac.chemin().join("src/petit.bin");
    ecrire(&petit, &[b'P'; 256 * 1024]);
    let dest = bac.chemin().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let hist = bac.chemin().join("historique");
    let hist_s = hist.to_str().expect("chemin UTF-8");
    let dest_s = dest.to_str().expect("chemin UTF-8");

    // Simulation lente (--limite) : elle tient le verrou pendant toute sa
    // durée de « copie » (lecture de la source limitée en débit).
    let mut sim = Moteur::lancer(
        &bac,
        &[
            "copier",
            "--simulation",
            "--limite",
            "1500000",
            "--conflit",
            "ecraser",
            "--historique",
            hist_s,
            "--id",
            "sim",
            "--vers",
            dest_s,
            "--",
            gros.to_str().expect("chemin UTF-8"),
        ],
    );
    sim.attendre_sur(
        "simulation en train de « copier »",
        DUREE_EVENEMENT,
        |l| champ_n(l, "copie_faits").unwrap_or(0) > 0,
    );

    // Opération RÉELLE sur la même destination : elle doit attendre le
    // verrou tenu par la simulation.
    let mut reel = Moteur::lancer(
        &bac,
        &[
            "copier",
            "--conflit",
            "ecraser",
            "--historique",
            hist_s,
            "--id",
            "reel",
            "--vers",
            dest_s,
            "--",
            petit.to_str().expect("chemin UTF-8"),
        ],
    );
    reel.attendre_motif("\"t\":\"attente_verrou\"", DUREE_EVENEMENT);
    assert!(
        !sim.a_fini(),
        "la simulation doit encore tourner quand le réel attend :\n{}",
        sim.journal_texte()
    );
    assert!(
        !reel.a_fini(),
        "l'opération réelle ne doit pas terminer pendant la simulation"
    );

    let (t_sim, _, code_sim) = sim.attendre_fin(DUREE_LENTE);
    assert_eq!(
        code_sim,
        0,
        "échec de la simulation :\n{}",
        sim.journal_texte()
    );
    let (t_reel, _, code_reel) = reel.attendre_fin(DUREE_LENTE);
    assert_eq!(code_reel, 0, "échec du réel :\n{}", reel.journal_texte());
    assert!(
        t_reel > t_sim,
        "le réel a terminé avant la simulation : le verrou n'a pas tenu"
    );

    // La simulation n'a rien écrit ; le réel a copié.
    assert!(
        !dest.join("gros.bin").exists(),
        "la simulation ne doit rien écrire dans la destination"
    );
    assert_eq!(
        fs::read(dest.join("petit.bin")).unwrap(),
        fs::read(&petit).unwrap(),
        "le réel doit avoir copié après la libération du verrou"
    );
    // Historique : seule l'opération réelle y laisse une entrée.
    assert!(
        !hist.join("sim.json").exists(),
        "la simulation ne doit rien écrire dans l'historique"
    );
    assert!(
        hist.join("reel.json").exists(),
        "le réel doit écrire son historique"
    );
    // Flux JSON : actions côté simulation, aucune côté réel.
    assert!(sim.journal_contient("\"t\":\"action\""));
    assert!(
        !reel.journal_contient("\"t\":\"action\""),
        "le mode réel ne doit émettre aucun événement « action » :\n{}",
        reel.journal_texte()
    );
}

// ---------------------------------------------------------------------------
// CA7 — verifier --simulation refusé (64) ; deplacer --simulation conserve
// la source et émet l'action.
// ---------------------------------------------------------------------------

#[test]
fn ca7_verifier_refuse_et_deplacer_conserve_la_source() {
    let bac = BacASable::nouveau("ca7");
    let dest = bac.chemin().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let dest_s = dest.to_str().expect("chemin UTF-8");

    // verifier --simulation : refus explicite code 64 avec message.
    let sortie = executer_sortie(&bac, &["verifier", "--simulation", "--", dest_s]);
    assert_eq!(
        sortie.status.code(),
        Some(64),
        "verifier --simulation doit être refusé avec le code 64"
    );
    let stderr = String::from_utf8_lossy(&sortie.stderr);
    assert!(
        stderr.contains("verifier") && stderr.contains("simulation"),
        "message explicite attendu, obtenu : {}",
        stderr
    );

    // --attendu est réservé à verifier : combinaison sans objet avec
    // --simulation, refusée explicitement (code 64).
    let src = bac.chemin().join("src/fichier.txt");
    ecrire(&src, b"contenu\n");
    let attendu = bac.chemin().join("attendu.jsonl");
    ecrire(
        &attendu,
        b"{\"algo\": \"b2\", \"hash\": \"x\", \"chemin\": \"/tmp/x\"}\n",
    );
    let sortie = executer_sortie(
        &bac,
        &[
            "copier",
            "--simulation",
            "--attendu",
            attendu.to_str().expect("chemin UTF-8"),
            "--vers",
            dest_s,
            "--",
            src.to_str().expect("chemin UTF-8"),
        ],
    );
    assert_eq!(
        sortie.status.code(),
        Some(64),
        "--attendu avec --simulation doit être refusé avec le code 64"
    );
    let stderr = String::from_utf8_lossy(&sortie.stderr);
    assert!(
        stderr.contains("attendu"),
        "message explicite attendu, obtenu : {}",
        stderr
    );

    // deplacer --simulation par le chemin « copie » (destination déjà
    // présente, politique ecraser) : actions copier + supprimer-source
    // émises, source intacte, rien écrit.
    let dest1 = bac.chemin().join("dest1");
    ecrire(&dest1.join("fichier.txt"), b"ANCIEN\n");
    let mut m = Moteur::lancer(
        &bac,
        &[
            "deplacer",
            "--simulation",
            "--conflit",
            "ecraser",
            "--historique",
            bac.chemin()
                .join("historique")
                .to_str()
                .expect("chemin UTF-8"),
            "--id",
            "d1",
            "--vers",
            dest1.to_str().expect("chemin UTF-8"),
            "--",
            src.to_str().expect("chemin UTF-8"),
        ],
    );
    let (_, ligne_fin, code) = m.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code, 0, "échec :\n{}", m.journal_texte());
    let journal = m.journal_texte();
    assert!(
        ligne_action(&journal, "copier").is_some(),
        "l'action de copie doit être émise :\n{}",
        journal
    );
    let ligne = ligne_action(&journal, "supprimer-source")
        .unwrap_or_else(|| panic!("action « supprimer-source » attendue :\n{}", journal));
    assert!(
        ligne.contains(&format!(
            "\"source\":\"{}\"",
            src.to_str().expect("chemin UTF-8")
        )),
        "chemin exact de la source attendu dans : {}",
        ligne
    );
    assert!(
        ligne_fin.contains("\"resultat\":\"ok\""),
        "le déplacement simulé doit réussir :\n{}",
        ligne_fin
    );
    // La source n'a PAS été supprimée, la destination n'a pas été écrite.
    assert_eq!(
        fs::read(&src).unwrap(),
        b"contenu\n",
        "deplacer --simulation ne doit pas supprimer la source"
    );
    assert_eq!(
        fs::read(dest1.join("fichier.txt")).unwrap(),
        b"ANCIEN\n",
        "la destination ne doit pas être écrasée"
    );
    assert_eq!(
        fs::read_dir(&dest1).unwrap().count(),
        1,
        "aucun backup ni temporaire ne doit apparaître dans la destination"
    );

    // deplacer --simulation sur le même disque (destination absente) :
    // renommage direct simulé — action « renommer », source intacte.
    let src2 = bac.chemin().join("src2/seul.txt");
    ecrire(&src2, b"seul\n");
    let dest2 = bac.chemin().join("dest2");
    fs::create_dir_all(&dest2).unwrap();
    let mut m2 = Moteur::lancer(
        &bac,
        &[
            "deplacer",
            "--simulation",
            "--historique",
            bac.chemin()
                .join("historique")
                .to_str()
                .expect("chemin UTF-8"),
            "--id",
            "d2",
            "--vers",
            dest2.to_str().expect("chemin UTF-8"),
            "--",
            src2.to_str().expect("chemin UTF-8"),
        ],
    );
    let (_, ligne_fin2, code2) = m2.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code2, 0, "échec :\n{}", m2.journal_texte());
    let journal2 = m2.journal_texte();
    let ligne = ligne_action(&journal2, "renommer")
        .unwrap_or_else(|| panic!("action « renommer » attendue :\n{}", journal2));
    assert!(ligne.contains(&format!(
        "\"source\":\"{}\"",
        src2.to_str().expect("chemin UTF-8")
    )));
    assert!(ligne.contains(&format!(
        "\"destination\":\"{}\"",
        dest2.join("seul.txt").to_str().expect("chemin UTF-8")
    )));
    assert!(
        ligne_fin2.contains("\"deplaces_directement\":1"),
        "le renommage direct simulé doit être compté comme en réel :\n{}",
        ligne_fin2
    );
    assert_eq!(
        fs::read(&src2).unwrap(),
        b"seul\n",
        "la source ne doit pas être déplacée"
    );
    assert!(
        !dest2.join("seul.txt").exists(),
        "la destination ne doit pas être créée"
    );
}

// ---------------------------------------------------------------------------
// CA8 — miroir --simulation : question posée, suppressions émises non
// exécutées, refus = aucune action.
// ---------------------------------------------------------------------------

fn preparer_miroir(bac: &BacASable) -> (PathBuf, PathBuf) {
    let srcdir = bac.chemin().join("srcdir");
    ecrire(&srcdir.join("a.txt"), b"aa\n");
    let dest = bac.chemin().join("dest");
    ecrire(&dest.join("srcdir/a.txt"), b"ANCIEN\n");
    ecrire(&dest.join("srcdir/b.txt"), b"en trop\n");
    (srcdir, dest)
}

fn lancer_miroir_simule(bac: &BacASable, srcdir: &Path, dest: &Path, id: &str) -> Moteur {
    Moteur::lancer(
        bac,
        &[
            "copier",
            "--simulation",
            "--miroir",
            "--conflit",
            "ecraser",
            "--historique",
            bac.chemin()
                .join("historique")
                .to_str()
                .expect("chemin UTF-8"),
            "--id",
            id,
            "--vers",
            dest.to_str().expect("chemin UTF-8"),
            "--",
            srcdir.to_str().expect("chemin UTF-8"),
        ],
    )
}

#[test]
fn ca8_miroir_question_posee_suppressions_non_executees() {
    // Confirmation « oui » : suppressions émises, rien supprimé.
    let bac = BacASable::nouveau("ca8-oui");
    let (srcdir, dest) = preparer_miroir(&bac);
    let mut m = lancer_miroir_simule(&bac, &srcdir, &dest, "m-oui");
    // La question miroir est bien posée en simulation.
    m.attendre_motif("\"q\":\"miroir\"", DUREE_EVENEMENT);
    m.envoyer("miroir oui");
    let (_, ligne_fin, code) = m.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code, 0, "échec :\n{}", m.journal_texte());
    let journal = m.journal_texte();
    assert!(
        ligne_action(&journal, "supprimer-miroir").is_some(),
        "la suppression miroir confirmée doit être émise :\n{}",
        journal
    );
    assert!(ligne_fin.contains("\"supprimes_miroir\":1"));
    assert_eq!(
        fs::read(dest.join("srcdir/b.txt")).unwrap(),
        b"en trop\n",
        "rien ne doit être supprimé en simulation"
    );

    // Refus « non » : AUCUNE action de suppression émise.
    let bac2 = BacASable::nouveau("ca8-non");
    let (srcdir2, dest2) = preparer_miroir(&bac2);
    let mut m2 = lancer_miroir_simule(&bac2, &srcdir2, &dest2, "m-non");
    m2.attendre_motif("\"q\":\"miroir\"", DUREE_EVENEMENT);
    m2.envoyer("miroir non");
    let (_, ligne_fin2, code2) = m2.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code2, 0, "échec :\n{}", m2.journal_texte());
    let journal2 = m2.journal_texte();
    assert!(
        !journal2.contains("\"action\":\"supprimer-miroir\""),
        "un refus ne doit émettre aucune action de suppression :\n{}",
        journal2
    );
    assert!(ligne_fin2.contains("\"supprimes_miroir\":0"));
    assert!(
        ligne_fin2.contains("laissé(s)"),
        "la remarque de refus doit être journalisée :\n{}",
        ligne_fin2
    );
    assert_eq!(
        fs::read(dest2.join("srcdir/b.txt")).unwrap(),
        b"en trop\n",
        "le fichier en trop doit être conservé"
    );
}

// ---------------------------------------------------------------------------
// Backups orphelins en simulation (choix 8 du plan) : question posée,
// actions « aurait fait » émises, rien exécuté.
// ---------------------------------------------------------------------------

#[test]
fn simulation_backups_orphelins_actions_sans_execution() {
    // Restauration demandée : action « restaurer-backup » émise, rien fait.
    let bac = BacASable::nouveau("backups-restaurer");
    let dest = bac.chemin().join("dest");
    let backup = dest.join(".conf.mimicopy-backup-101-1700000000-0");
    ecrire(&backup, b"ORIGINAL\n");
    let src = bac.chemin().join("src/fichier.txt");
    ecrire(&src, b"contenu\n");
    let mut m = Moteur::lancer(
        &bac,
        &[
            "copier",
            "--simulation",
            "--conflit",
            "ecraser",
            "--historique",
            bac.chemin()
                .join("historique")
                .to_str()
                .expect("chemin UTF-8"),
            "--id",
            "b1",
            "--vers",
            dest.to_str().expect("chemin UTF-8"),
            "--",
            src.to_str().expect("chemin UTF-8"),
        ],
    );
    m.attendre_motif("\"q\":\"backups\"", DUREE_EVENEMENT);
    m.envoyer("backups restaurer");
    let (_, _, code) = m.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code, 0, "échec :\n{}", m.journal_texte());
    let journal = m.journal_texte();
    let ligne = ligne_action(&journal, "restaurer-backup")
        .unwrap_or_else(|| panic!("action « restaurer-backup » attendue :\n{}", journal));
    assert!(ligne.contains(&format!(
        "\"source\":\"{}\"",
        backup.to_str().expect("chemin UTF-8")
    )));
    assert!(ligne.contains(&format!(
        "\"destination\":\"{}\"",
        dest.join("conf").to_str().expect("chemin UTF-8")
    )));
    // Rien exécuté : backup intact, destination non restaurée, copie simulée.
    assert_eq!(fs::read(&backup).unwrap(), b"ORIGINAL\n");
    assert!(!dest.join("conf").exists());
    assert!(!dest.join("fichier.txt").exists());

    // Suppression demandée (destination fichier régulier) : action
    // « supprimer-backup » émise, backup conservé. Le nom du backup déduit
    // la destination « photo.jpg » (tout ce qui précède .mimicopy-backup-).
    let bac2 = BacASable::nouveau("backups-supprimer");
    let dest2 = bac2.chemin().join("dest");
    let backup2 = dest2.join(".photo.jpg.mimicopy-backup-101-1700000000-0");
    ecrire(&backup2, b"PHOTO\n");
    ecrire(&dest2.join("photo.jpg"), b"ACTUELLE\n");
    let src2 = bac2.chemin().join("src/fichier.txt");
    ecrire(&src2, b"contenu\n");
    let mut m2 = Moteur::lancer(
        &bac2,
        &[
            "copier",
            "--simulation",
            "--conflit",
            "ecraser",
            "--historique",
            bac2.chemin()
                .join("historique")
                .to_str()
                .expect("chemin UTF-8"),
            "--id",
            "b2",
            "--vers",
            dest2.to_str().expect("chemin UTF-8"),
            "--",
            src2.to_str().expect("chemin UTF-8"),
        ],
    );
    m2.attendre_motif("\"q\":\"backups\"", DUREE_EVENEMENT);
    m2.envoyer("backups supprimer");
    let (_, _, code2) = m2.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code2, 0, "échec :\n{}", m2.journal_texte());
    let journal2 = m2.journal_texte();
    let ligne = ligne_action(&journal2, "supprimer-backup")
        .unwrap_or_else(|| panic!("action « supprimer-backup » attendue :\n{}", journal2));
    assert!(ligne.contains(&format!(
        "\"source\":\"{}\"",
        backup2.to_str().expect("chemin UTF-8")
    )));
    assert_eq!(
        fs::read(&backup2).unwrap(),
        b"PHOTO\n",
        "le backup ne doit pas être supprimé"
    );
    assert_eq!(
        fs::read(dest2.join("photo.jpg")).unwrap(),
        b"ACTUELLE\n",
        "la destination du backup ne doit pas être touchée"
    );

    // « ignorer » : aucune action backup émise.
    let bac3 = BacASable::nouveau("backups-ignorer");
    let dest3 = bac3.chemin().join("dest");
    let backup3 = dest3.join(".conf.mimicopy-backup-101-1700000000-0");
    ecrire(&backup3, b"ORIGINAL\n");
    let src3 = bac3.chemin().join("src/fichier.txt");
    ecrire(&src3, b"contenu\n");
    let mut m3 = Moteur::lancer(
        &bac3,
        &[
            "copier",
            "--simulation",
            "--conflit",
            "ecraser",
            "--historique",
            bac3.chemin()
                .join("historique")
                .to_str()
                .expect("chemin UTF-8"),
            "--id",
            "b3",
            "--vers",
            dest3.to_str().expect("chemin UTF-8"),
            "--",
            src3.to_str().expect("chemin UTF-8"),
        ],
    );
    m3.attendre_motif("\"q\":\"backups\"", DUREE_EVENEMENT);
    m3.envoyer("backups ignorer");
    let (_, _, code3) = m3.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code3, 0, "échec :\n{}", m3.journal_texte());
    let journal3 = m3.journal_texte();
    assert!(
        ligne_action(&journal3, "restaurer-backup").is_none()
            && ligne_action(&journal3, "supprimer-backup").is_none(),
        "« ignorer » ne doit émettre aucune action backup :\n{}",
        journal3
    );
    assert_eq!(fs::read(&backup3).unwrap(), b"ORIGINAL\n");
}

// ---------------------------------------------------------------------------
// Combinaison --fichier-empreintes + --simulation (arbitrage de revue) :
// action « ecrire-empreintes » émise avec le chemin exact du fichier qui
// serait écrit, sans écrire le fichier.
// ---------------------------------------------------------------------------

#[test]
fn combinaison_fichier_empreintes_action_emise() {
    let bac = BacASable::nouveau("empreintes");
    let src = bac.chemin().join("src/fichier.txt");
    ecrire(&src, b"contenu\n");
    let dest = bac.chemin().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let mut m = Moteur::lancer(
        &bac,
        &[
            "copier",
            "--simulation",
            "--fichier-empreintes",
            "--conflit",
            "ecraser",
            "--historique",
            bac.chemin()
                .join("historique")
                .to_str()
                .expect("chemin UTF-8"),
            "--id",
            "emp1",
            "--vers",
            dest.to_str().expect("chemin UTF-8"),
            "--",
            src.to_str().expect("chemin UTF-8"),
        ],
    );
    let (_, _, code) = m.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code, 0, "échec :\n{}", m.journal_texte());
    let journal = m.journal_texte();
    let ligne = ligne_action(&journal, "ecrire-empreintes")
        .unwrap_or_else(|| panic!("action « ecrire-empreintes » attendue :\n{}", journal));
    let attendu = dest.join("empreintes-emp1.b2");
    assert!(
        ligne.contains(&format!(
            "\"destination\":\"{}\"",
            attendu.to_str().expect("chemin UTF-8")
        )),
        "chemin exact du fichier d'empreintes attendu dans : {}",
        ligne
    );
    assert!(
        !attendu.exists(),
        "le fichier d'empreintes ne doit pas être écrit en simulation"
    );
    assert_eq!(
        fs::read_dir(&dest).unwrap().count(),
        0,
        "rien ne doit apparaître dans la destination"
    );
}

// ---------------------------------------------------------------------------
// Combinaison --liste + --simulation (choix documenté : acceptée, la
// simulation suit la liste et émet les actions avec les chemins de la
// liste).
// ---------------------------------------------------------------------------

#[test]
fn combinaison_liste_simulation_acceptee() {
    let bac = BacASable::nouveau("liste");
    let src = bac.chemin().join("src/fichier.txt");
    ecrire(&src, b"contenu\n");
    let dest = bac.chemin().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let dst = dest.join("copie.txt");
    let liste = bac.chemin().join("liste.jsonl");
    ecrire(
        &liste,
        format!(
            "{{\"src\": \"{}\", \"dst\": \"{}\"}}\n",
            src.display(),
            dst.display()
        )
        .as_bytes(),
    );
    let mut m = Moteur::lancer(
        &bac,
        &[
            "copier",
            "--simulation",
            "--conflit",
            "ecraser",
            "--liste",
            liste.to_str().expect("chemin UTF-8"),
            "--historique",
            bac.chemin()
                .join("historique")
                .to_str()
                .expect("chemin UTF-8"),
            "--id",
            "l1",
            "--vers",
            dest.to_str().expect("chemin UTF-8"),
        ],
    );
    let (_, _, code) = m.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code, 0, "échec :\n{}", m.journal_texte());
    let journal = m.journal_texte();
    let ligne = ligne_action(&journal, "copier")
        .unwrap_or_else(|| panic!("action « copier » attendue :\n{}", journal));
    assert!(ligne.contains(&format!(
        "\"source\":\"{}\"",
        src.to_str().expect("chemin UTF-8")
    )));
    assert!(ligne.contains(&format!(
        "\"destination\":\"{}\"",
        dst.to_str().expect("chemin UTF-8")
    )));
    assert!(
        !dst.exists(),
        "la destination de la liste ne doit pas être créée"
    );
}
