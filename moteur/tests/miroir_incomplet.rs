#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct BacASable(PathBuf);

impl BacASable {
    fn nouveau() -> Self {
        let racine =
            std::env::temp_dir().join(format!("mimicopy-miroir-incomplet-{}", std::process::id()));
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

#[test]
fn miroir_source_illisible_ne_supprime_rien_et_signale_erreur() {
    let bac = BacASable::nouveau();
    let source = bac.0.join("srcdir");
    let destination = bac.0.join("dest");
    let source_verrouillee = source.join("locked");
    let destination_verrouillee = destination.join("srcdir/locked");
    let secret = source_verrouillee.join("secret.txt");
    let important = destination_verrouillee.join("important.txt");
    ecrire(&secret, b"source\n");
    ecrire(&important, b"destination\n");
    let mode_initial = fs::metadata(&destination_verrouillee)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    fs::set_permissions(&source_verrouillee, fs::Permissions::from_mode(0o000)).unwrap();

    let sortie = Command::new(env!("CARGO_BIN_EXE_mimicopy-moteur"))
        .arg("copier")
        .arg("--historique")
        .arg(bac.0.join("historique"))
        .arg("--id")
        .arg("miroir-incomplet")
        .env("HOME", bac.0.join("home"))
        .env("XDG_DATA_HOME", bac.0.join("data"))
        .env("XDG_CONFIG_HOME", bac.0.join("config"))
        .env("XDG_RUNTIME_DIR", bac.0.join("runtime"))
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("intelligent")
        .arg("--miroir")
        .arg("--miroir-confirme")
        .arg(&source)
        .output()
        .unwrap();

    let mode_destination = fs::metadata(&destination_verrouillee)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    fs::set_permissions(&source_verrouillee, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(
        &destination_verrouillee,
        fs::Permissions::from_mode(mode_initial),
    )
    .unwrap();

    assert!(
        !sortie.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&sortie.stdout),
        String::from_utf8_lossy(&sortie.stderr)
    );
    assert_eq!(fs::read(&secret).unwrap(), b"source\n");
    assert_eq!(fs::read(&important).unwrap(), b"destination\n");
    assert_eq!(
        mode_destination, mode_initial,
        "les permissions de la destination ne doivent pas être dégradées"
    );
}
