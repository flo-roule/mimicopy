#![cfg(unix)]

//! Lot 4 — verrou interprocessus par destination (flock(2)).
//!
//! Scénarios (harnais BacASable, XDG_RUNTIME_DIR isolé comme les autres
//! tests d'intégration) :
//! - exclusion : un copier lent vers D puis un second vers D — le second
//!   émet « attente_verrou », ne termine pas avant le premier, puis réussit ;
//! - destinations différentes : pas d'attente, le rapide termine avant le
//!   lent, les deux aboutissent ;
//! - annulation pendant l'attente : « annuler » sur stdin du second => code 2 ;
//! - verifier : sémantique partagé/exclusif pilotée de façon déterministe
//!   par un verrou tenu depuis le processus de test, puis deux verifier
//!   simultanés sur le même chemin qui ne se bloquent pas, et un verifier
//!   pendant un copier sur ce chemin qui attend la fin de la copie.
//!
//! Déterminisme : aucune attente aveugle. Chaque moteur est piloté par ses
//! événements JSON observés (attendre_sur/attendre_motif, délais bornés avec
//! message explicite listant les lignes reçues) ; l'option --limite garantit
//! qu'une copie lente est encore en cours quand le second démarre. Preuve
//! rouge : sans l'acquisition du verrou, les scénarios d'exclusion échouent
//! sur l'absence de l'événement « attente_verrou » (délai dépassé).

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::Hasher;
use std::io::{self, BufRead, BufReader, Write};
use std::os::raw::c_char;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
    fn setxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_char,
        size: usize,
        flags: i32,
    ) -> i32;
}

// Mêmes valeurs que verrou.rs (ABI Linux stable) : le test tient lui-même
// le verrou pour piloter les scénarios partagé/exclusif.
const LOCK_SH: i32 = 1;
const LOCK_EX: i32 = 2;
const LOCK_NB: i32 = 4;

/// Délai maximal d'observation d'un événement attendu (large : seul un
/// dépassement est un échec, avec message explicite).
const DUREE_EVENEMENT: Duration = Duration::from_secs(30);
/// Délai maximal pour une copie lente complète (~10 s en pratique).
const DUREE_LENTE: Duration = Duration::from_secs(90);
/// Délai maximal pour une opération rapide.
const DUREE_RAPIDE: Duration = Duration::from_secs(30);

struct BacASable {
    racine: PathBuf,
}

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let racine =
            std::env::temp_dir().join(format!("mimicopy-verrou-{}-{}", std::process::id(), nom));
        fs::create_dir_all(&racine).expect("création du répertoire temporaire");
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

/// Fichier de `mio` Mio au contenu déterministe (chaque Mio est rempli d'un
/// octet différent) : comparable octet par octet après copie.
fn ecrire_gros(chemin: &Path, mio: usize) {
    let mut donnees = Vec::with_capacity(mio * 1024 * 1024);
    for i in 0..mio {
        let octet = b'A' + (i as u8) % 26;
        let bloc = [octet; 1024 * 1024];
        donnees.extend_from_slice(&bloc);
    }
    ecrire(chemin, &donnees);
}

fn commande(bac: &BacASable) -> Command {
    let mut commande = Command::new(env!("CARGO_BIN_EXE_mimicopy-moteur"));
    commande
        .env("HOME", bac.chemin().join("home"))
        .env("XDG_DATA_HOME", bac.chemin().join("data"))
        .env("XDG_CONFIG_HOME", bac.chemin().join("config"))
        .env("XDG_RUNTIME_DIR", bac.chemin().join("runtime"));
    commande
}

/// Un moteur lancé, piloté par ses événements JSON lus en continu.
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
        let mut cmd = commande(bac);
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

    /// Attend qu'une ligne satisfasse `predicat` ; panic explicite au délai
    /// dépassé (avec toutes les lignes reçues). Renvoie l'instant d'observation
    /// et la ligne.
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

    /// Vrai si l'événement final (« fin » ou « erreur ») est déjà paru.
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

    /// Attend la sortie du processus (attente active bornée : try_wait est
    /// interrogé toutes les 10 ms, condition testée à chaque tour, délai
    /// borné avec message explicite — pas de sleep aveugle).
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

    /// Attend l'événement final puis la sortie du processus ; joint les fils
    /// de lecture pour que le journal soit complet. Renvoie (instant de
    /// l'événement fin, ligne, code de retour).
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

fn lancer_copier(
    bac: &BacASable,
    id: &str,
    dest: &Path,
    source: &Path,
    limite: Option<u64>,
    conflit: &str,
) -> Moteur {
    fs::create_dir_all(dest).expect("création de la destination");
    let historique = bac.chemin().join("historique");
    let limite_texte = limite.map(|l| l.to_string());
    let mut args: Vec<&str> = vec![
        "copier",
        "--historique",
        historique.to_str().expect("chemin historique UTF-8"),
        "--id",
        id,
        "--vers",
        dest.to_str().expect("chemin destination UTF-8"),
        "--conflit",
        conflit,
    ];
    if let Some(l) = limite_texte.as_deref() {
        args.push("--limite");
        args.push(l);
    }
    args.push("--");
    args.push(source.to_str().expect("chemin source UTF-8"));
    Moteur::lancer(bac, &args)
}

fn lancer_verifier(bac: &BacASable, id: &str, chemin: &Path) -> Moteur {
    let historique = bac.chemin().join("historique");
    Moteur::lancer(
        bac,
        &[
            "verifier",
            "--historique",
            historique.to_str().expect("chemin historique UTF-8"),
            "--id",
            id,
            "--",
            chemin.to_str().expect("chemin UTF-8"),
        ],
    )
}

/// Valeur numérique d'un champ d'une ligne d'événement (« "cle":123 »).
fn champ_n(ligne: &str, cle: &str) -> Option<u64> {
    let marqueur = format!("\"{}\":", cle);
    let reste = ligne.split(&marqueur).nth(1)?;
    let chiffres: String = reste.chars().take_while(|c| c.is_ascii_digit()).collect();
    chiffres.parse().ok()
}

/// Réplique en blanco du chemin de fichier de verrou de verrou.rs (même
/// dossier, même hash du chemin canonique) : le but est de tenir le verrou
/// depuis le processus de test pour piloter déterministement les scénarios
/// partagé/exclusif. Le scénario exclusif (attente obligatoire) valide cette
/// réplique : une divergence la ferait échouer bruyamment.
fn chemin_verrou(bac: &BacASable, chemin: &Path) -> PathBuf {
    let canon = fs::canonicalize(chemin).expect("canonicalisation du chemin");
    let mut h = DefaultHasher::new();
    h.write(canon.as_os_str().as_bytes());
    bac.chemin()
        .join("runtime/mimicopy/verrous")
        .join(format!("{:016x}.verrou", h.finish()))
}

/// Tentative unique d'acquisition du verrou de test. En cas d'échec du
/// flock, le File ouvert est fermé en sortant (drop) : aucune fuite de fd.
fn tenter_acquisition(chemin: &Path, operation: i32) -> io::Result<fs::File> {
    fs::create_dir_all(chemin.parent().expect("parent du verrou")).expect("dossier de verrous");
    let f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false) // le fichier de verrou n'a pas de contenu utile
        .open(chemin)
        .expect("ouverture du fichier de verrou de test");
    // unsafe justifié : même appel flock(2) que le moteur, sur un fd valide.
    let r = unsafe { flock(f.as_raw_fd(), operation | LOCK_NB) };
    if r == 0 {
        Ok(f)
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Ouvre le fichier de verrou et le tient (`operation` = LOCK_SH ou LOCK_EX).
/// La libération se fait par la fermeture du File rendu (drop).
///
/// L'acquisition est réessayée pendant au plus 10 s. Justification : sous
/// forte charge machine, l'acquisition *du banc de test* a été observée
/// échouer transitoirement (EWOULDBLOCK sans titulaire visible dans
/// /proc/locks ; investigation documentée dans le rapport du lot 4, cause
/// racine non identifiée). Ce réessai ne peut pas masquer un bug du moteur :
/// `attendre_fin` garantit la sortie du processus vérifié avant toute
/// acquisition exclusive (le noyau libère les verrous à la mort du
/// processus), et un verrou réellement tenu persisterait au-delà de la
/// fenêtre de réessai — le test échouerait alors avec un message explicite.
fn tenir_verrou(chemin: &Path, operation: i32) -> fs::File {
    let limite = Instant::now() + Duration::from_secs(10);
    loop {
        match tenter_acquisition(chemin, operation) {
            Ok(f) => return f,
            Err(e) => {
                if Instant::now() >= limite {
                    panic!(
                        "acquisition du verrou de test (operation={}) impossible sur {} après 10 s : {} (errno {:?})",
                        operation,
                        chemin.display(),
                        e,
                        e.raw_os_error()
                    );
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Le système de fichiers du bac à sable garde-t-il les attributs étendus ?
/// Sinon les tests qui reposent sur l'attribut de copie sont ignorés.
fn attributs_supportes(bac: &BacASable) -> bool {
    let sonde = bac.chemin().join("sonde-xattr");
    ecrire(&sonde, b"sonde\n");
    let c = std::ffi::CString::new(sonde.as_os_str().as_bytes()).expect("chemin de la sonde");
    let n = std::ffi::CString::new("user.mimicopy").expect("nom de l'attribut");
    let ok = unsafe { setxattr(c.as_ptr(), n.as_ptr(), b"x".as_ptr() as *const c_char, 1, 0) } == 0;
    let _ = fs::remove_file(&sonde);
    ok
}

#[test]
fn copier_meme_destination_s_exclusent() {
    let bac = BacASable::nouveau("exclusion");
    let src = bac.chemin().join("src");
    let gros_a = src.join("a.bin");
    let gros_b = src.join("b.bin");
    ecrire_gros(&gros_a, 6);
    ecrire_gros(&gros_b, 2);
    let dest = bac.chemin().join("dest");

    // A : copie lente (--limite) — garantie encore en cours quand B démarre.
    let mut a = lancer_copier(&bac, "A", &dest, &gros_a, Some(1_500_000), "ecraser");
    a.attendre_sur("A en train de copier", DUREE_EVENEMENT, |l| {
        champ_n(l, "copie_faits").unwrap_or(0) > 0
    });

    // B : même destination. Il doit annoncer l'attente du verrou tenu par A.
    let mut b = lancer_copier(&bac, "B", &dest, &gros_b, Some(4_000_000), "ecraser");
    b.attendre_motif("\"t\":\"attente_verrou\"", DUREE_EVENEMENT);
    assert!(
        !a.a_fini(),
        "A ne doit pas être terminé quand B attend le verrou"
    );

    // A termine le premier, en succès.
    let (t_fin_a, ligne_fin_a, code_a) = a.attendre_fin(DUREE_LENTE);
    assert_eq!(code_a, 0, "échec de A :\n{}", a.journal_texte());
    assert!(
        ligne_fin_a.contains("\"resultat\":\"ok\""),
        "A doit réussir :\n{}",
        a.journal_texte()
    );

    // B ne termine qu'après A (verrou exclusif), puis réussit.
    let (t_fin_b, ligne_fin_b, code_b) = b.attendre_fin(DUREE_LENTE);
    assert_eq!(code_b, 0, "échec de B :\n{}", b.journal_texte());
    assert!(
        ligne_fin_b.contains("\"resultat\":\"ok\""),
        "B doit réussir :\n{}",
        b.journal_texte()
    );
    assert!(
        t_fin_b > t_fin_a,
        "B a terminé avant A : le verrou exclusif n'a pas tenu"
    );

    // Contenus intègres : aucun entrelacement d'écritures.
    assert_eq!(
        fs::read(dest.join("a.bin")).unwrap(),
        fs::read(&gros_a).unwrap(),
        "le fichier de A doit être intact"
    );
    assert_eq!(
        fs::read(dest.join("b.bin")).unwrap(),
        fs::read(&gros_b).unwrap(),
        "le fichier de B doit être intact"
    );
}

#[test]
fn destinations_differentes_ne_se_bloquent_pas() {
    let bac = BacASable::nouveau("destinations-differentes");
    let src = bac.chemin().join("src");
    let gros = src.join("gros.bin");
    let petit = src.join("petit.bin");
    ecrire_gros(&gros, 6);
    ecrire(&petit, &[b'P'; 256 * 1024]);
    let dest1 = bac.chemin().join("dest1");
    let dest2 = bac.chemin().join("dest2");

    let mut a = lancer_copier(&bac, "A", &dest1, &gros, Some(1_500_000), "ecraser");
    a.attendre_sur("A en train de copier", DUREE_EVENEMENT, |l| {
        champ_n(l, "copie_faits").unwrap_or(0) > 0
    });

    // B vers une AUTRE destination : aucune attente, et B (rapide) termine
    // avant A (lent).
    let mut b = lancer_copier(&bac, "B", &dest2, &petit, None, "ecraser");
    let (t_fin_b, _, code_b) = b.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code_b, 0, "échec de B :\n{}", b.journal_texte());
    assert!(
        !b.journal_contient("\"t\":\"attente_verrou\""),
        "aucune attente n'est attendue vers une autre destination :\n{}",
        b.journal_texte()
    );
    assert!(
        !a.a_fini(),
        "A (lent) doit encore tourner quand B (rapide) termine"
    );

    let (t_fin_a, _, code_a) = a.attendre_fin(DUREE_LENTE);
    assert_eq!(code_a, 0, "échec de A :\n{}", a.journal_texte());
    assert!(t_fin_b < t_fin_a, "B devait terminer avant A");
}

#[test]
fn annulation_pendant_l_attente_donne_code_2() {
    let bac = BacASable::nouveau("annulation-attente");
    let src = bac.chemin().join("src");
    let gros = src.join("gros.bin");
    let petit = src.join("petit.bin");
    ecrire_gros(&gros, 6);
    ecrire(&petit, &[b'P'; 256 * 1024]);
    let dest = bac.chemin().join("dest");

    let mut a = lancer_copier(&bac, "A", &dest, &gros, Some(1_500_000), "ecraser");
    a.attendre_sur("A en train de copier", DUREE_EVENEMENT, |l| {
        champ_n(l, "copie_faits").unwrap_or(0) > 0
    });

    // B attend le verrou tenu par A, puis est annulé pendant cette attente.
    let mut b = lancer_copier(&bac, "B", &dest, &petit, None, "ecraser");
    b.attendre_motif("\"t\":\"attente_verrou\"", DUREE_EVENEMENT);
    assert!(
        !a.a_fini(),
        "A ne doit pas être terminé quand B est annulé pendant l'attente"
    );
    b.envoyer("annuler");
    let (_, ligne_fin_b, code_b) = b.attendre_fin(DUREE_EVENEMENT);
    assert_eq!(
        code_b,
        2,
        "une annulation pendant l'attente du verrou doit sortir en code 2 :\n{}",
        b.journal_texte()
    );
    assert!(
        ligne_fin_b.contains("\"resultat\":\"annule\""),
        "le résultat final doit être « annule » :\n{}",
        b.journal_texte()
    );

    // A n'est pas perturbé et termine en succès.
    let (_, _, code_a) = a.attendre_fin(DUREE_LENTE);
    assert_eq!(code_a, 0, "échec de A :\n{}", a.journal_texte());
}

#[test]
fn verifier_partage_et_exclusif_pilotes_par_le_verrou() {
    let bac = BacASable::nouveau("verifier-pilote");
    // Destination vide : « verifier » rend « ok » sans attribut étendu.
    let dest = bac.chemin().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let fichier_verrou = chemin_verrou(&bac, &dest);

    // 1) Le test tient le verrou en PARTAGÉ : un verifier (partagé aussi)
    //    ne doit pas attendre — deux détenteurs de LOCK_SH ne se bloquent pas.
    let tenue = tenir_verrou(&fichier_verrou, LOCK_SH);
    let mut v = lancer_verifier(&bac, "V1", &dest);
    let (_, _, code) = v.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code, 0, "échec de V1 :\n{}", v.journal_texte());
    assert!(
        !v.journal_contient("\"t\":\"attente_verrou\""),
        "un verrou partagé tenu par un autre processus ne doit pas bloquer un verifier :\n{}",
        v.journal_texte()
    );
    drop(tenue);

    // 2) Le test tient le verrou en EXCLUSIF : le verifier doit attendre
    //    (événement visible), ne pas terminer, puis partir à la libération.
    let tenue = tenir_verrou(&fichier_verrou, LOCK_EX);
    let mut v = lancer_verifier(&bac, "V2", &dest);
    v.attendre_motif("\"t\":\"attente_verrou\"", DUREE_EVENEMENT);
    assert!(
        !v.a_fini(),
        "le verifier ne doit pas terminer tant que le verrou exclusif est tenu"
    );
    drop(tenue); // ferme le descripteur : le verrou est libéré
    let (_, _, code) = v.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code, 0, "échec de V2 :\n{}", v.journal_texte());
    assert!(
        v.journal_contient("\"t\":\"verrou_pris\""),
        "le verifier doit annoncer la prise du verrou après l'attente :\n{}",
        v.journal_texte()
    );
}

#[test]
fn verifier_partage_entre_moteurs_et_attente_pendant_copier() {
    let bac = BacASable::nouveau("verifier-moteurs");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : les attributs étendus ne sont pas supportés ici");
        return;
    }
    let src = bac.chemin().join("src");
    let gros = src.join("gros.bin");
    ecrire_gros(&gros, 8);

    // Préparation : un fichier copié dans D (avec son empreinte en attribut).
    let dest = bac.chemin().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let sortie = commande(&bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("preparation")
        .arg("--vers")
        .arg(&dest)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--")
        .arg(&gros)
        .output()
        .expect("copie de préparation");
    assert!(
        sortie.status.success(),
        "la copie de préparation doit réussir : {}",
        String::from_utf8_lossy(&sortie.stdout)
    );

    // 1) Deux verifier simultanés sur le même chemin ne se bloquent pas.
    let mut v1 = lancer_verifier(&bac, "V1", &dest);
    let mut v2 = lancer_verifier(&bac, "V2", &dest);
    let (_, _, code1) = v1.attendre_fin(DUREE_RAPIDE);
    let (_, _, code2) = v2.attendre_fin(DUREE_RAPIDE);
    assert_eq!(code1, 0, "échec de V1 :\n{}", v1.journal_texte());
    assert_eq!(code2, 0, "échec de V2 :\n{}", v2.journal_texte());
    assert!(
        !v1.journal_contient("\"t\":\"attente_verrou\""),
        "V1 ne doit pas attendre un autre verifier :\n{}",
        v1.journal_texte()
    );
    assert!(
        !v2.journal_contient("\"t\":\"attente_verrou\""),
        "V2 ne doit pas attendre un autre verifier :\n{}",
        v2.journal_texte()
    );

    // 2) Un verifier pendant un copier sur ce chemin attend la fin de la copie.
    let dest2 = bac.chemin().join("dest2");
    let mut a = lancer_copier(&bac, "A", &dest2, &gros, Some(1_500_000), "ecraser");
    a.attendre_sur("A en train de copier", DUREE_EVENEMENT, |l| {
        champ_n(l, "copie_faits").unwrap_or(0) > 0
    });
    let mut b = lancer_verifier(&bac, "B", &dest2);
    b.attendre_motif("\"t\":\"attente_verrou\"", DUREE_EVENEMENT);
    assert!(
        !a.a_fini(),
        "A ne doit pas être terminé quand le verifier attend"
    );
    let (t_fin_a, _, code_a) = a.attendre_fin(DUREE_LENTE);
    assert_eq!(code_a, 0, "échec de A :\n{}", a.journal_texte());
    let (t_fin_b, _, code_b) = b.attendre_fin(DUREE_LENTE);
    assert_eq!(
        code_b,
        0,
        "le verifier doit réussir après la fin de la copie :\n{}",
        b.journal_texte()
    );
    assert!(
        t_fin_b > t_fin_a,
        "le verifier a terminé avant la copie : le verrou partagé n'a pas attendu l'exclusif"
    );
}

/// Revue à froid du lot 4 (point A) — planification périmée avant verrou.
///
/// Deux `copier` simultanés vers la même destination avec `--conflit renommer`
/// et un fichier déjà présent : sans rejeu de la réservation de premier niveau
/// après l'acquisition du verrou, les deux processus calculent le MÊME nom
/// libre avant le verrou ; le second, qui ne re-planifie pas à frais, perd sa
/// copie (saut silencieux compté « ok ») — la politique « renommer » est
/// violée. Avec la correction, la réservation est rejouée sur l'état frais,
/// verrou en main : les DEUX copies existent sous des noms distincts.
///
/// Déterminisme : le test tient lui-même le verrou exclusif pendant que les
/// deux moteurs planifient (ils émettent tous deux « attente_verrou », observés
/// avant la libération) — aucun sleep aveugle, aucune course.
#[test]
fn renommer_deux_copier_simultanes_preservent_les_deux_copies() {
    let bac = BacASable::nouveau("renommer-deux-copies");
    let contenu_a = vec![b'A'; 64 * 1024];
    let contenu_b = vec![b'B'; 32 * 1024];
    let source_a = bac.chemin().join("srcA/fichier.txt");
    let source_b = bac.chemin().join("srcB/fichier.txt");
    ecrire(&source_a, &contenu_a);
    ecrire(&source_b, &contenu_b);
    let dest = bac.chemin().join("dest");
    fs::create_dir_all(&dest).unwrap();
    ecrire(&dest.join("fichier.txt"), b"OLD\n"); // version déjà présente

    // Le test tient le verrou exclusif : les deux moteurs planifient (ils
    // calculent le même nom libre, rien n'a encore été écrit) puis attendent.
    let fichier_verrou = chemin_verrou(&bac, &dest);
    let tenue = tenir_verrou(&fichier_verrou, LOCK_EX);
    let mut p1 = lancer_copier(&bac, "P1", &dest, &source_a, None, "renommer");
    let mut p2 = lancer_copier(&bac, "P2", &dest, &source_b, None, "renommer");
    p1.attendre_motif("\"t\":\"attente_verrou\"", DUREE_EVENEMENT);
    p2.attendre_motif("\"t\":\"attente_verrou\"", DUREE_EVENEMENT);
    drop(tenue); // libère le verrou : les deux opérations s'enchaînent

    let (_, ligne1, code1) = p1.attendre_fin(DUREE_LENTE);
    let (_, ligne2, code2) = p2.attendre_fin(DUREE_LENTE);
    assert_eq!(code1, 0, "échec de P1 :\n{}", p1.journal_texte());
    assert_eq!(code2, 0, "échec de P2 :\n{}", p2.journal_texte());
    // Chaque opération a bien copié (et vérifié) son fichier : aucun saut
    // silencieux. Sans la correction, le second saute (sautes=1, verifies=0).
    for (nom, ligne, journal) in [
        ("P1", &ligne1, p1.journal_texte()),
        ("P2", &ligne2, p2.journal_texte()),
    ] {
        assert_eq!(
            champ_n(ligne, "verifies"),
            Some(1),
            "{} doit avoir copié et vérifié son fichier :\n{}",
            nom,
            journal
        );
        assert_eq!(
            champ_n(ligne, "sautes"),
            Some(0),
            "{} ne doit pas sauter sa copie (politique « renommer ») :\n{}",
            nom,
            journal
        );
    }

    // L'ancienne version est préservée.
    assert_eq!(
        fs::read(dest.join("fichier.txt")).unwrap(),
        b"OLD\n",
        "la version déjà présente doit être préservée"
    );
    // Les DEUX copies existent, sous des noms distincts, contenus corrects.
    let mut renommes: Vec<(String, Vec<u8>)> = fs::read_dir(&dest)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "fichier.txt")
        .map(|n| {
            let contenu = fs::read(dest.join(&n)).unwrap();
            (n, contenu)
        })
        .collect();
    renommes.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        renommes.len(),
        2,
        "les deux copies renommées doivent exister : {:?}",
        renommes.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
    let mut contenus: Vec<Vec<u8>> = renommes.iter().map(|(_, c)| c.clone()).collect();
    contenus.sort();
    let mut attendus = vec![contenu_a.clone(), contenu_b.clone()];
    attendus.sort();
    assert_eq!(
        contenus, attendus,
        "les deux contenus doivent être présents sous des noms distincts"
    );
}

/// Contre-revue du lot 4 (retouche 1) — garde-fou de dossier() après création.
///
/// `create_dir_all` suit les liens symboliques : si le dossier `verrous`
/// existe déjà comme lien (planté par un autre utilisateur avant le premier
/// usage, le dossier de base /tmp/mimicopy-<uid> étant accessible en écriture
/// aux autres), le contrôle d'avant-création ne le voit pas et les fichiers de
/// verrou seraient créés AU TRAVERS du lien, dans un dossier choisi par
/// l'attaquant. Le garde-fou doit donc aussi s'appliquer APRÈS create_dir_all.
///
/// Politique d'erreur arbitrée (fail-open) : remarque explicite + poursuite
/// sans coordination — le test vérifie ce comportement et surtout qu'AUCUN
/// fichier de verrou n'est créé au travers du lien.
#[test]
fn dossier_verrous_en_lien_symbolique_refuse() {
    let bac = BacASable::nouveau("dossier-lien");
    let source = bac.chemin().join("src/fichier.txt");
    ecrire(&source, b"contenu\n");
    let dest = bac.chemin().join("dest");
    fs::create_dir_all(&dest).unwrap();

    // Le dossier de base existe (vrai dossier, à nous), mais sa feuille
    // « verrous » est un LIEN vers un dossier choisi par l'attaquant.
    let base = bac.chemin().join("runtime/mimicopy");
    fs::create_dir_all(&base).unwrap();
    let cible = bac.chemin().join("cible-attaquant");
    fs::create_dir_all(&cible).unwrap();
    std::os::unix::fs::symlink(&cible, base.join("verrous")).expect("lien de test");

    let mut m = lancer_copier(&bac, "L1", &dest, &source, None, "ecraser");
    let (_, ligne, code) = m.attendre_fin(DUREE_RAPIDE);

    // Fail-open arbitré : la copie aboutit malgré le verrou refusé…
    assert_eq!(
        code,
        0,
        "la copie doit aboutir (fail-open) :\n{}",
        m.journal_texte()
    );
    assert_eq!(
        fs::read(dest.join("fichier.txt")).unwrap(),
        b"contenu\n",
        "le fichier doit être copié"
    );
    // … avec une remarque explicite…
    assert!(
        ligne.contains("Verrou de destination impossible"),
        "la remarque de verrou impossible doit être journalisée :\n{}",
        m.journal_texte()
    );
    // … et SURTOUT aucun fichier de verrou créé au travers du lien.
    assert_eq!(
        fs::read_dir(&cible).unwrap().count(),
        0,
        "aucun fichier de verrou ne doit être créé dans la cible du lien :\n{}",
        m.journal_texte()
    );
}
