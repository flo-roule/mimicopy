#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::thread::{self, JoinHandle};
use std::time::Duration;

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

struct BacASable(PathBuf);

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let numero = COMPTEUR.fetch_add(1, Ordering::Relaxed);
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-revue-froide-{}-{}-{}",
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

fn commande(bac: &BacASable, mode: &str, id: &str) -> Command {
    let mut cmd = Command::new(moteur());
    cmd.arg(mode)
        .arg("--historique")
        .arg(bac.0.join("historique"))
        .arg("--id")
        .arg(id)
        .env("HOME", bac.0.join("home"))
        .env("XDG_DATA_HOME", bac.0.join("data"))
        .env("XDG_CONFIG_HOME", bac.0.join("config"))
        .env("XDG_RUNTIME_DIR", bac.0.join("runtime"))
        .env_remove("CS_TEST_CORROMPRE")
        .env_remove("CS_TEST_TOUJOURS")
        .env_remove("CS_TEST_DIRECT")
        .env_remove("CS_TEST_ECHEC_REPRISE");
    cmd
}

fn journal(sortie: &Output) -> String {
    format!(
        "code={:?}\nstdout:\n{}\nstderr:\n{}",
        sortie.status.code(),
        String::from_utf8_lossy(&sortie.stdout),
        String::from_utf8_lossy(&sortie.stderr)
    )
}

fn ecouter(enfant: &mut Child, motif: &str) -> (Receiver<()>, JoinHandle<()>) {
    let stdout = enfant.stdout.take().unwrap();
    let (tx, rx) = channel();
    let motif = motif.to_string();
    let fil = thread::spawn(move || {
        let mut signale = false;
        for ligne in BufReader::new(stdout).lines() {
            let Ok(ligne) = ligne else { break };
            if !signale && ligne.contains(&motif) {
                let _ = tx.send(());
                signale = true;
            }
        }
    });
    (rx, fil)
}

#[test]
fn direct_source_illisible_preserve_la_destination() {
    let bac = BacASable::nouveau("direct-source-illisible");
    let source = bac.0.join("source.txt");
    let destination = bac.0.join("dest");
    let cible = destination.join("source.txt");
    ecrire(&source, b"NOUVEAU\n");
    ecrire(&cible, b"ANCIEN\n");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o000)).unwrap();

    let sortie = commande(&bac, "copier", "direct-source-illisible")
        .env("CS_TEST_DIRECT", "1")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg(&source)
        .output()
        .unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o600)).unwrap();

    assert!(!sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&cible).unwrap(), b"ANCIEN\n");
}

#[test]
fn echec_nettoyage_conserve_la_copie_verifiee() {
    let bac = BacASable::nouveau("nettoyage-copie");
    let source = bac.0.join("source.bin");
    let destination = bac.0.join("dest");
    let cible = destination.join("source.bin");
    ecrire(&source, &vec![b'A'; 8 * 1024 * 1024]);
    ecrire(&cible, b"OLD\n");

    let mut enfant = commande(&bac, "deplacer", "nettoyage-copie")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--limite")
        .arg("5000000")
        .arg(&source)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut modifiee = false;
    for _ in 0..200 {
        let temporaire_assez_gros = fs::read_dir(&destination)
            .map(|entrees| {
                entrees.filter_map(Result::ok).any(|entree| {
                    entree.path().file_name().unwrap() != "source.bin"
                        && entree
                            .metadata()
                            .map(|m| m.len() >= 3 * 1024 * 1024)
                            .unwrap_or(false)
                })
            })
            .unwrap_or(false);
        if temporaire_assez_gros {
            let mut fichier = fs::OpenOptions::new().write(true).open(&source).unwrap();
            fichier.seek(SeekFrom::Start(0)).unwrap();
            fichier.write_all(b"Z").unwrap();
            fichier.sync_all().unwrap();
            modifiee = true;
            break;
        }
        if enfant.try_wait().unwrap().is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if !modifiee {
        let _ = enfant.kill();
    }
    let sortie = enfant.wait_with_output().unwrap();

    assert!(modifiee);
    assert!(!sortie.status.success(), "{}", journal(&sortie));
    let mut premiere_source = [0u8; 1];
    fs::File::open(&source)
        .unwrap()
        .read_exact(&mut premiere_source)
        .unwrap();
    assert_eq!(&premiere_source, b"Z");
    let copie = fs::read(&cible).unwrap();
    assert_eq!(
        copie.len(),
        8 * 1024 * 1024,
        "la copie vérifiée a été remplacée par l'ancienne destination"
    );
    assert_eq!(copie.first(), Some(&b'A'));
}

#[test]
fn erreur_retry_ne_renomme_pas_original_restaure() {
    let bac = BacASable::nouveau("erreur-retry");
    let source = bac.0.join("file.txt");
    let destination = bac.0.join("dest");
    let cible = destination.join("file.txt");
    ecrire(&source, b"NEW\n");
    ecrire(&cible, b"OLD\n");

    let sortie = commande(&bac, "copier", "erreur-retry")
        .env("CS_TEST_CORROMPRE", "file.txt")
        .env("CS_TEST_ECHEC_REPRISE", "1")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--essais")
        .arg("1")
        .arg(&source)
        .output()
        .unwrap();

    assert!(!sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&cible).unwrap(), b"OLD\n");
}

#[test]
fn annulation_pendant_nouvelle_copie_empeche_le_nettoyage() {
    let bac = BacASable::nouveau("annulation-retry");
    let source1 = bac.0.join("file1.txt");
    let source2 = bac.0.join("file2.txt");
    let destination = bac.0.join("dest");
    ecrire(&source1, b"UN\n");
    ecrire(&source2, &vec![b'N'; 8 * 1024 * 1024]);
    ecrire(&destination.join("file1.txt"), b"OLD1\n");
    ecrire(&destination.join("file2.txt"), b"OLD2\n");

    let mut enfant = commande(&bac, "deplacer", "annulation-retry")
        .env("CS_TEST_CORROMPRE", "file2.txt")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--fils")
        .arg("1")
        .arg("--limite")
        .arg("5000000")
        .arg(&source1)
        .arg(&source2)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (evenement, fil) = ecouter(&mut enfant, "\"phase\":\"nouvelle_copie\"");
    let recu = evenement.recv_timeout(Duration::from_secs(20)).is_ok();
    if recu {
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
    let _ = fil.join();

    assert!(recu, "phase nouvelle_copie non atteinte");
    assert_eq!(sortie.status.code(), Some(2), "{}", journal(&sortie));
    assert!(
        source1.exists(),
        "le premier original a été supprimé après annulation"
    );
    assert!(
        source2.exists(),
        "le second original a été supprimé après annulation"
    );
}

#[test]
fn liste_chainee_est_refusee_avant_ecriture() {
    let bac = BacASable::nouveau("liste-chainee");
    let source_a = bac.0.join("a.txt");
    let source_b = bac.0.join("b.txt");
    let destination_c = bac.0.join("c.txt");
    let liste = bac.0.join("liste.txt");
    ecrire(&source_a, b"A\n");
    ecrire(&source_b, b"B\n");
    ecrire(
        &liste,
        format!(
            "{}\t{}\n{}\t{}\n",
            source_a.display(),
            source_b.display(),
            source_b.display(),
            destination_c.display()
        )
        .as_bytes(),
    );

    let sortie = commande(&bac, "deplacer", "liste-chainee")
        .arg("--vers")
        .arg(&bac.0)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--fils")
        .arg("1")
        .arg("--liste")
        .arg(&liste)
        .output()
        .unwrap();

    assert!(!sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&source_a).unwrap(), b"A\n");
    assert_eq!(fs::read(&source_b).unwrap(), b"B\n");
    assert!(!destination_c.exists());
}

#[test]
fn temporaire_collisionne_est_refuse_avant_ecriture() {
    let bac = BacASable::nouveau("collision-temporaire");
    let source1 = bac.0.join("un/x");
    let source2 = bac.0.join("deux/.x.mimicopy-tmp");
    let destination = bac.0.join("dest");
    ecrire(&source1, &vec![b'X'; 8 * 1024 * 1024]);
    ecrire(&source2, b"T\n");
    ecrire(&destination.join("sentinel"), b"OK\n");

    let sortie = commande(&bac, "copier", "collision-temporaire")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--fils")
        .arg("2")
        .arg("--essais")
        .arg("0")
        .arg("--limite")
        .arg("5000000")
        .arg(&source1)
        .arg(&source2)
        .output()
        .unwrap();

    assert!(!sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(source1).unwrap().len(), 8 * 1024 * 1024);
    assert_eq!(fs::read(source2).unwrap(), b"T\n");
    let noms = fs::read_dir(&destination)
        .unwrap()
        .map(|entree| entree.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(noms, vec!["sentinel"]);
    assert!(!bac.0.join("historique/collision-temporaire.json").exists());
}

#[test]
fn dossier_et_temporaire_homonyme_restent_autorises() {
    let bac = BacASable::nouveau("dossier-temporaire-homonyme");
    let dossier = bac.0.join("foo");
    let fichier = bac.0.join(".foo.mimicopy-tmp");
    let destination = bac.0.join("dest");
    fs::create_dir_all(&dossier).unwrap();
    ecrire(&fichier, b"T\n");
    fs::create_dir_all(&destination).unwrap();

    let sortie = commande(&bac, "copier", "dossier-temporaire-homonyme")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--fils")
        .arg("1")
        .arg(&dossier)
        .arg(&fichier)
        .output()
        .unwrap();

    assert!(sortie.status.success(), "{}", journal(&sortie));
    assert!(destination.join("foo").is_dir());
    assert_eq!(
        fs::read(destination.join(".foo.mimicopy-tmp")).unwrap(),
        b"T\n"
    );
}
