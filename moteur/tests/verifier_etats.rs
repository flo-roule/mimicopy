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

use std::ffi::CString;
use std::fs;
use std::os::raw::c_char;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

extern "C" {
    fn setxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_char,
        size: usize,
        flags: i32,
    ) -> i32;
    fn removexattr(path: *const c_char, name: *const c_char) -> i32;
}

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
