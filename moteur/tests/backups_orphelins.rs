#![cfg(unix)]

//! Lot 10 — Sauvegardes orphelines `.mimicopy-backup-*` : détection + question.
//!
//! Scénarios du plan `docs/plan-lot10-backups-orphelins.md`, avec les
//! corrections de la revue à froid (revue 10) :
//! - A (bloquant) : la suppression exige une destination FICHIER RÉGULIER —
//!   dossier ou lien symbolique (valide ou cassé) → backup CONSERVÉ ;
//! - B (bloquant) : aucun scan ni question si le verrou n'est pas acquis
//!   (fail-open du lot 4) ;
//! - C : restauration atomique par hard_link + remove_file (EEXIST = refuse
//!   proprement, jamais d'écrasement) ;
//! - E : garde-fou epoch >= 1_000_000_000 (un suffixe « date » n'est pas un
//!   backup) ;
//! - G : parsing sur octets (OsStr), les noms non-UTF8 sont préservés ;
//! - H : couverture (double backup, >100 backups, verifier, annuler, double
//!   réponse).
//!
//! Preuves rouge : tests A, B, E, G rouges sur le binaire de la v1 du lot 10
//! (`MIMICOPY_MOTEUR_TEST=/tmp/mimicopy-moteur-lot10-v1`) ; tests dépendant de
//! la question rouges sur le binaire d'avant le lot 10
//! (`/tmp/mimicopy-moteur-avant-lot10`).
//!
//! Garde-fou uid 0 : aucun test ici ne repose sur EACCES (chmod) ; les échecs
//! sont provoqués par interférence externe déterministe (suppression du
//! backup sous le moteur, création de la destination pendant la question).

use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

struct BacASable(PathBuf);

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let numero = COMPTEUR.fetch_add(1, Ordering::Relaxed);
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-backups-orphelins-{}-{}-{}",
            std::process::id(),
            numero,
            nom
        ));
        fs::create_dir_all(&racine).expect("création du bac à sable");
        for sous_dossier in ["home", "data", "config", "runtime"] {
            fs::create_dir_all(racine.join(sous_dossier)).expect("création des dossiers XDG");
        }
        Self(racine)
    }

    fn chemin(&self) -> &Path {
        &self.0
    }
}

impl Drop for BacASable {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ecrire(chemin: &Path, contenu: &[u8]) {
    fs::create_dir_all(chemin.parent().expect("parent du fichier")).expect("création du parent");
    fs::write(chemin, contenu).expect("écriture du fichier de test");
}

fn moteur() -> String {
    std::env::var("MIMICOPY_MOTEUR_TEST")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_mimicopy-moteur").to_string())
}

fn commande(bac: &BacASable) -> Command {
    let mut cmd = Command::new(moteur());
    cmd.env("HOME", bac.chemin().join("home"))
        .env("XDG_DATA_HOME", bac.chemin().join("data"))
        .env("XDG_CONFIG_HOME", bac.chemin().join("config"))
        .env("XDG_RUNTIME_DIR", bac.chemin().join("runtime"))
        .env_remove("CS_TEST_CORROMPRE")
        .env_remove("CS_TEST_TOUJOURS")
        .env_remove("CS_TEST_DIRECT")
        .env_remove("CS_TEST_ECHEC_REPRISE");
    cmd
}

/// Un moteur lancé, piloté par ses événements JSON lus en continu (même
/// harnais que verrou.rs) : permet d'attendre la question « backups » puis
/// de répondre sur stdin, déterministiquement.
struct Moteur {
    enfant: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<String>,
    journal: Arc<Mutex<Vec<String>>>,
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
        let (tx, rx) = channel::<String>();
        let j = Arc::clone(&journal);
        let fil_stdout = thread::spawn(move || {
            for ligne in BufReader::new(stdout).lines() {
                let Ok(ligne) = ligne else { break };
                j.lock().unwrap().push(ligne.clone());
                if tx.send(ligne).is_err() {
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
            stdin: Some(stdin),
            rx,
            journal,
            stderr: erreurs,
            fils: vec![fil_stdout, fil_stderr],
        }
    }

    /// Lance `copier --vers DEST --conflit ecraser SRC...` dans le bac à sable.
    fn copier(bac: &BacASable, id: &str, sources: &[&Path]) -> Self {
        let dest = bac.chemin().join("dest");
        fs::create_dir_all(&dest).expect("création de la destination");
        let mut args: Vec<String> = vec![
            "copier".into(),
            "--historique".into(),
            bac.chemin()
                .join("historique")
                .to_string_lossy()
                .into_owned(),
            "--id".into(),
            id.into(),
            "--vers".into(),
            dest.to_string_lossy().into_owned(),
            "--conflit".into(),
            "ecraser".into(),
        ];
        for s in sources {
            args.push(s.to_string_lossy().into_owned());
        }
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        Self::lancer(bac, &refs)
    }

    /// Lance `verifier --historique H --id ID CHEMIN` dans le bac à sable.
    fn verifier(bac: &BacASable, id: &str, chemin: &Path) -> Self {
        let historique = bac
            .chemin()
            .join("historique")
            .to_string_lossy()
            .into_owned();
        let chemin_s = chemin.to_string_lossy().into_owned();
        let args = [
            "verifier",
            "--historique",
            &historique,
            "--id",
            id,
            &chemin_s,
        ];
        Self::lancer(bac, &args)
    }

    fn journal_texte(&self) -> String {
        format!(
            "{}\nstderr:\n{}",
            self.journal.lock().unwrap().join("\n"),
            self.stderr.lock().unwrap()
        )
    }

    /// Attend qu'une ligne satisfasse `predicat` ; panic explicite au délai
    /// dépassé (avec toutes les lignes reçues).
    fn attendre_sur(
        &mut self,
        description: &str,
        timeout: Duration,
        predicat: impl Fn(&str) -> bool,
    ) -> String {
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
                Ok(ligne) => {
                    if predicat(&ligne) {
                        return ligne;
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

    /// Attend la question « backups » du lot 10.
    fn attendre_question_backups(&mut self) -> String {
        self.attendre_sur("question « backups »", Duration::from_secs(15), |l| {
            l.contains("\"t\":\"question\"") && l.contains("\"q\":\"backups\"")
        })
    }

    fn envoyer(&mut self, commande: &str) {
        let stdin = self.stdin.as_mut().expect("stdin du moteur encore ouvert");
        writeln!(stdin, "{}", commande).expect("écriture sur stdin du moteur");
        stdin.flush().expect("flush de stdin du moteur");
    }

    /// Ferme stdin sans répondre : le moteur lit EOF et doit appliquer le
    /// défaut de la question (« ignorer »).
    fn fermer_stdin(&mut self) {
        drop(self.stdin.take());
    }

    /// Attend l'événement final puis la sortie du processus ; joint les fils
    /// de lecture pour que le journal soit complet. Renvoie (ligne fin, code).
    fn attendre_fin(&mut self, timeout: Duration) -> (String, i32) {
        let ligne = self.attendre_sur("événement final", timeout, |l| {
            l.contains("\"t\":\"fin\"") || l.contains("\"t\":\"erreur\"")
        });
        let limite = Instant::now() + timeout;
        let code = loop {
            if let Ok(Some(statut)) = self.enfant.try_wait() {
                break statut.code().unwrap_or(-1);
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
        };
        for fil in self.fils.drain(..) {
            let _ = fil.join();
        }
        (ligne, code)
    }
}

impl Drop for Moteur {
    fn drop(&mut self) {
        let _ = self.enfant.kill();
        let _ = self.enfant.wait();
        for fil in self.fils.drain(..) {
            let _ = fil.join();
        }
    }
}

/// Prépare un bac à sable avec une source `nouveau.txt` hors de la destination.
fn scenario(nom: &str) -> (BacASable, PathBuf, PathBuf) {
    let bac = BacASable::nouveau(nom);
    let source = bac.chemin().join("src/nouveau.txt");
    let dest = bac.chemin().join("dest");
    ecrire(&source, b"NOUVEAU\n");
    fs::create_dir_all(&dest).expect("création de la destination");
    (bac, source, dest)
}

/// Nom de backup forgé comme `chemin_sauvegarde` : `.<nom>.mimicopy-backup-<pid>-<epoch>-<n>`.
/// L'epoch 1700000000 satisfait le garde-fou epoch >= 1_000_000_000 (revue 10, E).
fn nom_backup(nom: &str, pid: u64, epoch: u64, n: u64) -> String {
    format!(".{}.mimicopy-backup-{}-{}-{}", nom, pid, epoch, n)
}

fn backups_du_dossier(dest: &Path) -> Vec<String> {
    let mut noms: Vec<String> = fs::read_dir(dest)
        .expect("lecture de la destination")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".mimicopy-backup-"))
        .collect();
    noms.sort();
    noms
}

/// Rend le verrou inutilisable (revue 10, B) : `XDG_RUNTIME_DIR/mimicopy`
/// en lien symbolique est refusé par `verifier_dossier` (lot 4) →
/// `acquerir()` échoue → fail-open documenté.
fn casser_le_verrou(bac: &BacASable) {
    let reel = bac.chemin().join("runtime/reel");
    fs::create_dir_all(&reel).expect("création de la cible du lien");
    std::os::unix::fs::symlink(&reel, bac.chemin().join("runtime/mimicopy"))
        .expect("lien symbolique sur le dossier de verrous");
}

// ---------------------------------------------------------------------------
// Restauration (C : hard_link atomique + remove_file)
// ---------------------------------------------------------------------------

#[test]
fn restauration_dun_original_absent_puis_operation_continue() {
    let (bac, source, dest) = scenario("restauration");
    let sauvegarde = dest.join(nom_backup("original.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "restauration", &[&source]);
    let question = m.attendre_question_backups();
    assert!(
        question.contains("\"destination\":\"original.txt\"")
            && question.contains("\"absente\":true"),
        "la question doit décrire le backup et sa destination absente : {}",
        question
    );
    m.envoyer("backups restaurer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code,
        0,
        "l'opération doit réussir : {}\n{}",
        fin,
        m.journal_texte()
    );
    assert_eq!(
        fs::read(dest.join("original.txt")).expect("original restauré"),
        b"ANCIEN\n",
        "le backup doit être installé vers sa destination"
    );
    assert!(
        !sauvegarde.exists(),
        "le backup ne doit plus exister après restauration"
    );
    // L'opération continue après la réponse : la copie est faite et vérifiée.
    assert_eq!(
        fs::read(dest.join("nouveau.txt")).expect("copie faite après la réponse"),
        b"NOUVEAU\n"
    );
    assert!(
        fin.contains("\"resultat\":\"ok\""),
        "résultat ok attendu : {}",
        fin
    );
}

#[test]
fn restauration_necraser_jamais_une_destination_presente() {
    let (bac, source, dest) = scenario("restauration-sans-ecrasement");
    ecrire(&dest.join("present.txt"), b"ICI\n");
    let sauvegarde = dest.join(nom_backup("present.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "restauration-sans-ecrasement", &[&source]);
    let question = m.attendre_question_backups();
    assert!(
        question.contains("\"absente\":false"),
        "la destination existe : l'entrée doit le signaler : {}",
        question
    );
    m.envoyer("backups restaurer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "simple remarque, pas une erreur : {}", fin);
    assert_eq!(
        fs::read(dest.join("present.txt")).expect("destination présente"),
        b"ICI\n",
        "jamais d'écrasement d'une destination existante"
    );
    assert_eq!(
        fs::read(&sauvegarde).expect("backup conservé"),
        b"ANCIEN\n",
        "le backup dont la destination existe n'est pas touché"
    );
    assert!(
        fin.contains("present.txt"),
        "une remarque doit expliquer que le backup n'a pas été restauré : {}",
        fin
    );
}

#[test]
fn destination_reapparue_entre_la_question_et_la_restauration_n_est_pas_ecrassee() {
    // Revue 10 (C) : la restauration est atomique — hard_link échoue avec
    // EEXIST si la destination existe, sans fenêtre de course. Un processus
    // externe crée la destination pendant que la question est ouverte :
    // la restauration doit être refusée proprement, backup intact.
    let (bac, source, dest) = scenario("reapparue");
    let sauvegarde = dest.join(nom_backup("a.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "reapparue", &[&source]);
    m.attendre_question_backups();
    ecrire(&dest.join("a.txt"), b"ENTRE-TEMPS\n");
    m.envoyer("backups restaurer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code, 0,
        "refus propre (EEXIST) = remarque, pas une erreur : {}",
        fin
    );
    assert_eq!(
        fs::read(dest.join("a.txt")).expect("destination réapparue"),
        b"ENTRE-TEMPS\n",
        "la destination réapparue ne doit pas être écrasée"
    );
    assert_eq!(
        fs::read(&sauvegarde).expect("backup conservé"),
        b"ANCIEN\n",
        "le backup est conservé quand sa destination est réapparue"
    );
    assert!(
        fin.contains("a.txt"),
        "une remarque doit signaler le refus : {}",
        fin
    );
}

#[test]
fn backup_disparu_pendant_la_deliberation_remarque_et_operation_reussit() {
    // Revue 10b (M1 + M3) : le backup est supprimé par un processus externe
    // pendant la délibération → re-vérification avant l'acte : remarque
    // explicite nommant le backup, AUCUN acte, AUCUNE erreur de
    // planification — l'opération de copie poursuit et réussit (code 0).
    // Arbitrage M3 : le sens sûr est « acte ≤ consentement » (on fait moins
    // que prévu, jamais plus).
    let (bac, source, dest) = scenario("backup-disparu");
    let sauvegarde_a = dest.join(nom_backup("a.txt", 101, 1700000000, 0));
    let sauvegarde_b = dest.join(nom_backup("b.txt", 102, 1700000000, 0));
    ecrire(&sauvegarde_a, b"A\n");
    ecrire(&sauvegarde_b, b"B\n");

    let mut m = Moteur::copier(&bac, "backup-disparu", &[&source]);
    m.attendre_question_backups();
    fs::remove_file(&sauvegarde_a).expect("suppression externe du backup a");
    m.envoyer("backups restaurer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code,
        0,
        "M3 : un échec de l'acte de restauration est une REMARQUE, pas une erreur (code 0) : {}\n{}",
        fin,
        m.journal_texte()
    );
    assert!(
        fin.contains("\"resultat\":\"ok\""),
        "l'opération réussit : {}",
        fin
    );
    assert_eq!(
        fs::read(dest.join("b.txt")).expect("b restauré"),
        b"B\n",
        "les autres restaurations continuent"
    );
    assert!(
        !dest.join("a.txt").exists(),
        "a n'a pas pu être restauré (backup disparu)"
    );
    assert_eq!(
        fs::read(dest.join("nouveau.txt")).expect("copie faite"),
        b"NOUVEAU\n",
        "l'opération de copie poursuit et réussit"
    );
    assert!(
        fin.contains("a.txt"),
        "une remarque explicite doit nommer le backup : {}",
        fin
    );
}

#[test]
fn backup_remplace_par_un_lien_pendant_la_deliberation_n_est_pas_restaure() {
    // Revue 10b (M1) : pendant la délibération utilisateur (fenêtre de
    // minutes, pas microsecondes), un processus externe remplace le backup
    // par un LIEN SYMBOLIQUE. hard_link ne déréférence pas les liens : sans
    // re-vérification, la destination deviendrait un lien vers la cible
    // choisie et le nom du backup serait supprimé — l'acte différerait du
    // consentement. La re-vérification juste avant hard_link doit refuser
    // proprement : remarque explicite, AUCUN acte, lien conservé, code 0.
    let (bac, source, dest) = scenario("m1-lien");
    let sauvegarde = dest.join(nom_backup("original.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "m1-lien", &[&source]);
    m.attendre_question_backups();
    // Interférence externe pendant la délibération : le backup devient un lien.
    fs::remove_file(&sauvegarde).expect("suppression externe du backup");
    std::os::unix::fs::symlink(bac.chemin().join("src/nouveau.txt"), &sauvegarde)
        .expect("lien symbolique à la place du backup");
    m.envoyer("backups restaurer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code,
        0,
        "refus propre = remarque, pas une erreur : {}\n{}",
        fin,
        m.journal_texte()
    );
    assert!(
        fs::symlink_metadata(dest.join("original.txt")).is_err(),
        "M1 : la destination ne doit PAS être créée (le backup n'est plus un fichier régulier)"
    );
    let meta = fs::symlink_metadata(&sauvegarde).expect("le lien est conservé");
    assert!(
        meta.file_type().is_symlink(),
        "le lien symbolique à la place du backup est conservé"
    );
    assert!(
        fin.contains("original.txt"),
        "une remarque explicite doit nommer le backup : {}",
        fin
    );
    assert!(
        fin.contains("\"resultat\":\"ok\""),
        "l'opération poursuit et réussit : {}",
        fin
    );
    assert_eq!(
        fs::read(dest.join("nouveau.txt")).expect("copie faite"),
        b"NOUVEAU\n",
        "la copie, elle, a bien eu lieu"
    );
}

#[test]
fn backup_conserve_est_re_detecte_lors_de_l_operation_suivante() {
    // Revue 10b (M3) : un backup conservé (ici : restauration refusée car la
    // destination existe) doit être re-détecté et re-proposé au run suivant.
    let (bac, source, dest) = scenario("re-detection");
    ecrire(&dest.join("present.txt"), b"ICI\n");
    let sauvegarde = dest.join(nom_backup("present.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");

    // Run 1 : restauration refusée (destination existe), backup conservé.
    let mut m1 = Moteur::copier(&bac, "re-detection-1", &[&source]);
    m1.attendre_question_backups();
    m1.envoyer("backups restaurer");
    let (fin1, code1) = m1.attendre_fin(Duration::from_secs(15));
    assert_eq!(code1, 0, "run 1 : {}", fin1);
    assert_eq!(fs::read(&sauvegarde).expect("backup conservé"), b"ANCIEN\n");

    // Run 2 : le backup est re-détecté, la question est reposée.
    let mut m2 = Moteur::copier(&bac, "re-detection-2", &[&source]);
    let question = m2.attendre_question_backups();
    assert!(
        question.contains("\"n\":1") && question.contains("present.txt"),
        "le backup conservé doit être re-proposé au run suivant : {}",
        question
    );
    m2.envoyer("backups ignorer");
    let (fin2, code2) = m2.attendre_fin(Duration::from_secs(15));
    assert_eq!(code2, 0, "run 2 : {}", fin2);
    assert_eq!(
        fs::read(&sauvegarde).expect("backup toujours là"),
        b"ANCIEN\n"
    );
}

#[test]
fn double_backup_pour_une_meme_destination_absente() {
    // Arbitrage documenté (revue 10, H) : deux backups pour la même
    // destination absente — le premier (ordre trié) est restauré, le second
    // est refusé proprement (EEXIST) et conservé avec remarque. Jamais
    // d'écrasement, rien perdu.
    let (bac, source, dest) = scenario("double-backup");
    let s1 = dest.join(nom_backup("f.txt", 101, 1700000000, 0));
    let s2 = dest.join(nom_backup("f.txt", 101, 1700000000, 1));
    ecrire(&s1, b"PREMIER\n");
    ecrire(&s2, b"SECOND\n");

    let mut m = Moteur::copier(&bac, "double-backup", &[&source]);
    m.attendre_question_backups();
    m.envoyer("backups restaurer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "le second backup sauté est une remarque : {}", fin);
    assert_eq!(
        fs::read(dest.join("f.txt")).expect("destination restaurée"),
        b"PREMIER\n",
        "le premier backup (ordre trié) est restauré"
    );
    assert!(!s1.exists(), "le premier backup a été consommé");
    assert_eq!(
        fs::read(&s2).expect("second backup conservé"),
        b"SECOND\n",
        "le second backup est conservé (destination désormais présente)"
    );
    assert!(
        fin.contains("f.txt"),
        "une remarque doit expliquer le saut du second backup : {}",
        fin
    );
}

#[test]
fn restauration_preserve_les_noms_non_utf8() {
    // Revue 10 (G) : le parsing se fait sur les octets (OsStr), pas sur
    // to_string_lossy — un nom de destination non-UTF8 ne doit pas être
    // manglé (U+FFFD) lors de la restauration.
    let (bac, source, dest) = scenario("non-utf8");
    let nom_destination = OsString::from_vec(b"photo\xff.jpg".to_vec());
    let nom_sauvegarde =
        OsString::from_vec(b".photo\xff.jpg.mimicopy-backup-101-1700000000-0".to_vec());
    let sauvegarde = dest.join(&nom_sauvegarde);
    ecrire(&sauvegarde, b"PHOTO\n");

    let mut m = Moteur::copier(&bac, "non-utf8", &[&source]);
    m.attendre_question_backups();
    m.envoyer("backups restaurer");
    let (_fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "restauration non-UTF8 : {}", m.journal_texte());
    assert_eq!(
        fs::read(dest.join(&nom_destination)).expect("fichier restauré sous son nom exact"),
        b"PHOTO\n",
        "le nom non-UTF8 doit être préservé octet par octet"
    );
    assert!(!sauvegarde.exists(), "le backup a été consommé");
    // Aucun fichier ne doit porter un nom « manglé » : on compare les OCTETS
    // (to_string_lossy introduirait lui-même un U+FFFD à l'inspection). Un nom
    // corrompu contiendrait l'encodage UTF-8 de U+FFFD (EF BF BD).
    for entree in fs::read_dir(&dest)
        .expect("lecture de la destination")
        .filter_map(Result::ok)
    {
        let octets = entree.file_name();
        assert!(
            !octets.as_bytes().windows(3).any(|w| w == b"\xef\xbf\xbd"),
            "aucun nom ne doit contenir l'encodage de U+FFFD : {:?}",
            octets
        );
    }
}

// ---------------------------------------------------------------------------
// Ignorer / fermeture / réponses particulières
// ---------------------------------------------------------------------------

#[test]
fn ignorer_conserve_tout_et_l_operation_continue() {
    let (bac, source, dest) = scenario("ignorer");
    let sauvegarde = dest.join(nom_backup("original.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "ignorer", &[&source]);
    m.attendre_question_backups();
    m.envoyer("backups ignorer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "ignorer n'est pas une erreur : {}", fin);
    assert_eq!(fs::read(&sauvegarde).expect("backup conservé"), b"ANCIEN\n");
    assert!(!dest.join("original.txt").exists());
    assert_eq!(
        fs::read(dest.join("nouveau.txt")).expect("copie faite"),
        b"NOUVEAU\n",
        "l'opération continue après « ignorer »"
    );
}

#[test]
fn fermeture_sans_reponse_equivaut_a_ignorer() {
    // EOF sur stdin (interface fermée, processus père mort) : le défaut de
    // la question est « ignorer » — jamais d'annulation de l'opération.
    let (bac, source, dest) = scenario("eof");
    let sauvegarde = dest.join(nom_backup("original.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "eof", &[&source]);
    m.attendre_question_backups();
    m.fermer_stdin();
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "EOF = ignorer, pas une annulation : {}", fin);
    assert_eq!(fs::read(&sauvegarde).expect("backup conservé"), b"ANCIEN\n");
    assert!(!dest.join("original.txt").exists());
    assert_eq!(
        fs::read(dest.join("nouveau.txt")).expect("copie faite"),
        b"NOUVEAU\n"
    );
}

#[test]
fn reponse_invalide_equivaut_a_ignorer_avec_remarque() {
    // Arbitrage lot 10 (soumis à revue) : une réponse inconnue ne doit jamais
    // annuler l'opération ni agir ; repli fail-safe sur « ignorer », journalisé.
    let (bac, source, dest) = scenario("reponse-invalide");
    let sauvegarde = dest.join(nom_backup("original.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "reponse-invalide", &[&source]);
    m.attendre_question_backups();
    m.envoyer("backups n-import-quoi");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code, 0,
        "réponse invalide = ignorer, pas une erreur : {}",
        fin
    );
    assert_eq!(fs::read(&sauvegarde).expect("backup conservé"), b"ANCIEN\n");
    assert!(!dest.join("original.txt").exists());
    assert_eq!(
        fs::read(dest.join("nouveau.txt")).expect("copie faite"),
        b"NOUVEAU\n"
    );
    assert!(
        fin.contains("invalide") || fin.contains("ignorer"),
        "une remarque doit journaliser le repli : {}",
        fin
    );
}

#[test]
fn annuler_pendant_la_question_ne_touche_pas_aux_backups() {
    // Revue 10 (H) : la commande GLOBALE « annuler » interrompt l'opération
    // (code 2) comme partout ailleurs, mais la question « backups », elle,
    // ne touche à rien : le backup est intact, rien n'est restauré/supprimé.
    let (bac, source, dest) = scenario("annuler-question");
    let sauvegarde = dest.join(nom_backup("original.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "annuler-question", &[&source]);
    m.attendre_question_backups();
    m.envoyer("annuler");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 2, "annulation globale = code 2 : {}", fin);
    assert!(
        fin.contains("\"resultat\":\"annule\""),
        "résultat annulé attendu : {}",
        fin
    );
    assert_eq!(
        fs::read(&sauvegarde).expect("backup intact"),
        b"ANCIEN\n",
        "la question n'a rien fait aux backups"
    );
    assert!(!dest.join("original.txt").exists(), "rien n'a été restauré");
}

#[test]
fn double_reponse_seule_la_premiere_est_appliquee() {
    // Revue 10 (H) : deux lignes de réponse envoyées coup sur coup — seule
    // la première est consommée par la question ; la seconde reste sans
    // effet (aucune question suivante ne la consistent).
    let (bac, source, dest) = scenario("double-reponse");
    let s_a = dest.join(nom_backup("a.txt", 101, 1700000000, 0));
    ecrire(&s_a, b"A\n");
    ecrire(&dest.join("b.txt"), b"B-ICI\n");
    let s_b = dest.join(nom_backup("b.txt", 102, 1700000000, 0));
    ecrire(&s_b, b"B-ANCIEN\n");

    let mut m = Moteur::copier(&bac, "double-reponse", &[&source]);
    m.attendre_question_backups();
    m.envoyer("backups restaurer");
    m.envoyer("backups supprimer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "seule la première réponse s'applique : {}", fin);
    assert_eq!(
        fs::read(dest.join("a.txt")).expect("a restauré"),
        b"A\n",
        "la première réponse (restaurer) a été appliquée"
    );
    assert_eq!(
        fs::read(&s_b).expect("backup b conservé"),
        b"B-ANCIEN\n",
        "la seconde réponse (supprimer) ne doit PAS être appliquée"
    );
    assert_eq!(fs::read(dest.join("b.txt")).expect("b intact"), b"B-ICI\n");
}

// ---------------------------------------------------------------------------
// Suppression (A : destination FICHIER RÉGULIER exigée)
// ---------------------------------------------------------------------------

#[test]
fn suppression_limitée_aux_backups_dont_la_destination_existe() {
    let (bac, source, dest) = scenario("suppression");
    ecrire(&dest.join("present.txt"), b"ICI\n");
    let sauvegarde_presente = dest.join(nom_backup("present.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde_presente, b"ANCIEN\n");
    let sauvegarde_absente = dest.join(nom_backup("absent.txt", 102, 1700000000, 0));
    ecrire(&sauvegarde_absente, b"SEULE COPIE\n");

    let mut m = Moteur::copier(&bac, "suppression", &[&source]);
    let question = m.attendre_question_backups();
    assert!(
        question.contains("\"n_absentes\":1") && question.contains("\"n_presentes\":1"),
        "la question doit compter restaurables et supprimables : {}",
        question
    );
    assert!(
        question.contains("\"supprimable\":true") && question.contains("\"supprimable\":false"),
        "chaque entrée doit porter son état de supprimabilité : {}",
        question
    );
    m.envoyer("backups supprimer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code, 0,
        "la conservation protégée est une remarque : {}",
        fin
    );
    assert!(
        !sauvegarde_presente.exists(),
        "le backup dont la destination existe est supprimé"
    );
    assert_eq!(
        fs::read(dest.join("present.txt")).expect("destination présente"),
        b"ICI\n",
        "la destination existante n'est pas touchée"
    );
    assert_eq!(
        fs::read(&sauvegarde_absente).expect("backup protégé conservé"),
        b"SEULE COPIE\n",
        "JAMAIS de suppression d'un backup dont la destination est absente"
    );
    assert!(
        fin.contains("absent.txt"),
        "une remarque explicite doit nommer le backup protégé : {}",
        fin
    );
}

#[test]
fn supprimer_ne_touche_jamais_un_backup_sans_destination() {
    let (bac, source, dest) = scenario("suppression-protegee");
    let sauvegarde = dest.join(nom_backup("absent.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"SEULE COPIE\n");

    let mut m = Moteur::copier(&bac, "suppression-protegee", &[&source]);
    m.attendre_question_backups();
    m.envoyer("backups supprimer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "conservation = remarque, pas une erreur : {}", fin);
    assert_eq!(
        fs::read(&sauvegarde).expect("backup protégé conservé"),
        b"SEULE COPIE\n",
        "même sur demande explicite de suppression, ce backup est intangable"
    );
    assert!(
        fin.contains("absent.txt") && fin.contains("conserv"),
        "une remarque explicite doit expliquer la conservation : {}",
        fin
    );
}

#[test]
fn suppression_refusee_quand_la_destination_est_un_dossier() {
    // Revue 10 (bloquant A) : une destination qui est un DOSSIER ne doit
    // jamais faire supprimer le backup — c'est peut-être la seule copie.
    // Témoin : un backup dont la destination est un fichier régulier DOIT,
    // lui, être supprimé (la suppression reste possible quand c'est sûr).
    let (bac, source, dest) = scenario("suppression-dossier");
    fs::create_dir_all(dest.join("dos")).expect("création du dossier destination");
    ecrire(&dest.join("dos/contenu.txt"), b"DEDANS\n");
    let sauvegarde_dos = dest.join(nom_backup("dos", 101, 1700000000, 0));
    ecrire(&sauvegarde_dos, b"SEULE COPIE\n");
    ecrire(&dest.join("controle.txt"), b"ICI\n");
    let sauvegarde_controle = dest.join(nom_backup("controle.txt", 102, 1700000000, 0));
    ecrire(&sauvegarde_controle, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "suppression-dossier", &[&source]);
    let question = m.attendre_question_backups();
    assert!(
        question.contains("\"n_presentes\":1"),
        "seul le témoin (fichier régulier) compte comme supprimable : {}",
        question
    );
    m.envoyer("backups supprimer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "conservation = remarque : {}", fin);
    assert_eq!(
        fs::read(&sauvegarde_dos).expect("backup du dossier CONSERVÉ"),
        b"SEULE COPIE\n",
        "BLOQUANT A : le backup dont la destination est un dossier ne doit jamais être supprimé"
    );
    assert!(
        dest.join("dos/contenu.txt").exists(),
        "le dossier destination est intact"
    );
    assert!(
        !sauvegarde_controle.exists(),
        "témoin : le backup à destination fichier régulier est bien supprimé"
    );
    assert_eq!(
        fs::read(dest.join("controle.txt")).expect("témoin intact"),
        b"ICI\n"
    );
    assert!(
        fin.contains("dos"),
        "une remarque explicite doit nommer le backup conservé : {}",
        fin
    );
}

#[test]
fn suppression_refusee_quand_la_destination_est_un_lien_symbolique() {
    // Revue 10 (bloquant A) : lien symbolique VALIDE ou CASSÉ — dans les
    // deux cas la destination n'est pas un fichier régulier → backup
    // CONSERVÉ. (symlink_metadata ne suit pas les liens : un lien cassé
    // « existe » bien au sens de l'état.)
    let (bac, source, dest) = scenario("suppression-lien");
    std::os::unix::fs::symlink("cible-inexistante", dest.join("lien-casse")).expect("lien cassé");
    let s_casse = dest.join(nom_backup("lien-casse", 101, 1700000000, 0));
    ecrire(&s_casse, b"SEULE COPIE CASSEE\n");
    std::os::unix::fs::symlink(
        bac.chemin().join("src/nouveau.txt"),
        dest.join("lien-valide"),
    )
    .expect("lien valide");
    let s_valide = dest.join(nom_backup("lien-valide", 102, 1700000000, 0));
    ecrire(&s_valide, b"SEULE COPIE VALIDE\n");
    ecrire(&dest.join("controle.txt"), b"ICI\n");
    let s_controle = dest.join(nom_backup("controle.txt", 103, 1700000000, 0));
    ecrire(&s_controle, b"ANCIEN\n");

    let mut m = Moteur::copier(&bac, "suppression-lien", &[&source]);
    let question = m.attendre_question_backups();
    assert!(
        question.contains("\"n_presentes\":1"),
        "seul le témoin compte comme supprimable : {}",
        question
    );
    m.envoyer("backups supprimer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "conservation = remarque : {}", fin);
    assert_eq!(
        fs::read(&s_casse).expect("backup du lien cassé CONSERVÉ"),
        b"SEULE COPIE CASSEE\n",
        "BLOQUANT A : lien cassé → backup conservé"
    );
    assert_eq!(
        fs::read(&s_valide).expect("backup du lien valide CONSERVÉ"),
        b"SEULE COPIE VALIDE\n",
        "BLOQUANT A : lien valide → backup conservé"
    );
    assert!(
        fs::symlink_metadata(dest.join("lien-casse")).is_ok()
            && fs::symlink_metadata(dest.join("lien-valide")).is_ok(),
        "les liens destinations sont intacts"
    );
    assert!(
        !s_controle.exists(),
        "témoin : le backup à destination fichier régulier est bien supprimé"
    );
    assert!(
        fin.contains("lien-casse") && fin.contains("lien-valide"),
        "des remarques explicites doivent nommer les backups conservés : {}",
        fin
    );
}

#[test]
fn plus_de_100_backups_les_compteurs_sont_exhaustifs() {
    // Revue 10 (F, côté moteur) : 150 backups, liste de la question tronquée
    // à 100 entrées mais compteurs exhaustifs (n=150, n_presentes=150) ; la
    // suppression s'applique aux 150, pas seulement aux 100 listés.
    let (bac, source, dest) = scenario("cent-cinquante");
    for i in 0..150 {
        let nom = format!("f{:03}.txt", i);
        ecrire(&dest.join(&nom), b"ICI\n");
        ecrire(
            &dest.join(nom_backup(&nom, 101, 1700000000, i)),
            b"ANCIEN\n",
        );
    }

    let mut m = Moteur::copier(&bac, "cent-cinquante", &[&source]);
    let question = m.attendre_question_backups();
    assert!(
        question.contains("\"n\":150") && question.contains("\"n_presentes\":150"),
        "les compteurs doivent être exhaustifs : {}",
        question.chars().take(400).collect::<String>()
    );
    assert_eq!(
        question.matches("\"supprimable\":true").count(),
        100,
        "la liste doit être tronquée à 100 entrées"
    );
    m.envoyer("backups supprimer");
    let (fin, code) = m.attendre_fin(Duration::from_secs(30));

    assert_eq!(code, 0, "suppression des 150 : {}", fin);
    assert!(
        backups_du_dossier(&dest).is_empty(),
        "les 150 backups doivent être supprimés (pas seulement les 100 listés) : {:?}",
        backups_du_dossier(&dest)
    );
    for i in 0..150 {
        assert_eq!(
            fs::read(dest.join(format!("f{:03}.txt", i))).expect("destination intacte"),
            b"ICI\n"
        );
    }
}

// ---------------------------------------------------------------------------
// Parsing du nom de backup (E, G)
// ---------------------------------------------------------------------------

#[test]
fn suffixe_date_n_est_pas_un_backup() {
    // Revue 10 (E) : garde-fou epoch >= 1_000_000_000. Un fichier au motif
    // « date » (.config.mimicopy-backup-2024-01-15) a un epoch minuscule →
    // ignoré : pas classé backup, aucune question, aucune suppression, même
    // si sa « destination » existe.
    let (bac, source, dest) = scenario("suffixe-date");
    ecrire(&dest.join("config"), b"VRAIE CONFIG\n");
    ecrire(
        &dest.join(".config.mimicopy-backup-2024-01-15"),
        b"FAUX BACKUP\n",
    );

    let mut m = Moteur::copier(&bac, "suffixe-date", &[&source]);
    // stdin reste ouvert et sans réponse : si une question était posée, le
    // moteur resterait bloqué et le délai dépassé ferait échouer le test.
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code,
        0,
        "aucune question ne doit être posée : {}\n{}",
        fin,
        m.journal_texte()
    );
    assert!(
        !m.journal_texte().contains("\"q\":\"backups\""),
        "aucun événement question « backups » attendu : {}",
        m.journal_texte()
    );
    assert_eq!(
        fs::read(dest.join(".config.mimicopy-backup-2024-01-15")).expect("fichier intact"),
        b"FAUX BACKUP\n",
        "le fichier au suffixe date ne doit pas être touché"
    );
    assert_eq!(
        fs::read(dest.join("config")).expect("config intacte"),
        b"VRAIE CONFIG\n"
    );
}

#[test]
fn restauration_gere_les_noms_a_points_et_le_motif_dans_le_nom() {
    // Nom à points : `.archive.tar.gz.mimicopy-backup-...` -> `archive.tar.gz`.
    // Nom contenant lui-même le motif : le suffixe est pris à la DERNIÈRE
    // occurrence de `.mimicopy-backup-` (rfind), donc
    // `.rapport.mimicopy-backup-2023.mimicopy-backup-...` -> `rapport.mimicopy-backup-2023`.
    let (bac, source, dest) = scenario("noms-a-points");
    let s1 = dest.join(nom_backup("archive.tar.gz", 101, 1700000000, 0));
    let s2 = dest.join(nom_backup(
        "rapport.mimicopy-backup-2023",
        102,
        1700000000,
        0,
    ));
    ecrire(&s1, b"ARCHIVE\n");
    ecrire(&s2, b"RAPPORT\n");

    let mut m = Moteur::copier(&bac, "noms-a-points", &[&source]);
    let question = m.attendre_question_backups();
    assert!(
        question.contains("\"destination\":\"archive.tar.gz\"")
            && question.contains("\"destination\":\"rapport.mimicopy-backup-2023\""),
        "les destinations déduites doivent être exactes : {}",
        question
    );
    m.envoyer("backups restaurer");
    let (_fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code,
        0,
        "restauration des noms à points : {}",
        m.journal_texte()
    );
    assert_eq!(
        fs::read(dest.join("archive.tar.gz")).expect("archive restaurée"),
        b"ARCHIVE\n"
    );
    assert_eq!(
        fs::read(dest.join("rapport.mimicopy-backup-2023")).expect("rapport restauré"),
        b"RAPPORT\n"
    );
}

#[test]
fn fichiers_au_motif_approchant_ne_declenchent_aucune_question() {
    // Ne touchent que les fichiers réguliers correspondant EXACTEMENT au
    // motif : pas de point initial, suffixe non numérique, dossier, lien.
    // stdin reste ouvert et sans réponse : si une question était posée, le
    // moteur resterait bloqué et le délai dépassé ferait échouer le test.
    let (bac, source, dest) = scenario("motif-approchant");
    ecrire(&dest.join(".note.mimicopy-backup-x"), b"NOTE\n"); // suffixe non numérique
    ecrire(&dest.join("sans-point.mimicopy-backup-1-2-3"), b"SANS\n"); // pas de point initial
    ecrire(&dest.join(".court.mimicopy-backup-1-2"), b"COURT\n"); // deux nombres seulement
    ecrire(&dest.join(".date.mimicopy-backup-2024-01-15"), b"DATE\n"); // epoch < 1e9 (revue 10, E)
    fs::create_dir_all(dest.join(nom_backup("dossier", 101, 1700000000, 0)))
        .expect("dossier au motif");
    std::os::unix::fs::symlink(
        bac.chemin().join("src/nouveau.txt"),
        dest.join(nom_backup("lien", 101, 1700000000, 0)),
    )
    .expect("lien au motif");

    let mut m = Moteur::copier(&bac, "motif-approchant", &[&source]);
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code,
        0,
        "aucune question ne doit être posée : {}\n{}",
        fin,
        m.journal_texte()
    );
    assert!(
        !m.journal_texte().contains("\"q\":\"backups\""),
        "aucun événement question « backups » attendu : {}",
        m.journal_texte()
    );
    for nom in [
        ".note.mimicopy-backup-x",
        "sans-point.mimicopy-backup-1-2-3",
        ".court.mimicopy-backup-1-2",
        ".date.mimicopy-backup-2024-01-15",
    ] {
        assert!(dest.join(nom).exists(), "{} ne doit pas être touché", nom);
    }
    assert!(dest
        .join(nom_backup("dossier", 101, 1700000000, 0))
        .is_dir());
    assert_eq!(backups_du_dossier(&dest).len(), 6, "rien n'a été supprimé");
}

// ---------------------------------------------------------------------------
// Verrou (B) et mode verifier (H)
// ---------------------------------------------------------------------------

#[test]
fn aucune_question_si_le_verrou_n_est_pas_acquis() {
    // Revue 10 (bloquant B) : en fail-open du verrou (lot 4), on ne scanne
    // PAS — sans coordination, un backup visible peut être ACTIF (appartenant
    // à un autre moteur). Aucune question « backups », backups intacts,
    // opération menée à terme normalement.
    let (bac, source, dest) = scenario("fail-open");
    let sauvegarde = dest.join(nom_backup("original.txt", 101, 1700000000, 0));
    ecrire(&sauvegarde, b"ANCIEN\n");
    casser_le_verrou(&bac);

    let mut m = Moteur::copier(&bac, "fail-open", &[&source]);
    // stdin reste ouvert et sans réponse : sur la v1 (qui scanne malgré le
    // fail-open), la question est posée et le moteur reste bloqué → délai
    // dépassé → rouge. Sur la version corrigée, aucune question.
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(
        code,
        0,
        "l'opération doit se mener à terme sans question : {}\n{}",
        fin,
        m.journal_texte()
    );
    assert!(
        !m.journal_texte().contains("\"q\":\"backups\""),
        "BLOQUANT B : aucune question « backups » sans verrou acquis : {}",
        m.journal_texte()
    );
    assert!(
        fin.contains("Verrou de destination impossible"),
        "le fail-open du verrou doit être journalisé : {}",
        fin
    );
    assert_eq!(
        fs::read(&sauvegarde).expect("backup intact"),
        b"ANCIEN\n",
        "aucun backup touché sans verrou"
    );
    assert!(!dest.join("original.txt").exists(), "rien n'a été restauré");
    assert_eq!(
        fs::read(dest.join("nouveau.txt")).expect("copie faite"),
        b"NOUVEAU\n",
        "l'opération poursuit normalement"
    );
}

#[test]
fn verifier_ne_scanne_pas_les_backups() {
    // Revue 10 (H) : le mode verifier n'a pas de destination unique et ne
    // scanne pas — les backups y sont de toute façon exclus de la
    // vérification (contains(".mimicopy-backup-")).
    let (bac, _source, dest) = scenario("verifier");
    ecrire(
        &dest.join(nom_backup("original.txt", 101, 1700000000, 0)),
        b"ANCIEN\n",
    );

    let mut m = Moteur::verifier(&bac, "verifier", &dest);
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "vérification nominale : {}", fin);
    assert!(
        !m.journal_texte().contains("\"q\":\"backups\""),
        "aucune question « backups » en mode verifier : {}",
        m.journal_texte()
    );
    assert_eq!(backups_du_dossier(&dest).len(), 1, "le backup est intact");
}

#[test]
fn sans_aucun_backup_aucune_question_n_est_possee() {
    // Cas nominal : destination saine, le comportement est inchangé.
    let (bac, source, dest) = scenario("sans-backup");
    ecrire(&dest.join("deja.txt"), b"DEJA\n");

    let mut m = Moteur::copier(&bac, "sans-backup", &[&source]);
    let (fin, code) = m.attendre_fin(Duration::from_secs(15));

    assert_eq!(code, 0, "copie nominale : {}", fin);
    assert!(
        !m.journal_texte().contains("\"q\":\"backups\""),
        "aucune question sans backup : {}",
        m.journal_texte()
    );
    assert_eq!(
        fs::read(dest.join("nouveau.txt")).expect("copie"),
        b"NOUVEAU\n"
    );
}
