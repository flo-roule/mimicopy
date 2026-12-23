use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

struct BacASable(PathBuf);

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let numero = COMPTEUR.fetch_add(1, Ordering::Relaxed);
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-reprise-{}-{}-{}",
            std::process::id(),
            numero,
            nom
        ));
        fs::create_dir_all(&racine).unwrap();
        Self(racine)
    }
}

impl Drop for BacASable {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ecrire(chemin: &Path, contenu: &[u8]) {
    fs::create_dir_all(chemin.parent().unwrap()).unwrap();
    fs::write(chemin, contenu).unwrap();
}

fn moteur() -> String {
    std::env::var("MIMICOPY_MOTEUR_TEST")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_mimicopy-moteur").to_string())
}

fn executer(bac: &BacASable, conflit_different: &str, corrompre: bool) -> Output {
    let source = bac.0.join("file.txt");
    let destination = bac.0.join("dest");
    let mut cmd = Command::new(moteur());
    cmd.arg("copier")
        .arg("--historique")
        .arg(bac.0.join("historique"))
        .arg("--id")
        .arg("reprise")
        .env("HOME", bac.0.join("home"))
        .env("XDG_DATA_HOME", bac.0.join("data"))
        .env("XDG_CONFIG_HOME", bac.0.join("config"))
        .env("XDG_RUNTIME_DIR", bac.0.join("runtime"))
        .env_remove("CS_TEST_CORROMPRE")
        .env_remove("CS_TEST_TOUJOURS")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("intelligent")
        .arg("--conflit-different")
        .arg(conflit_different)
        .arg("--essais")
        .arg("1")
        .arg(&source);
    if corrompre {
        cmd.env("CS_TEST_CORROMPRE", "file.txt")
            .env("CS_TEST_TOUJOURS", "1");
    }
    cmd.output().unwrap()
}

#[test]
fn prefixe_final_ignore_n_est_pas_complete() {
    let bac = BacASable::nouveau("prefixe-ignore");
    ecrire(&bac.0.join("source.txt"), b"abcdef");
    let cible = bac.0.join("dest/file.txt");
    ecrire(&cible, b"abc");
    // Le nom du fichier source doit être file.txt pour viser la même destination.
    fs::rename(bac.0.join("source.txt"), bac.0.join("file.txt")).unwrap();

    let sortie = executer(&bac, "ignorer", false);

    assert!(sortie.status.success());
    assert_eq!(fs::read(&cible).unwrap(), b"abc");
}

#[test]
fn prefixe_final_est_restaure_si_la_recopie_echoue() {
    let bac = BacASable::nouveau("prefixe-restaure");
    ecrire(&bac.0.join("file.txt"), b"abcdef");
    let cible = bac.0.join("dest/file.txt");
    ecrire(&cible, b"abc");

    let sortie = executer(&bac, "ecraser", true);

    assert!(!sortie.status.success());
    assert_eq!(fs::read(&cible).unwrap(), b"abc");
}

#[test]
fn temporaire_interrompu_est_repris() {
    let bac = BacASable::nouveau("temporaire-repris");
    ecrire(&bac.0.join("file.txt"), b"abcdef");
    let destination = bac.0.join("dest");
    let temporaire = destination.join(".file.txt.mimicopy-tmp");
    ecrire(&temporaire, b"abc");

    let sortie = executer(&bac, "ignorer", false);

    assert!(sortie.status.success());
    assert_eq!(fs::read(destination.join("file.txt")).unwrap(), b"abcdef");
    assert!(!temporaire.exists());
}

/// Une erreur de lecture pendant l'analyse n'est pas « rien à copier » : le
/// fichier doit finir en échec, avec un message et le code 1.
#[test]
fn fichier_disparu_pendant_l_analyse_est_un_echec() {
    disparition("copier", "0");
}

/// En déplacement, la source reste en place : c'est le seul exemplaire.
#[test]
fn fichier_disparu_pendant_l_analyse_garde_la_source() {
    disparition("deplacer", "0");
}

/// Avec un nouvel essai permis, le fichier est recopié et vérifié.
#[test]
fn fichier_disparu_pendant_l_analyse_est_recopie() {
    let (bac, code, texte) = lancer_disparition("copier", "1");
    assert_eq!(code, Some(0), "{texte}");
    assert_eq!(fs::read(bac.0.join("dest/file.txt")).unwrap(), b"contenu");
}

fn disparition(mode: &str, essais: &str) {
    let (bac, code, texte) = lancer_disparition(mode, essais);
    assert_eq!(
        fs::read(bac.0.join("file.txt")).unwrap(),
        b"contenu",
        "{texte}"
    );
    assert_eq!(code, Some(1), "{texte}");
    let journaux: String = fs::read_dir(bac.0.join("historique"))
        .unwrap()
        .map(|f| fs::read_to_string(f.unwrap().path()).unwrap_or_default())
        .collect();
    assert!(journaux.contains("echec_copie"), "{journaux}\n{texte}");
}

fn lancer_disparition(mode: &str, essais: &str) -> (BacASable, Option<i32>, String) {
    let bac = BacASable::nouveau(mode);
    ecrire(&bac.0.join("file.txt"), b"contenu");
    ecrire(&bac.0.join("dest/file.txt"), b"contenu");
    let sortie = Command::new(moteur())
        .args([
            mode,
            "--conflit",
            "intelligent",
            "--essais",
            essais,
            "--id",
            "disparition",
        ])
        .arg("--historique")
        .arg(bac.0.join("historique"))
        .arg("--vers")
        .arg(bac.0.join("dest"))
        .arg(bac.0.join("file.txt"))
        .env("HOME", bac.0.join("home"))
        .env("XDG_DATA_HOME", bac.0.join("data"))
        .env("XDG_CONFIG_HOME", bac.0.join("config"))
        .env("XDG_RUNTIME_DIR", bac.0.join("runtime"))
        .env("CS_TEST_DISPARITION", "file.txt")
        .output()
        .unwrap();
    let texte = format!(
        "{}{}",
        String::from_utf8_lossy(&sortie.stdout),
        String::from_utf8_lossy(&sortie.stderr)
    );
    (bac, sortie.status.code(), texte)
}
