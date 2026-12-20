#![cfg(unix)]

//! Lot 2.1 — Propager les erreurs de planification aux codes de retour.
//!
//! Une copie partielle ne doit pas retourner « ok » : un dossier source
//! illisible ou un lien symbolique non copié doivent provoquer un code de
//! retour non nul et un événement final « resultat »: « erreurs ». En revanche
//! un fichier spécial ignoré (fifo, socket) est un comportement volontaire et
//! ne doit pas faire échouer l'opération.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct BacASable {
    racine: PathBuf,
}

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-planification-incomplete-{}-{}",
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

/// UID effectif du processus, lu dans /proc/self/status (sans dépendance libc).
/// Renvoie None si la lecture échoue (système sans /proc).
fn uid_effectif() -> Option<u32> {
    let texte = fs::read_to_string("/proc/self/status").ok()?;
    let ligne = texte.lines().find(|l| l.starts_with("Uid:"))?;
    // Champs : réel, effectif, sauvegardé, filesystem.
    ligne.split_whitespace().nth(2)?.parse().ok()
}

#[test]
fn dossier_source_illisible_provoque_un_code_d_erreur() {
    if uid_effectif() == Some(0) {
        eprintln!("test ignoré : uid effectif 0, chmod 000 ne bloque pas la lecture");
        return;
    }
    let bac = BacASable::nouveau("dossier-illisible");
    let source = bac.chemin().join("src");
    let destination = bac.chemin().join("dest");
    let verrouille = source.join("locked");
    ecrire(&source.join("lisible.txt"), b"lisible\n");
    ecrire(&verrouille.join("secret.txt"), b"secret\n");
    fs::set_permissions(&verrouille, fs::Permissions::from_mode(0o000)).unwrap();

    let sortie = copier(
        &bac,
        "dossier-illisible",
        &destination,
        "intelligent",
        &source,
    );

    // Rétablir les permissions avant toute assertion (nettoyage du bac à sable).
    fs::set_permissions(&verrouille, fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un dossier source illisible doit faire échouer la copie : {}",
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
    // La copie est partielle : le fichier lisible a bien été copié.
    assert_eq!(
        fs::read(destination.join("src/lisible.txt")).unwrap(),
        b"lisible\n",
        "{}",
        journal(&sortie)
    );
    assert!(!destination.join("src/locked/secret.txt").exists());
}

#[test]
fn lien_symbolique_non_copie_provoque_un_code_d_erreur() {
    let bac = BacASable::nouveau("lien-non-copie");
    let source = bac.chemin().join("src");
    let destination = bac.chemin().join("dest");
    ecrire(&source.join("fichier.txt"), b"contenu\n");
    ecrire(&bac.chemin().join("cible.txt"), b"cible\n");
    std::os::unix::fs::symlink("../cible.txt", source.join("lien")).unwrap();
    // Un dossier porte le nom du lien dans la destination : sa création échoue.
    fs::create_dir_all(destination.join("src/lien")).unwrap();

    let sortie = copier(&bac, "lien-non-copie", &destination, "ecraser", &source);

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un lien symbolique non copié doit faire échouer la copie : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("Lien non copié"),
        "la remarque « Lien non copié » doit être journalisée : {}",
        journal(&sortie)
    );
    // Le reste de la copie a abouti : seul le lien manque.
    assert_eq!(
        fs::read(destination.join("src/fichier.txt")).unwrap(),
        b"contenu\n",
        "{}",
        journal(&sortie)
    );
}

#[test]
fn fichier_special_ignore_ne_provoque_pas_d_erreur() {
    let bac = BacASable::nouveau("fichier-special");
    let source = bac.chemin().join("src");
    let destination = bac.chemin().join("dest");
    ecrire(&source.join("fichier.txt"), b"contenu\n");
    let statut = Command::new("mkfifo")
        .arg(source.join("tube"))
        .status()
        .expect("lancement de mkfifo");
    assert!(statut.success(), "mkfifo a échoué");

    let sortie = copier(
        &bac,
        "fichier-special",
        &destination,
        "intelligent",
        &source,
    );

    assert!(
        sortie.status.success(),
        "un fichier spécial ignoré est volontaire et ne doit pas faire échouer la copie : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("ok"),
        "{}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("Fichier spécial ignoré"),
        "la remarque « Fichier spécial ignoré » doit être journalisée : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(destination.join("src/fichier.txt")).unwrap(),
        b"contenu\n",
        "{}",
        journal(&sortie)
    );
    assert!(!destination.join("src/tube").exists());
}

#[test]
fn source_top_level_absente_provoque_un_code_d_erreur() {
    let bac = BacASable::nouveau("source-absente");
    let destination = bac.chemin().join("dest");
    let absente = bac.chemin().join("inexistante");

    let sortie = copier(
        &bac,
        "source-absente",
        &destination,
        "intelligent",
        &absente,
    );

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "une source top-level absente doit faire échouer la copie : {}",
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
fn dossier_bloquant_le_nom_d_un_fichier_provoque_un_code_d_erreur() {
    let bac = BacASable::nouveau("dossier-bloquant");
    let source = bac.chemin().join("doc.txt");
    let destination = bac.chemin().join("dest");
    ecrire(&source, b"contenu\n");
    // Un dossier porte le nom du fichier dans la destination : rien ne sera copié.
    fs::create_dir_all(destination.join("doc.txt")).unwrap();

    let sortie = copier(&bac, "dossier-bloquant", &destination, "ecraser", &source);

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un dossier bloquant le nom d'un fichier source doit faire échouer la copie : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("Un dossier porte déjà ce nom"),
        "la remarque « Un dossier porte déjà ce nom » doit être journalisée : {}",
        journal(&sortie)
    );
    // Rien n'a été copié : le dossier bloquant est intact.
    assert!(destination.join("doc.txt").is_dir());
    assert_eq!(
        fs::read_dir(destination.join("doc.txt")).unwrap().count(),
        0
    );
}

#[test]
fn dossier_copie_dans_lui_meme_provoque_un_code_d_erreur() {
    let bac = BacASable::nouveau("dossier-dans-lui-meme");
    let source = bac.chemin().join("src");
    // La destination est À L'INTÉRIEUR de la source.
    let destination = source.join("backup");
    ecrire(&source.join("fichier.txt"), b"contenu\n");

    let sortie = copier(
        &bac,
        "dossier-dans-lui-meme",
        &destination,
        "intelligent",
        &source,
    );

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "copier un dossier dans lui-même doit faire échouer la copie : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("erreurs"),
        "{}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("Impossible de copier un dossier dans lui-même"),
        "la remarque « Impossible de copier un dossier dans lui-même » doit être journalisée : {}",
        journal(&sortie)
    );
    // Rien n'a été copié dans la destination interne.
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
}
