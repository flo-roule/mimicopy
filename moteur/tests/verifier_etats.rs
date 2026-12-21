#![cfg(unix)]

//! Lot 2.2 — Distinguer les fichiers non vérifiés dans `verifier`.
//!
//! Un fichier « modifie » (taille ou date différente de l'attribut enregistré),
//! un fichier « sans_empreinte » (ni attribut, ni entrée --attendu) ou un chemin
//! listé dans --attendu mais absent du disque ne doivent pas retourner « ok » :
//! ils provoquent un code de retour non nul et un événement final
//! « resultat »: « erreurs ». Les états restent distingués dans les événements
//! JSON et l'historique : seul le code de retour change.
//!
//! Complément arbitré : un dossier illisible dans l'arborescence vérifiée
//! fait échouer la vérification (comme à la copie), et les exclusions
//! (--exclure et fichiers temporaires/de sauvegarde) y sont appliquées.
//!
//! Lot 7 — Aligner les compteurs sur le code de retour (section en fin de
//! fichier) : « modifie » et « sans_empreinte » sont comptés comme des
//! erreurs dans le champ « erreurs » des événements progres, dans le champ
//! « echecs » de l'événement fin et dans les compteurs de l'historique.

use std::collections::hash_map::DefaultHasher;
use std::ffi::CString;
use std::fs;
use std::hash::Hasher;
use std::io::{BufRead, BufReader, Write};
use std::os::raw::c_char;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

extern "C" {
    fn setxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_char,
        size: usize,
        flags: i32,
    ) -> i32;
    fn removexattr(path: *const c_char, name: *const c_char) -> i32;
    fn flock(fd: i32, operation: i32) -> i32;
}

// Bit de flock(2) sous Linux (valeur de l'ABI, stable) : verrou exclusif.
const LOCK_EX: i32 = 2;

const ATTRIBUT: &str = "user.mimicopy";

struct BacASable {
    racine: PathBuf,
}

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-verifier-etats-{}-{}",
            std::process::id(),
            nom
        ));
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

fn commande(bac: &BacASable) -> Command {
    let mut commande = Command::new(env!("CARGO_BIN_EXE_mimicopy-moteur"));
    commande
        .env("HOME", bac.chemin().join("home"))
        .env("XDG_DATA_HOME", bac.chemin().join("data"))
        .env("XDG_CONFIG_HOME", bac.chemin().join("config"))
        .env("XDG_RUNTIME_DIR", bac.chemin().join("runtime"));
    commande
}

fn copier(bac: &BacASable, id: &str, destination: &Path, conflit: &str, source: &Path) -> Output {
    fs::create_dir_all(destination).expect("création de la destination");
    let mut cmd = commande(bac);
    cmd.arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg(id)
        .arg("--vers")
        .arg(destination)
        .arg("--conflit")
        .arg(conflit)
        .arg(source);
    cmd.output().expect("exécution du moteur")
}

fn verifier(bac: &BacASable, id: &str, chemins: &[&Path]) -> Output {
    verifier_args(bac, id, &[], chemins)
}

fn verifier_args(bac: &BacASable, id: &str, options: &[&str], chemins: &[&Path]) -> Output {
    let mut cmd = commande(bac);
    cmd.arg("verifier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg(id);
    for o in options {
        cmd.arg(o);
    }
    for c in chemins {
        cmd.arg(c);
    }
    cmd.output().expect("exécution du moteur")
}

fn journal(sortie: &Output) -> String {
    format!(
        "code={:?}\nstdout:\n{}\nstderr:\n{}",
        sortie.status.code(),
        String::from_utf8_lossy(&sortie.stdout),
        String::from_utf8_lossy(&sortie.stderr)
    )
}

/// Valeur de « resultat » dans l'événement final « fin », si présent.
fn resultat_final(sortie: &Output) -> Option<String> {
    let texte = String::from_utf8_lossy(&sortie.stdout);
    let ligne = texte.lines().find(|l| l.contains("\"t\":\"fin\""))?;
    let reste = ligne.split("\"resultat\":\"").nth(1)?;
    Some(reste.split('"').next()?.to_string())
}

/// Remarques journalisées dans l'événement final « fin ».
fn remarques_finales(sortie: &Output) -> String {
    let texte = String::from_utf8_lossy(&sortie.stdout);
    match texte.lines().find(|l| l.contains("\"t\":\"fin\"")) {
        Some(ligne) => match ligne.split("\"remarques\":").nth(1) {
            Some(reste) => reste.to_string(),
            None => String::new(),
        },
        None => String::new(),
    }
}

/// Le système de fichiers du bac à sable garde-t-il les attributs étendus ?
/// Sinon les tests qui reposent sur l'attribut de copie sont ignorés.
fn attributs_supportes(bac: &BacASable) -> bool {
    let sonde = bac.chemin().join("sonde-xattr");
    ecrire(&sonde, b"sonde\n");
    let c = CString::new(sonde.as_os_str().as_bytes()).expect("chemin de la sonde");
    let n = CString::new(ATTRIBUT).expect("nom de l'attribut");
    let ok = unsafe { setxattr(c.as_ptr(), n.as_ptr(), b"x".as_ptr() as *const c_char, 1, 0) } == 0;
    let _ = fs::remove_file(&sonde);
    ok
}

fn retirer_attribut(chemin: &Path) {
    let c = CString::new(chemin.as_os_str().as_bytes()).expect("chemin du fichier");
    let n = CString::new(ATTRIBUT).expect("nom de l'attribut");
    let r = unsafe { removexattr(c.as_ptr(), n.as_ptr()) };
    assert_eq!(r, 0, "removexattr a échoué sur {}", chemin.display());
}

/// UID effectif du processus, lu dans /proc/self/status (sans dépendance libc).
/// Renvoie None si la lecture échoue (système sans /proc).
fn uid_effectif() -> Option<u32> {
    let texte = fs::read_to_string("/proc/self/status").ok()?;
    let ligne = texte.lines().find(|l| l.starts_with("Uid:"))?;
    // Champs : réel, effectif, sauvegardé, filesystem.
    ligne.split_whitespace().nth(2)?.parse().ok()
}

/// Copie un fichier dans le bac à sable et renvoie le chemin de la copie.
/// Une source fichier est copiée directement dans la destination, sans
/// reprendre le nom de son dossier parent.
fn copie(bac: &BacASable, nom: &str, contenu: &[u8]) -> PathBuf {
    let source = bac.chemin().join("src").join(nom);
    let destination = bac.chemin().join("dest");
    ecrire(&source, contenu);
    let sortie = copier(bac, "copie", &destination, "intelligent", &source);
    assert!(
        sortie.status.success(),
        "la copie de préparation doit réussir : {}",
        journal(&sortie)
    );
    destination.join(nom)
}

/// Copie un dossier source dans le bac à sable et renvoie le chemin de sa copie
/// (un dossier source est recopié sous son propre nom dans la destination).
fn copie_dossier(bac: &BacASable, nom: &str) -> PathBuf {
    let source = bac.chemin().join(nom);
    let destination = bac.chemin().join("dest");
    let sortie = copier(bac, "copie", &destination, "intelligent", &source);
    assert!(
        sortie.status.success(),
        "la copie de préparation doit réussir : {}",
        journal(&sortie)
    );
    destination.join(nom)
}

#[test]
fn copie_intacte_reverifiee_sans_erreur() {
    let bac = BacASable::nouveau("copie-intacte");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let copie = copie(&bac, "fichier.txt", b"contenu\n");

    let sortie = verifier(&bac, "copie-intacte", &[&copie]);

    assert_eq!(
        sortie.status.code(),
        Some(0),
        "un fichier copié puis intact doit être vérifié sans erreur : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("ok"),
        "{}",
        journal(&sortie)
    );
}

#[test]
fn fichier_modifie_en_taille_provoque_un_code_d_erreur() {
    let bac = BacASable::nouveau("modifie-taille");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let copie = copie(&bac, "fichier.txt", b"contenu\n");
    // La taille change après la copie.
    ecrire(&copie, b"contenu allonge\n");

    let sortie = verifier(&bac, "modifie-taille", &[&copie]);

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un fichier modifié après la copie doit faire échouer la vérification : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    // L'état « modifie » reste distingué dans les événements JSON.
    let texte = String::from_utf8_lossy(&sortie.stdout);
    assert!(
        texte.contains("\"etat\":\"modifie\""),
        "l'état « modifie » doit apparaître dans les événements : {}",
        journal(&sortie)
    );
    assert!(
        texte.contains("\"modifies\":1"),
        "le compteur « modifies » de l'événement final doit valoir 1 : {}",
        journal(&sortie)
    );
}

#[test]
fn fichier_modifie_en_date_provoque_un_code_d_erreur() {
    let bac = BacASable::nouveau("modifie-date");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let copie = copie(&bac, "fichier.txt", b"contenu\n");
    // Seul le mtime change, la taille reste identique.
    let statut = Command::new("touch")
        .arg("-m")
        .arg("-d")
        .arg("2001-02-03 04:05:06")
        .arg(&copie)
        .status()
        .expect("lancement de touch");
    assert!(statut.success(), "touch a échoué");

    let sortie = verifier(&bac, "modifie-date", &[&copie]);

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un fichier dont la date a changé doit faire échouer la vérification : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    let texte = String::from_utf8_lossy(&sortie.stdout);
    assert!(
        texte.contains("\"etat\":\"modifie\""),
        "l'état « modifie » doit apparaître dans les événements : {}",
        journal(&sortie)
    );
}

#[test]
fn fichier_sans_empreinte_provoque_un_code_d_erreur() {
    let bac = BacASable::nouveau("sans-empreinte");
    // Fichier présent sur disque, jamais copié par le moteur : ni attribut,
    // ni entrée --attendu.
    let orphelin = bac.chemin().join("orphelin.txt");
    ecrire(&orphelin, b"jamais copie\n");

    let sortie = verifier(&bac, "sans-empreinte", &[&orphelin]);

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un fichier sans empreinte ne doit pas retourner « ok » : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    // L'état « sans_empreinte » reste distingué dans les événements JSON.
    let texte = String::from_utf8_lossy(&sortie.stdout);
    assert!(
        texte.contains("\"etat\":\"sans_empreinte\""),
        "l'état « sans_empreinte » doit apparaître dans les événements : {}",
        journal(&sortie)
    );
    assert!(
        texte.contains("\"sans_empreinte\":1"),
        "le compteur « sans_empreinte » de l'événement final doit valoir 1 : {}",
        journal(&sortie)
    );
}

#[test]
fn attribut_supprime_provoque_un_code_d_erreur() {
    let bac = BacASable::nouveau("attribut-supprime");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let copie = copie(&bac, "fichier.txt", b"contenu\n");
    // L'attribut portant l'empreinte est supprimé : le fichier n'a plus
    // d'empreinte nulle part.
    retirer_attribut(&copie);

    let sortie = verifier(&bac, "attribut-supprime", &[&copie]);

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un fichier dont l'attribut d'empreinte a été supprimé doit faire échouer la vérification : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    let texte = String::from_utf8_lossy(&sortie.stdout);
    assert!(
        texte.contains("\"etat\":\"sans_empreinte\""),
        "l'état « sans_empreinte » doit apparaître dans les événements : {}",
        journal(&sortie)
    );
}

#[test]
fn chemin_attendu_absent_provoque_un_code_d_erreur() {
    let bac = BacASable::nouveau("attendu-absent");
    let absent = bac.chemin().join("inexistante.txt");
    // Format --attendu : algo<TAB>empreinte<TAB>chemin.
    let attendu = bac.chemin().join("attendu.tsv");
    ecrire(
        &attendu,
        format!("b2\t{}\t{}\n", "0".repeat(128), absent.display()).as_bytes(),
    );

    let mut cmd = commande(&bac);
    cmd.arg("verifier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("attendu-absent")
        .arg("--attendu")
        .arg(&attendu);
    let sortie = cmd.output().expect("exécution du moteur");

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un chemin listé dans --attendu mais absent du disque doit faire échouer la vérification : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("Introuvable"),
        "la remarque « Introuvable » doit être journalisée : {}",
        journal(&sortie)
    );
}

#[test]
fn dossier_illisible_provoque_un_code_d_erreur() {
    if uid_effectif() == Some(0) {
        eprintln!("test ignoré : uid effectif 0, chmod 000 ne bloque pas la lecture");
        return;
    }
    let bac = BacASable::nouveau("dossier-illisible");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let source = bac.chemin().join("src");
    ecrire(&source.join("lisible.txt"), b"lisible\n");
    ecrire(&source.join("locked/secret.txt"), b"secret\n");
    let arborescence = copie_dossier(&bac, "src");
    // Le sous-dossier devient illisible après la copie.
    let verrouille = arborescence.join("locked");
    fs::set_permissions(&verrouille, fs::Permissions::from_mode(0o000)).unwrap();

    let sortie = verifier(&bac, "dossier-illisible", &[&arborescence]);

    // Rétablir les permissions avant toute assertion (nettoyage du bac à sable).
    fs::set_permissions(&verrouille, fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un dossier illisible dans l'arborescence vérifiée doit faire échouer la vérification : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("Dossier illisible"),
        "la remarque « Dossier illisible » doit être journalisée : {}",
        journal(&sortie)
    );
    // Le reste de l'arborescence est bien vérifié.
    let texte = String::from_utf8_lossy(&sortie.stdout);
    assert!(
        texte.contains("\"verifies\":1"),
        "le fichier lisible doit être vérifié : {}",
        journal(&sortie)
    );
}

#[test]
fn exclusion_par_motif_dans_verifier() {
    let bac = BacASable::nouveau("exclusion-motif");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let source = bac.chemin().join("src");
    ecrire(&source.join("document.txt"), b"contenu\n");
    let arborescence = copie_dossier(&bac, "src");
    // Un .log sans empreinte apparaît dans l'arborescence vérifiée.
    ecrire(&arborescence.join("journal.log"), b"log\n");

    // Sans exclusion, le .log sans empreinte fait échouer la vérification.
    let sans = verifier(&bac, "sans-exclusion", &[&arborescence]);
    assert_eq!(
        sans.status.code(),
        Some(1),
        "sans exclusion, le fichier sans empreinte doit faire échouer la vérification : {}",
        journal(&sans)
    );

    // Avec --exclure, le .log est ignoré et compté comme exclu.
    let avec = verifier_args(
        &bac,
        "avec-exclusion",
        &["--exclure", "*.log"],
        &[&arborescence],
    );
    assert_eq!(
        avec.status.code(),
        Some(0),
        "un fichier exclu par --exclure ne doit pas faire échouer la vérification : {}",
        journal(&avec)
    );
    assert_eq!(
        resultat_final(&avec).as_deref(),
        Some("ok"),
        "{}",
        journal(&avec)
    );
    let texte = String::from_utf8_lossy(&avec.stdout);
    assert!(
        !texte.contains("\"etat\":\"sans_empreinte\""),
        "le fichier exclu ne doit pas apparaître en sans_empreinte : {}",
        journal(&avec)
    );
    assert!(
        texte.contains("\"exclus\":1"),
        "le compteur « exclus » de l'événement final doit valoir 1 : {}",
        journal(&avec)
    );
    assert!(
        texte.contains("\"verifies\":1"),
        "le fichier non exclu doit être vérifié : {}",
        journal(&avec)
    );
}

#[test]
fn reste_de_sauvegarde_ignore_dans_verifier() {
    let bac = BacASable::nouveau("reste-sauvegarde");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let source = bac.chemin().join("src");
    ecrire(&source.join("document.txt"), b"contenu\n");
    let arborescence = copie_dossier(&bac, "src");
    // Un reste de sauvegarde (nommage de chemin_sauvegarde) sans empreinte.
    ecrire(
        &arborescence.join(".document.txt.mimicopy-backup-1234-1700000000-0"),
        b"ancien\n",
    );

    let sortie = verifier(&bac, "reste-sauvegarde", &[&arborescence]);

    assert_eq!(
        sortie.status.code(),
        Some(0),
        "un reste de sauvegarde .mimicopy-backup-* doit être ignoré par la vérification : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("ok"),
        "{}",
        journal(&sortie)
    );
    let texte = String::from_utf8_lossy(&sortie.stdout);
    assert!(
        !texte.contains("\"etat\":\"sans_empreinte\"") && texte.contains("\"sans_empreinte\":0"),
        "aucun fichier ne doit être sans_empreinte : {}",
        journal(&sortie)
    );
    assert!(
        texte.contains("\"verifies\":1"),
        "le fichier copié doit être vérifié : {}",
        journal(&sortie)
    );
}

#[test]
fn exclusion_par_motif_dossier_dans_verifier() {
    let bac = BacASable::nouveau("exclusion-dossier");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let source = bac.chemin().join("src");
    ecrire(&source.join("document.txt"), b"contenu\n");
    let arborescence = copie_dossier(&bac, "src");
    // Un sous-dossier apparu après la copie, contenant un fichier sans empreinte.
    ecrire(&arborescence.join("journaux/releve.txt"), b"releve\n");

    // Sans exclusion, le fichier sans empreinte fait échouer la vérification.
    let sans = verifier(&bac, "sans-exclusion", &[&arborescence]);
    assert_eq!(
        sans.status.code(),
        Some(1),
        "sans exclusion, le fichier sans empreinte doit faire échouer la vérification : {}",
        journal(&sans)
    );

    // Avec --exclure, le dossier est ignoré : on ne descend pas dedans.
    let avec = verifier_args(
        &bac,
        "avec-exclusion",
        &["--exclure", "journaux"],
        &[&arborescence],
    );
    assert_eq!(
        avec.status.code(),
        Some(0),
        "un dossier exclu par --exclure ne doit pas être descendu : {}",
        journal(&avec)
    );
    assert_eq!(
        resultat_final(&avec).as_deref(),
        Some("ok"),
        "{}",
        journal(&avec)
    );
    let texte = String::from_utf8_lossy(&avec.stdout);
    assert!(
        !texte.contains("\"etat\":\"sans_empreinte\""),
        "le contenu du dossier exclu ne doit pas apparaître en sans_empreinte : {}",
        journal(&avec)
    );
    assert!(
        texte.contains("\"exclus\":1"),
        "le compteur « exclus » de l'événement final doit valoir 1 : {}",
        journal(&avec)
    );
    assert!(
        texte.contains("\"verifies\":1"),
        "le fichier hors du dossier exclu doit être vérifié : {}",
        journal(&avec)
    );
}

// ---------------------------------------------------------------------------
// Lot 7 — Aligner les compteurs sur le code de retour : « modifie » et
// « sans_empreinte » sont comptés comme des erreurs (champ « erreurs » des
// événements progres, affiché sur la ligne « Erreurs » de l'interface ;
// champ « echecs » de l'événement fin et compteurs de l'historique), aux
// côtés des compteurs distincts conservés. « corrompu » garde son compteur
// séparé, hors de « echecs » (périmètre inchangé).
// ---------------------------------------------------------------------------

/// Scénario lot 7 : une destination avec un fichier intact (attribut valide,
/// revérifié), un fichier « modifie » (taille changée après la copie) et un
/// fichier « sans_empreinte » (jamais copié). Renvoie le dossier destination.
fn scenario_compteurs(bac: &BacASable) -> PathBuf {
    let intact = copie(bac, "intact.txt", b"contenu intact\n");
    let modifie = copie(bac, "modifie.txt", b"contenu\n");
    // Taille différente de l'attribut enregistré : classé « modifie ».
    ecrire(&modifie, b"contenu allonge\n");
    let destination = intact.parent().expect("dossier destination").to_path_buf();
    // Jamais copié par le moteur : ni attribut, ni entrée --attendu.
    ecrire(&destination.join("orphelin.txt"), b"jamais copie\n");
    destination
}

/// Ligne de l'événement final « fin », si présent.
fn ligne_fin(sortie: &Output) -> String {
    String::from_utf8_lossy(&sortie.stdout)
        .lines()
        .find(|l| l.contains("\"t\":\"fin\""))
        .expect("événement fin présent")
        .to_string()
}

#[test]
fn compteurs_fin_et_historique_comptent_modifie_et_sans_empreinte_comme_echecs() {
    let bac = BacASable::nouveau("lot7-compteurs");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let destination = scenario_compteurs(&bac);

    let sortie = verifier(&bac, "lot7-compteurs", &[&destination]);

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un fichier modifie ou sans empreinte doit faire échouer la vérification : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    let fin = ligne_fin(&sortie);
    // « echecs » inclut modifie et sans_empreinte (lot 7) ; les compteurs
    // distincts sont conservés et « corrompus » reste hors de « echecs ».
    for (champ, attente) in [
        (
            "\"echecs\":2",
            "modifie + sans_empreinte comptés comme échecs",
        ),
        ("\"modifies\":1", "compteur distinct modifies conservé"),
        (
            "\"sans_empreinte\":1",
            "compteur distinct sans_empreinte conservé",
        ),
        ("\"verifies\":1", "fichier intact vérifié"),
        ("\"corrompus\":0", "périmètre corrompu inchangé"),
    ] {
        assert!(
            fin.contains(champ),
            "événement fin : {} absent ({}) : {}",
            champ,
            attente,
            fin
        );
    }
    // « liste_echecs » détaille les fichiers fautifs, modifie et
    // sans_empreinte inclus (cohérence avec le compteur « echecs »).
    for etat in ["\"etat\":\"modifie\"", "\"etat\":\"sans_empreinte\""] {
        assert!(
            fin.contains(etat),
            "liste_echecs de l'événement fin : {} absent : {}",
            etat,
            fin
        );
    }

    // L'historique porte les mêmes compteurs que l'événement fin.
    let hist = fs::read_to_string(bac.chemin().join("historique").join("lot7-compteurs.json"))
        .expect("historique de la vérification écrit");
    let compteurs = hist
        .split("\"compteurs\":{")
        .nth(1)
        .and_then(|reste| reste.split('}').next())
        .expect("section « compteurs » de l'historique");
    for champ in [
        "\"echecs\":2",
        "\"modifies\":1",
        "\"sans_empreinte\":1",
        "\"corrompus\":0",
    ] {
        assert!(
            compteurs.contains(champ),
            "compteurs de l'historique : {} absent : {}",
            champ,
            compteurs
        );
    }
}

/// Verrou exclusif tenu par le test sur `chemin` (mécanisme du lot 4 : flock
/// sur `$XDG_RUNTIME_DIR/mimicopy/verrous/<hash du chemin canonique>.verrou`,
/// hash calculé comme dans verrou.rs). Tant que le fichier renvoyé vit, un
/// `verifier` sur ce chemin attend (événement « attente_verrou ») avant tout
/// parcours ; le laisser tomber (drop) ferme le descripteur et libère le
/// verrou.
fn tenir_verrou(bac: &BacASable, chemin: &Path) -> fs::File {
    let canon = fs::canonicalize(chemin).expect("canonicalisation du chemin verrouillé");
    let mut h = DefaultHasher::new();
    h.write(canon.as_os_str().as_bytes());
    let dossier = bac
        .chemin()
        .join("runtime")
        .join("mimicopy")
        .join("verrous");
    fs::create_dir_all(&dossier).expect("création du dossier de verrous");
    let fichier = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dossier.join(format!("{:016x}.verrou", h.finish())))
        .expect("ouverture du fichier de verrou");
    // Verrou exclusif bloquant : seul le test utilise ce chemin.
    let r = unsafe { flock(fichier.as_raw_fd(), LOCK_EX) };
    assert_eq!(r, 0, "flock exclusif impossible sur {}", chemin.display());
    fichier
}

/// Tue le moteur si le test panique en cours de route : un moteur laissé en
/// pause ne se terminerait jamais seul.
struct GardeMoteur {
    enfant: Child,
    arme: bool,
}

impl Drop for GardeMoteur {
    fn drop(&mut self) {
        if self.arme {
            let _ = self.enfant.kill();
            let _ = self.enfant.wait();
        }
    }
}

fn envoyer(garde: &mut GardeMoteur, commande: &str) {
    let stdin = garde.enfant.stdin.as_mut().expect("stdin du moteur");
    stdin
        .write_all(commande.as_bytes())
        .expect("écriture sur le stdin du moteur");
    stdin.flush().expect("flush du stdin du moteur");
}

/// Reçoit les lignes du moteur jusqu'à en voir une qui satisfait `motif` ;
/// renvoie cette ligne. Panique avec le journal si le délai est dépassé ou
/// si le moteur termine (canal fermé) avant : attente bornée, pas de lecture
/// bloquante sans limite.
fn attendre_evenement(
    rx: &Receiver<String>,
    journal_lignes: &mut Vec<String>,
    quoi: &str,
    motif: &mut dyn FnMut(&str) -> bool,
) -> String {
    loop {
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(ligne) => {
                let trouve = motif(&ligne);
                journal_lignes.push(ligne);
                if trouve {
                    return journal_lignes
                        .last()
                        .expect("ligne vient d'être poussée")
                        .clone();
                }
            }
            Err(_) => panic!(
                "« {} » non reçu (délai écoulé ou moteur terminé) ; journal :\n{}",
                quoi,
                journal_lignes.join("\n")
            ),
        }
    }
}

#[test]
fn progression_compte_les_fichiers_modifies_et_sans_empreinte_dans_les_erreurs() {
    let bac = BacASable::nouveau("lot7-progres");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let destination = scenario_compteurs(&bac);

    // Déterminisme sans sleep aveugle (même approche que tests/integration.sh) :
    // le verrou exclusif tenu par le test bloque le « verifier » AVANT son
    // parcours ; la commande « pause » est confirmée prise en compte (progression
    // « "pause":true ») AVANT de libérer le verrou. Le parcours, qui ignore la
    // pause, classe alors « modifie » et « sans_empreinte », et la vérification
    // du fichier intact se gèle dans lire_dans (attendre_si_pause) : l'opération
    // ne peut pas se terminer pendant que le test observe les progressions.
    let verrou = tenir_verrou(&bac, &destination);
    let mut garde = GardeMoteur {
        enfant: commande(&bac)
            .arg("verifier")
            .arg("--historique")
            .arg(bac.chemin().join("historique"))
            .arg("--id")
            .arg("lot7-progres")
            .arg(&destination)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("lancement du moteur"),
        arme: true,
    };
    // Fil de lecture : chaque ligne d'événement est envoyée au test.
    let stdout = garde.enfant.stdout.take().expect("stdout du moteur");
    let (tx, rx) = channel::<String>();
    let fil = thread::spawn(move || {
        for ligne in BufReader::new(stdout).lines() {
            let Ok(ligne) = ligne else { break };
            if tx.send(ligne).is_err() {
                break;
            }
        }
    });
    let mut journal_lignes: Vec<String> = Vec::new();

    // 1. Le moteur annonce attendre le verrou tenu par le test.
    attendre_evenement(&rx, &mut journal_lignes, "attente_verrou", &mut |l| {
        l.contains("\"t\":\"attente_verrou\"")
    });
    // 2. « pause », confirmée par une progression « "pause":true » AVANT de
    //    libérer le verrou : la pause est active avant le parcours.
    envoyer(&mut garde, "pause\n");
    attendre_evenement(&rx, &mut journal_lignes, "progression en pause", &mut |l| {
        l.contains("\"t\":\"progres\"") && l.contains("\"pause\":true")
    });
    // 3. Libération du verrou : le parcours classe les fichiers, la
    //    vérification du fichier intact se gèle en pause.
    drop(verrou);
    // 4. Les deux classement sont émis (dans un ordre quelconque), puis une
    //    progression ultérieure : son compteur « erreurs » doit les compter.
    let mut vus = (false, false);
    let progression = attendre_evenement(
        &rx,
        &mut journal_lignes,
        "classements puis progression en pause",
        &mut |l| {
            if l.contains("\"etat\":\"modifie\"") {
                vus.0 = true;
            }
            if l.contains("\"etat\":\"sans_empreinte\"") {
                vus.1 = true;
            }
            vus.0 && vus.1 && l.contains("\"t\":\"progres\"") && l.contains("\"pause\":true")
        },
    );
    assert!(
        progression.contains("\"erreurs\":2"),
        "la progression doit compter « modifie » + « sans_empreinte » dans « erreurs » (lot 7) : {}",
        progression
    );

    // 5. Reprise : la vérification du fichier intact se termine et
    //    l'opération échoue (code 1) à cause des deux fichiers classés.
    envoyer(&mut garde, "reprendre\n");
    loop {
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(ligne) => journal_lignes.push(ligne),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => panic!(
                "le moteur est muet pendant 30 s après « reprendre » ; journal :\n{}",
                journal_lignes.join("\n")
            ),
        }
    }
    let _ = fil.join();
    let statut = garde.enfant.wait().expect("attente du moteur");
    garde.arme = false;
    assert_eq!(
        statut.code(),
        Some(1),
        "journal :\n{}",
        journal_lignes.join("\n")
    );
    let fin = journal_lignes
        .iter()
        .find(|l| l.contains("\"t\":\"fin\""))
        .expect("événement fin présent");
    assert!(
        fin.contains("\"resultat\":\"erreurs\""),
        "résultat final inattendu : {}",
        fin
    );
}

#[test]
fn progression_compte_aussi_les_erreurs_de_planification_dans_les_erreurs() {
    // Lot 7 (extension arbitrée) : erreur_planification() fait échouer le code
    // de retour sans alimenter la ligne « Erreurs » de la progression ; elle
    // incrémente désormais aussi etat.erreurs. Aucun site d'appel ne correspond
    // à un fichier de e.fichiers (liens symboliques suivis dans plan.liens,
    // extras miroir hors des fichiers, échecs de planification avec return
    // anticipé avant ajouter_fichier) et aucun échec de fichier n'appelle
    // erreur_planification : pas de double comptage.
    let bac = BacASable::nouveau("lot7-planification");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let intact = copie(&bac, "intact.txt", b"contenu intact\n");
    let destination = intact.parent().expect("dossier destination").to_path_buf();
    // Source introuvable : erreur_planification « Introuvable » au parcours,
    // sans fichier correspondant dans l'état.
    let absent = bac.chemin().join("inexistant.txt");

    // Même mécanique déterministe que le test de progression lot 7 : verrou
    // tenu puis « pause » confirmée avant libération, pour observer les
    // progressions pendant que la vérification du fichier intact est gelée.
    let verrou = tenir_verrou(&bac, &destination);
    let mut garde = GardeMoteur {
        enfant: commande(&bac)
            .arg("verifier")
            .arg("--historique")
            .arg(bac.chemin().join("historique"))
            .arg("--id")
            .arg("lot7-planification")
            .arg(&destination)
            .arg(&absent)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("lancement du moteur"),
        arme: true,
    };
    let stdout = garde.enfant.stdout.take().expect("stdout du moteur");
    let (tx, rx) = channel::<String>();
    let fil = thread::spawn(move || {
        for ligne in BufReader::new(stdout).lines() {
            let Ok(ligne) = ligne else { break };
            if tx.send(ligne).is_err() {
                break;
            }
        }
    });
    let mut journal_lignes: Vec<String> = Vec::new();

    attendre_evenement(&rx, &mut journal_lignes, "attente_verrou", &mut |l| {
        l.contains("\"t\":\"attente_verrou\"")
    });
    envoyer(&mut garde, "pause\n");
    attendre_evenement(&rx, &mut journal_lignes, "progression en pause", &mut |l| {
        l.contains("\"t\":\"progres\"") && l.contains("\"pause\":true")
    });
    drop(verrou);
    // La phase « verification » n'est annoncée qu'APRÈS le parcours : la
    // progression qui l'affiche a donc déjà compté l'erreur de planification.
    let progression = attendre_evenement(
        &rx,
        &mut journal_lignes,
        "progression en phase verification",
        &mut |l| {
            l.contains("\"t\":\"progres\"")
                && l.contains("\"phase\":\"verification\"")
                && l.contains("\"pause\":true")
        },
    );
    assert!(
        progression.contains("\"erreurs\":1"),
        "la progression doit compter l'erreur de planification « Introuvable » dans « erreurs » (lot 7) : {}",
        progression
    );

    envoyer(&mut garde, "reprendre\n");
    loop {
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(ligne) => journal_lignes.push(ligne),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => panic!(
                "le moteur est muet pendant 30 s après « reprendre » ; journal :\n{}",
                journal_lignes.join("\n")
            ),
        }
    }
    let _ = fil.join();
    let statut = garde.enfant.wait().expect("attente du moteur");
    garde.arme = false;
    assert_eq!(
        statut.code(),
        Some(1),
        "journal :\n{}",
        journal_lignes.join("\n")
    );
}

// ---------------------------------------------------------------------------
// FIX SÉPARÉ (commit distinct du lot 7) — --limite appliqué en mode verifier.
// --limite était accepté en mode verifier (aide de main.rs sans restriction
// de mode, cs_noyau la passe pour tous les modes) mais sans effet :
// etat.changer_limite(cfg.limite) n'était appelé que dans executer().
// ---------------------------------------------------------------------------

#[test]
fn limite_de_debit_appliquee_en_mode_verifier() {
    // Plancher temporel non flaky : 4 Mio relus à 2 Mio/s prennent ~2 s ;
    // on exige AU MOINS 1,6 s (marge 80 %) — sous charge ça prend plus
    // long, jamais moins. À comparer avec le quasi-instantané sans limite.
    let bac = BacASable::nouveau("limite-verifier");
    if !attributs_supportes(&bac) {
        eprintln!("test ignoré : le système de fichiers ne garde pas les attributs étendus");
        return;
    }
    let gros = copie(&bac, "gros.bin", &vec![b'g'; 4 * 1024 * 1024]);

    // Non-régression : sans --limite, la vérification reste rapide et ok.
    let debut = Instant::now();
    let libre = verifier(&bac, "limite-libre", &[&gros]);
    let sans_limite = debut.elapsed();
    assert_eq!(
        libre.status.code(),
        Some(0),
        "la vérification sans limite doit réussir : {}",
        journal(&libre)
    );

    let debut = Instant::now();
    let limite = verifier_args(&bac, "limite-2mio", &["--limite", "2097152"], &[&gros]);
    let avec_limite = debut.elapsed();
    assert_eq!(
        limite.status.code(),
        Some(0),
        "la vérification limitée doit réussir : {}",
        journal(&limite)
    );
    assert_eq!(
        resultat_final(&limite).as_deref(),
        Some("ok"),
        "{}",
        journal(&limite)
    );
    assert!(
        avec_limite.as_secs_f64() >= 1.6,
        "4 Mio à 2 Mio/s doivent prendre au moins ~1,6 s (marge 80 %) : {:.2} s",
        avec_limite.as_secs_f64()
    );
    assert!(
        avec_limite > sans_limite,
        "la vérification limitée ({:.2} s) doit être plus lente que la libre ({:.2} s)",
        avec_limite.as_secs_f64(),
        sans_limite.as_secs_f64()
    );
}
