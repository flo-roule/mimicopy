use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

struct BacASable(PathBuf);

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let numero = COMPTEUR.fetch_add(1, Ordering::Relaxed);
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-sauvegarde-{}-{}-{}",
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

fn commande(bac: &BacASable) -> Command {
    let mut cmd = Command::new(moteur());
    cmd.arg("copier")
        .arg("--historique")
        .arg(bac.0.join("historique"))
        .arg("--id")
        .arg("sauvegarde")
        .env("HOME", bac.0.join("home"))
        .env("XDG_DATA_HOME", bac.0.join("data"))
        .env("XDG_CONFIG_HOME", bac.0.join("config"))
        .env("XDG_RUNTIME_DIR", bac.0.join("runtime"))
        .env_remove("CS_TEST_CORROMPRE")
        .env_remove("CS_TEST_TOUJOURS")
        .arg("--vers")
        .arg(bac.0.join("dest"))
        .arg("--conflit")
        .arg("ecraser");
    cmd
}

fn sans_sauvegarde(bac: &BacASable) -> bool {
    fs::read_dir(bac.0.join("dest"))
        .unwrap()
        .filter_map(Result::ok)
        .all(|entree| {
            !entree
                .file_name()
                .to_string_lossy()
                .contains(".mimicopy-backup-")
        })
}

#[test]
fn remplacement_reussi_ne_laisse_pas_de_sauvegarde() {
    let bac = BacASable::nouveau("succes");
    ecrire(&bac.0.join("file.txt"), b"NOUVEAU\n");
    ecrire(&bac.0.join("dest/file.txt"), b"ANCIEN\n");

    let sortie = commande(&bac).arg(bac.0.join("file.txt")).output().unwrap();

    assert!(sortie.status.success());
    assert_eq!(fs::read(bac.0.join("dest/file.txt")).unwrap(), b"NOUVEAU\n");
    assert!(sans_sauvegarde(&bac));
}

#[test]
fn annulation_pendant_verification_restaure_la_destination() {
    let bac = BacASable::nouveau("annulation");
    let source = bac.0.join("file.txt");
    let cible = bac.0.join("dest/file.txt");
    ecrire(&source, &vec![b'N'; 8 * 1024 * 1024]);
    ecrire(&cible, b"OLD\n");

    let mut enfant = commande(&bac)
        .arg("--limite")
        .arg("5000000")
        .arg(&source)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut remplacee = false;
    for _ in 0..200 {
        if fs::read(&cible)
            .map(|contenu| contenu.first() == Some(&b'N'))
            .unwrap_or(false)
        {
            remplacee = true;
            break;
        }
        if enfant.try_wait().unwrap().is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if remplacee {
        enfant
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"annuler\n")
            .unwrap();
        enfant.stdin.as_mut().unwrap().flush().unwrap();
    } else {
        let _ = enfant.kill();
    }
    let sortie = enfant.wait_with_output().unwrap();

    assert!(remplacee, "la destination n'a pas été remplacée à temps");
    assert!(!sortie.status.success());
    let contenu = fs::read(&cible).unwrap();
    assert!(
        contenu == b"OLD\n",
        "destination non restaurée ({} octets)\nstdout:\n{}\nstderr:\n{}",
        contenu.len(),
        String::from_utf8_lossy(&sortie.stdout),
        String::from_utf8_lossy(&sortie.stderr)
    );
    assert!(sans_sauvegarde(&bac));
}
