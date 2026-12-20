#![cfg(unix)]

//! Lot 2.6 — Refus explicite de `--liste --conflit demander`.
//!
//! Avec `--liste`, la question de conflit ne porte que sur les éléments
//! top-level, absents des listes : la combinaison est refusée (code 64)
//! avant toute écriture, que « demander » soit passé explicitement ou
//! vienne de la valeur par défaut (`--liste` sans `--conflit`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct BacASable {
    racine: PathBuf,
}

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-liste-conflit-{}-{}",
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

/// Lance `copier --vers DEST [--conflit C] --liste FICHIER` dans le bac à sable.
fn copier_liste(
    bac: &BacASable,
    id: &str,
    destination: &Path,
    conflit: Option<&str>,
    liste: &Path,
) -> Output {
    fs::create_dir_all(destination).expect("création de la destination");
    let mut cmd = commande(bac);
    cmd.arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg(id)
        .arg("--vers")
        .arg(destination);
    if let Some(c) = conflit {
        cmd.arg("--conflit").arg(c);
    }
    cmd.arg("--liste").arg(liste);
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

/// Prépare un bac à sable avec une source et une liste « source<TAB>destination ».
/// Renvoie (bac, chemin de la copie attendue, chemin de la liste).
fn scenario(nom: &str) -> (BacASable, PathBuf, PathBuf) {
    let bac = BacASable::nouveau(nom);
    let source = bac.chemin().join("src/fichier.txt");
    let destination = bac.chemin().join("dest");
    let copie = destination.join("copie.txt");
    ecrire(&source, b"contenu\n");
    let liste = bac.chemin().join("liste.txt");
    ecrire(
        &liste,
        format!("{}\t{}\n", source.display(), copie.display()).as_bytes(),
    );
    (bac, copie, liste)
}

#[test]
fn liste_conflit_demander_est_refuse() {
    let (bac, copie, liste) = scenario("demander-explicite");
    let destination = bac.chemin().join("dest");

    let sortie = copier_liste(
        &bac,
        "liste-demander",
        &destination,
        Some("demander"),
        &liste,
    );

    assert_eq!(
        sortie.status.code(),
        Some(64),
        "--liste --conflit demander doit être refusé (code 64) : {}",
        journal(&sortie)
    );
    let stderr = String::from_utf8_lossy(&sortie.stderr);
    assert!(
        stderr.contains("demander") && stderr.contains("--liste"),
        "le message d'erreur doit mentionner le refus de « demander » avec --liste : {}",
        journal(&sortie)
    );
    assert!(
        !copie.exists(),
        "aucune copie ne doit être effectuée : {}",
        journal(&sortie)
    );
}

#[test]
fn liste_sans_conflit_est_refusee() {
    let (bac, copie, liste) = scenario("demander-defaut");
    let destination = bac.chemin().join("dest");

    // Sans --conflit, la valeur par défaut est « demander » : même refus.
    let sortie = copier_liste(&bac, "liste-defaut", &destination, None, &liste);

    assert_eq!(
        sortie.status.code(),
        Some(64),
        "--liste sans --conflit (défaut « demander ») doit être refusé (code 64) : {}",
        journal(&sortie)
    );
    assert!(
        !copie.exists(),
        "aucune copie ne doit être effectuée : {}",
        journal(&sortie)
    );
}

#[test]
fn liste_conflit_ignorer_fonctionne() {
    let (bac, copie, liste) = scenario("ignorer");
    let destination = bac.chemin().join("dest");

    let sortie = copier_liste(&bac, "liste-ignorer", &destination, Some("ignorer"), &liste);

    assert!(
        sortie.status.success(),
        "--liste --conflit ignorer doit fonctionner : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&copie).expect("la copie doit exister"),
        b"contenu\n",
        "{}",
        journal(&sortie)
    );
}

#[test]
fn liste_conflit_demander_combine_est_refuse() {
    let (bac, copie, liste) = scenario("demander-combine");
    let destination = bac.chemin().join("dest");

    // Forme combinée « conflit:conflit_different », splittée sur ':' dans
    // operation::executer : le refus doit porter sur la partie avant ':'.
    let sortie = copier_liste(
        &bac,
        "liste-demander-combine",
        &destination,
        Some("demander:renommer"),
        &liste,
    );

    assert_eq!(
        sortie.status.code(),
        Some(64),
        "--liste --conflit demander:renommer doit être refusé (code 64) : {}",
        journal(&sortie)
    );
    assert!(
        !copie.exists(),
        "aucune copie ne doit être effectuée : {}",
        journal(&sortie)
    );
}

#[test]
fn liste_conflit_combine_valide_fonctionne() {
    let (bac, copie, liste) = scenario("combine-valide");
    let destination = bac.chemin().join("dest");

    let sortie = copier_liste(
        &bac,
        "liste-combine-valide",
        &destination,
        Some("intelligent:renommer"),
        &liste,
    );

    assert!(
        sortie.status.success(),
        "--liste --conflit intelligent:renommer doit fonctionner : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&copie).expect("la copie doit exister"),
        b"contenu\n",
        "{}",
        journal(&sortie)
    );
}
