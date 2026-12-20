use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

static COMPTEUR: AtomicU64 = AtomicU64::new(0);

struct BacASable {
    racine: PathBuf,
}

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        Self::dans(&std::env::temp_dir(), nom).expect("création du répertoire temporaire")
    }

    fn dans(base: &Path, nom: &str) -> std::io::Result<Self> {
        let numero = COMPTEUR.fetch_add(1, Ordering::Relaxed);
        let racine = base.join(format!(
            "mimicopy-robustesse-{}-{}-{}",
            std::process::id(),
            numero,
            nom
        ));
        fs::create_dir_all(&racine)?;
        for sous_dossier in ["home", "data", "config", "runtime"] {
            fs::create_dir_all(racine.join(sous_dossier))?;
        }
        Ok(Self { racine })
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
        .env("XDG_RUNTIME_DIR", bac.chemin().join("runtime"))
        .env_remove("CS_TEST_CORROMPRE")
        .env_remove("CS_TEST_TOUJOURS");
    commande
}

fn historique(commande: &mut Command, bac: &BacASable, id: &str) {
    commande
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg(id);
}

fn journal(sortie: &Output) -> String {
    format!(
        "code={:?}\nstdout:\n{}\nstderr:\n{}",
        sortie.status.code(),
        String::from_utf8_lossy(&sortie.stdout),
        String::from_utf8_lossy(&sortie.stderr)
    )
}

#[test]
fn deplacer_miroir_est_refuse_sans_toucher_aux_fichiers() {
    let bac = BacASable::nouveau("deplacer-miroir");
    let source = bac.chemin().join("srcdir");
    let destination = bac.chemin().join("dest");
    ecrire(&source.join("a.txt"), b"source\n");
    ecrire(&destination.join("srcdir/existant.txt"), b"destination\n");

    let mut cmd = commande(&bac);
    cmd.arg("deplacer");
    historique(&mut cmd, &bac, "deplacer-miroir");
    let sortie = cmd
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("intelligent")
        .arg("--miroir")
        .arg("--miroir-confirme")
        .arg(&source)
        .output()
        .expect("exécution du moteur");

    assert!(!sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(source.join("a.txt")).unwrap(), b"source\n");
    assert_eq!(
        fs::read(destination.join("srcdir/existant.txt")).unwrap(),
        b"destination\n"
    );
    assert!(!destination.join("srcdir/a.txt").exists());
}

#[test]
fn liste_source_egale_destination_est_refusee() {
    let bac = BacASable::nouveau("liste-meme-chemin");
    let fichier = bac.chemin().join("same.txt");
    let liste = bac.chemin().join("liste.txt");
    ecrire(&fichier, b"unique\n");
    ecrire(&liste, format!("{0}\t{0}\n", fichier.display()).as_bytes());

    let mut cmd = commande(&bac);
    cmd.arg("deplacer");
    historique(&mut cmd, &bac, "liste-meme-chemin");
    let sortie = cmd
        .arg("--vers")
        .arg(bac.chemin())
        .arg("--liste")
        .arg(&liste)
        .output()
        .expect("exécution du moteur");

    assert!(!sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&fichier).unwrap(), b"unique\n");
}

#[test]
fn liste_avec_destination_dupliquee_est_refusee() {
    let bac = BacASable::nouveau("liste-doublon");
    let source1 = bac.chemin().join("source1.txt");
    let source2 = bac.chemin().join("source2.txt");
    let destination = bac.chemin().join("dest");
    let cible = destination.join("out.txt");
    let liste = bac.chemin().join("liste.txt");
    ecrire(&source1, b"FIRST\n");
    ecrire(&source2, b"SECOND\n");
    fs::create_dir_all(&destination).unwrap();
    ecrire(
        &liste,
        format!(
            "{}\t{}\n{}\t{}\n",
            source1.display(),
            cible.display(),
            source2.display(),
            cible.display()
        )
        .as_bytes(),
    );

    let mut cmd = commande(&bac);
    cmd.arg("deplacer");
    historique(&mut cmd, &bac, "liste-doublon");
    let sortie = cmd
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--fils")
        .arg("1")
        .arg("--liste")
        .arg(&liste)
        .output()
        .expect("exécution du moteur");

    assert!(!sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&source1).unwrap(), b"FIRST\n");
    assert_eq!(fs::read(&source2).unwrap(), b"SECOND\n");
    assert!(!cible.exists());
}

#[test]
fn liste_avec_tabulation_dans_le_nom_est_refusee() {
    let bac = BacASable::nouveau("liste-tabulation");
    let source = bac.chemin().join("a\tb.txt");
    let destination = bac.chemin().join("dest");
    let cible = destination.join("out.txt");
    let liste = bac.chemin().join("liste.txt");
    ecrire(&source, b"contenu\n");
    fs::create_dir_all(&destination).unwrap();
    ecrire(
        &liste,
        format!("{}\t{}\n", source.display(), cible.display()).as_bytes(),
    );

    let mut cmd = commande(&bac);
    cmd.arg("copier");
    historique(&mut cmd, &bac, "liste-tabulation");
    let sortie = cmd
        .arg("--vers")
        .arg(&destination)
        .arg("--liste")
        .arg(&liste)
        .output()
        .expect("exécution du moteur");

    assert!(!sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&source).unwrap(), b"contenu\n");
    assert!(!cible.exists());
}

#[test]
fn liste_respecte_conflit_ignorer() {
    let bac = BacASable::nouveau("liste-ignorer");
    let source = bac.chemin().join("source.txt");
    let destination = bac.chemin().join("dest");
    let cible = destination.join("source.txt");
    let liste = bac.chemin().join("liste.txt");
    ecrire(&source, b"NOUVEAU\n");
    ecrire(&cible, b"ANCIEN\n");
    ecrire(
        &liste,
        format!("{}\t{}\n", source.display(), cible.display()).as_bytes(),
    );

    let mut cmd = commande(&bac);
    cmd.arg("copier");
    historique(&mut cmd, &bac, "liste-ignorer");
    let sortie = cmd
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ignorer")
        .arg("--liste")
        .arg(&liste)
        .output()
        .expect("exécution du moteur");

    assert!(sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&cible).unwrap(), b"ANCIEN\n");
    assert_eq!(fs::read(&source).unwrap(), b"NOUVEAU\n");
}

#[cfg(unix)]
#[test]
fn collision_renommer_conserve_les_deux_sources() {
    let bac = BacASable::nouveau("collision-source");
    let base_distante = Path::new("/dev/shm");
    if !base_distante.is_dir()
        || fs::metadata(bac.chemin()).unwrap().dev() == fs::metadata(base_distante).unwrap().dev()
    {
        eprintln!("test ignoré : pas de second système de fichiers dans /dev/shm");
        return;
    }
    let Ok(distant) = BacASable::dans(base_distante, "collision-destination") else {
        eprintln!("test ignoré : /dev/shm n'est pas accessible en écriture");
        return;
    };

    let source1 = bac.chemin().join("dir1/a.txt");
    let source2 = bac.chemin().join("dir2/a (2).txt");
    let destination = distant.chemin().join("dest");
    ecrire(&source1, b"FIRST-SOURCE\n");
    ecrire(&source2, b"SECOND-SOURCE\n");
    ecrire(&destination.join("a.txt"), b"OLD-DEST\n");

    let mut cmd = commande(&bac);
    cmd.arg("deplacer");
    historique(&mut cmd, &bac, "collision-renommer");
    let sortie = cmd
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("renommer")
        .arg("--fils")
        .arg("1")
        .arg(&source1)
        .arg(&source2)
        .output()
        .expect("exécution du moteur");

    assert!(sortie.status.success(), "{}", journal(&sortie));
    let mut contenus = fs::read_dir(&destination)
        .unwrap()
        .map(|entree| entree.unwrap().path())
        .filter(|chemin| chemin.file_name().unwrap() != "a.txt")
        .map(|chemin| fs::read(chemin).unwrap())
        .collect::<Vec<_>>();
    contenus.sort();
    assert_eq!(
        contenus,
        vec![b"FIRST-SOURCE\n".to_vec(), b"SECOND-SOURCE\n".to_vec()],
        "{}",
        journal(&sortie)
    );
}

#[test]
fn source_modifiee_pendant_deplacer_n_est_pas_supprimee() {
    let bac = BacASable::nouveau("source-modifiee");
    let source = bac.chemin().join("source.bin");
    let destination = bac.chemin().join("dest");
    let cible = destination.join("source.bin");
    ecrire(&source, &vec![b'A'; 8 * 1024 * 1024]);
    ecrire(&cible, b"OLD\n");

    let mut cmd = commande(&bac);
    cmd.arg("deplacer");
    historique(&mut cmd, &bac, "source-modifiee");
    let mut enfant = cmd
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
        .expect("lancement du moteur");

    let mut modifiee = false;
    for _ in 0..200 {
        let temporaire_assez_gros = fs::read_dir(&destination)
            .map(|entrees| {
                entrees.filter_map(Result::ok).any(|entree| {
                    let chemin = entree.path();
                    chemin.file_name().unwrap() != "source.bin"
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
    let sortie = enfant.wait_with_output().expect("fin du moteur");

    assert!(
        modifiee,
        "le temporaire n'a pas atteint 3 Mio : {}",
        journal(&sortie)
    );
    assert!(
        source.exists(),
        "la source modifiée a été supprimée : {}",
        journal(&sortie)
    );
    let mut premier = [0u8; 1];
    fs::File::open(&source)
        .unwrap()
        .read_exact(&mut premier)
        .unwrap();
    assert_eq!(&premier, b"Z");
    assert!(!sortie.status.success(), "{}", journal(&sortie));
}

#[test]
fn destination_existante_est_restauree_apres_echec() {
    let bac = BacASable::nouveau("destination-restauree");
    let source = bac.chemin().join("src/file.txt");
    let destination = bac.chemin().join("dest");
    let cible = destination.join("file.txt");
    ecrire(&source, b"NEW-CONTENT\n");
    ecrire(&cible, b"OLD-CONTENT\n");

    let mut cmd = commande(&bac);
    cmd.arg("copier");
    historique(&mut cmd, &bac, "destination-restauree");
    let sortie = cmd
        .env("CS_TEST_CORROMPRE", "file.txt")
        .env("CS_TEST_TOUJOURS", "1")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--essais")
        .arg("1")
        .arg(&source)
        .output()
        .expect("exécution du moteur");

    assert!(!sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(
        fs::read(&cible).unwrap(),
        b"OLD-CONTENT\n",
        "{}",
        journal(&sortie)
    );
    assert_eq!(fs::read(&source).unwrap(), b"NEW-CONTENT\n");
}
