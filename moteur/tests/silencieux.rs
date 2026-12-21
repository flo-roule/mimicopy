#![cfg(unix)]

//! Lot 6 — Éliminer les derniers silencieux (docs/plan-lot6-silencieux.md).
//!
//! A. `--conflit` / `--conflit-different` : toute valeur inconnue est refusée
//!    explicitement — code 64 dans main.rs (arguments, tous modes), erreur
//!    fatale (code 3) dans executer() pour la réponse stdin à la question
//!    « conflits » — y compris CHAQUE partie des formes combinées
//!    « intelligent:renommer ». Auparavant, executer() convertissait
//!    silencieusement ces valeurs en « ignorer » / « renommer ».
//! B. « Non supprimé (miroir) », « Miroir ignoré, comparaison incomplète » et
//!    l'échec d'écriture du fichier d'empreintes passent par
//!    erreur_planification → code de retour non nul. Ne comptent PAS :
//!    « Miroir : N élément(s) en trop laissé(s) » (refus utilisateur,
//!    informatif, code 0 conservé) et « Miroir ignoré, source incomplète »
//!    (déjà couvert par plan.incomplets dans le calcul final — voir
//!    miroir_incomplet.rs).

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct BacASable {
    racine: PathBuf,
}

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-silencieux-{}-{}",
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
        .env("XDG_RUNTIME_DIR", bac.chemin().join("runtime"))
        .env_remove("CS_TEST_CORROMPRE")
        .env_remove("CS_TEST_TOUJOURS")
        .env_remove("CS_TEST_DIRECT");
    commande
}

fn journal(sortie: &Output) -> String {
    format!(
        "code={:?}\nstdout:\n{}\nstderr:\n{}",
        sortie.status.code(),
        String::from_utf8_lossy(&sortie.stdout),
        String::from_utf8_lossy(&sortie.stderr)
    )
}

/// UID effectif du processus, lu dans /proc/self/status (sans dépendance
/// libc). Renvoie None si la lecture échoue (système sans /proc).
/// Garde-fou des tests basés sur EACCES (chmod) : sous root (uid 0), les
/// permissions ne bloquent rien — même pattern que planification_incomplete.rs.
fn uid_effectif() -> Option<u32> {
    let texte = fs::read_to_string("/proc/self/status").ok()?;
    let ligne = texte.lines().find(|l| l.starts_with("Uid:"))?;
    // Champs : réel, effectif, sauvegardé, filesystem.
    ligne.split_whitespace().nth(2)?.parse().ok()
}

/// Remarques journalisées dans l'événement final « fin » (même extraction
/// que planification_incomplete.rs).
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

/// Bac à sable avec un conflit : source « src/fichier.txt » (NOUVEAU) et
/// destination « dest/fichier.txt » (ANCIEN) déjà présente. Renvoie
/// (bac, source, fichier présent dans la destination).
fn scenario_conflit(nom: &str) -> (BacASable, PathBuf, PathBuf) {
    let bac = BacASable::nouveau(nom);
    let source = bac.chemin().join("src/fichier.txt");
    let present = bac.chemin().join("dest/fichier.txt");
    ecrire(&source, b"NOUVEAU\n");
    ecrire(&present, b"ANCIEN\n");
    (bac, source, present)
}

/// Lance `copier --vers DEST --conflit VALEUR SOURCE` (destination créée).
fn copier_conflit(
    bac: &BacASable,
    id: &str,
    destination: &Path,
    valeur: &str,
    source: &Path,
) -> Output {
    fs::create_dir_all(destination).expect("création de la destination");
    commande(bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg(id)
        .arg("--vers")
        .arg(destination)
        .arg("--conflit")
        .arg(valeur)
        .arg(source)
        .output()
        .expect("exécution du moteur")
}

/// Lance `copier --vers DEST --conflit demander SOURCE` en écrivant une
/// ligne de réponse sur stdin (voie de réponse à la question « conflits »).
fn copier_avec_reponse(
    bac: &BacASable,
    id: &str,
    destination: &Path,
    source: &Path,
    reponse: &str,
) -> Output {
    fs::create_dir_all(destination).expect("création de la destination");
    let mut enfant = commande(bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg(id)
        .arg("--vers")
        .arg(destination)
        .arg("--conflit")
        .arg("demander")
        .arg(source)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lancement du moteur");
    enfant
        .stdin
        .as_mut()
        .expect("stdin du moteur")
        .write_all(format!("{}\n", reponse).as_bytes())
        .expect("écriture de la réponse sur stdin");
    enfant
        .stdin
        .as_mut()
        .expect("stdin du moteur")
        .flush()
        .expect("flush de stdin");
    enfant.wait_with_output().expect("fin du moteur")
}

// ---------------------------------------------------------------------------
// A. Refus des valeurs --conflit / --conflit-different invalides
// ---------------------------------------------------------------------------

#[test]
fn argument_conflit_invalide_est_refuse() {
    // Toutes ces valeurs tombaient autrefois dans le fallback silencieux
    // d'executer() : converties en « ignorer », code 0, fichier laissé tel
    // quel. Désormais : code 64, message listant les valeurs acceptées.
    let invalides = [
        "Demander",               // casse
        "demander ",              // espace finale
        "",                       // chaîne vide
        ":renommer",              // première partie vide
        "intelligent:",           // seconde partie vide
        "intelligent:bogus",      // seconde partie inconnue
        "bogus:renommer",         // première partie inconnue
        "intelligent:renommer:x", // trois parties
    ];
    for (i, valeur) in invalides.iter().enumerate() {
        let (bac, source, present) = scenario_conflit(&format!("conflit-invalide-{}", i));
        let destination = bac.chemin().join("dest");
        let sortie = copier_conflit(
            &bac,
            &format!("conflit-invalide-{}", i),
            &destination,
            valeur,
            &source,
        );
        assert_eq!(
            sortie.status.code(),
            Some(64),
            "--conflit {:?} doit être refusé (code 64) : {}",
            valeur,
            journal(&sortie)
        );
        let stderr = String::from_utf8_lossy(&sortie.stderr);
        assert!(
            stderr.contains("invalide")
                && stderr.contains("demander")
                && stderr.contains("renommer"),
            "le message doit lister les valeurs acceptées : {}",
            journal(&sortie)
        );
        assert_eq!(
            fs::read(&present).unwrap(),
            b"ANCIEN\n",
            "aucune écriture ne doit avoir lieu : {}",
            journal(&sortie)
        );
        assert!(
            !destination.join("fichier (2).txt").exists(),
            "aucune copie renommée ne doit avoir lieu : {}",
            journal(&sortie)
        );
    }
}

#[test]
fn argument_conflit_demander_suffixe_est_refuse() {
    // Revue lot 6 (trou réel) : « demander:renommer » HORS --liste passait la
    // validation (les deux parties sont valides) puis était dégradé
    // silencieusement en « ignorer » SANS poser la question — la condition
    // d'executer() teste l'égalité sur la chaîne complète (« demander »).
    // Désormais : refus explicite code 64 AVANT toute copie. « demander »
    // SEUL reste accepté et pose la question (test suivant).
    for (i, valeur) in ["demander:renommer", "demander:ecraser"].iter().enumerate() {
        let (bac, source, present) = scenario_conflit(&format!("demander-suffixe-{}", i));
        let destination = bac.chemin().join("dest");
        let sortie = copier_conflit(
            &bac,
            &format!("demander-suffixe-{}", i),
            &destination,
            valeur,
            &source,
        );
        assert_eq!(
            sortie.status.code(),
            Some(64),
            "--conflit {:?} doit être refusé (code 64) avant toute copie : {}",
            valeur,
            journal(&sortie)
        );
        let stderr = String::from_utf8_lossy(&sortie.stderr);
        assert!(
            stderr.contains("suffixe") && stderr.contains("demander"),
            "le message doit expliquer le refus du suffixe : {}",
            journal(&sortie)
        );
        assert_eq!(
            fs::read(&present).unwrap(),
            b"ANCIEN\n",
            "aucune écriture ne doit avoir lieu : {}",
            journal(&sortie)
        );
        assert!(!destination.join("fichier (2).txt").exists());
    }
}

#[test]
fn demander_seul_pose_toujours_la_question() {
    // Non-régression : « demander » seul (hors --liste) pose toujours la
    // question « conflits » et applique la réponse stdin.
    let (bac, source, present) = scenario_conflit("demander-seul");
    let destination = bac.chemin().join("dest");
    let sortie = copier_avec_reponse(
        &bac,
        "demander-seul",
        &destination,
        &source,
        "conflit ecraser",
    );
    assert!(
        sortie.status.success(),
        "« demander » seul doit fonctionner : {}",
        journal(&sortie)
    );
    let stdout = String::from_utf8_lossy(&sortie.stdout);
    assert!(
        stdout.contains("\"t\":\"question\"") && stdout.contains("\"q\":\"conflits\""),
        "la question « conflits » doit être posée : {}",
        journal(&sortie)
    );
    assert_eq!(fs::read(&present).unwrap(), b"NOUVEAU\n");
}

#[test]
fn argument_conflit_different_invalide_est_refuse() {
    let invalides = ["bogus", "demander", "", "renommer:x"];
    for (i, valeur) in invalides.iter().enumerate() {
        let (bac, source, present) = scenario_conflit(&format!("different-invalide-{}", i));
        let destination = bac.chemin().join("dest");
        fs::create_dir_all(&destination).expect("création de la destination");
        let sortie = commande(&bac)
            .arg("copier")
            .arg("--historique")
            .arg(bac.chemin().join("historique"))
            .arg("--id")
            .arg(format!("different-invalide-{}", i))
            .arg("--vers")
            .arg(&destination)
            .arg("--conflit")
            .arg("intelligent")
            .arg("--conflit-different")
            .arg(valeur)
            .arg(&source)
            .output()
            .expect("exécution du moteur");
        assert_eq!(
            sortie.status.code(),
            Some(64),
            "--conflit-different {:?} doit être refusé (code 64) : {}",
            valeur,
            journal(&sortie)
        );
        let stderr = String::from_utf8_lossy(&sortie.stderr);
        assert!(
            stderr.contains("invalide") && stderr.contains("ecraser"),
            "le message doit lister les valeurs acceptées : {}",
            journal(&sortie)
        );
        assert_eq!(fs::read(&present).unwrap(), b"ANCIEN\n");
    }
}

#[test]
fn valeur_invalide_refusee_tous_modes() {
    // verifier : la validation s'applique aussi hors copie/déplacement.
    let bac = BacASable::nouveau("mode-verifier");
    let fichier = bac.chemin().join("fichier.txt");
    ecrire(&fichier, b"contenu\n");
    let sortie = commande(&bac)
        .arg("verifier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("mode-verifier")
        .arg("--conflit")
        .arg("bogus")
        .arg("--conflit-different")
        .arg("bogus")
        .arg(&fichier)
        .output()
        .expect("exécution du moteur");
    assert_eq!(
        sortie.status.code(),
        Some(64),
        "verifier --conflit bogus doit être refusé (code 64) : {}",
        journal(&sortie)
    );

    // deplacer : refus AVANT toute écriture (la source doit survivre).
    let bac = BacASable::nouveau("mode-deplacer");
    let source = bac.chemin().join("src/fichier.txt");
    let destination = bac.chemin().join("dest");
    ecrire(&source, b"contenu\n");
    fs::create_dir_all(&destination).expect("création de la destination");
    let sortie = commande(&bac)
        .arg("deplacer")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("mode-deplacer")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("bogus")
        .arg(&source)
        .output()
        .expect("exécution du moteur");
    assert_eq!(
        sortie.status.code(),
        Some(64),
        "deplacer --conflit bogus doit être refusé (code 64) : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&source).unwrap(),
        b"contenu\n",
        "la source ne doit pas avoir été touchée : {}",
        journal(&sortie)
    );
    assert!(!destination.join("fichier.txt").exists());
}

#[test]
fn valeurs_valides_et_formes_combinees_inchangees() {
    // Sans conflit : chaque valeur simple est acceptée et la copie réussit.
    for (i, valeur) in [
        "demander",
        "intelligent",
        "ignorer",
        "recent",
        "ecraser",
        "renommer",
    ]
    .iter()
    .enumerate()
    {
        let bac = BacASable::nouveau(&format!("valide-simple-{}", i));
        let source = bac.chemin().join("src/fichier.txt");
        let destination = bac.chemin().join("dest");
        ecrire(&source, b"contenu\n");
        let sortie = copier_conflit(
            &bac,
            &format!("valide-simple-{}", i),
            &destination,
            valeur,
            &source,
        );
        assert!(
            sortie.status.success(),
            "--conflit {:?} (valide) doit fonctionner : {}",
            valeur,
            journal(&sortie)
        );
        assert_eq!(
            fs::read(destination.join("fichier.txt")).unwrap(),
            b"contenu\n"
        );
    }

    // Formes combinées avec conflit réel : chaque partie est valide et la
    // seconde partie s'applique (comportement inchangé).
    let cas: [(&str, &[u8], bool); 3] = [
        // (forme, contenu attendu de dest/fichier.txt, copie « (2) » attendue)
        ("intelligent:renommer", b"ANCIEN\n", true),
        ("intelligent:ecraser", b"NOUVEAU\n", false),
        ("intelligent:ignorer", b"ANCIEN\n", false),
    ];
    for (i, (forme, attendu, copie_2)) in cas.iter().enumerate() {
        let (bac, source, present) = scenario_conflit(&format!("valide-combine-{}", i));
        let destination = bac.chemin().join("dest");
        let sortie = copier_conflit(
            &bac,
            &format!("valide-combine-{}", i),
            &destination,
            forme,
            &source,
        );
        assert!(
            sortie.status.success(),
            "--conflit {:?} (forme combinée valide) doit fonctionner : {}",
            forme,
            journal(&sortie)
        );
        assert_eq!(
            fs::read(&present).unwrap(),
            *attendu,
            "contenu inattendu pour {:?} : {}",
            forme,
            journal(&sortie)
        );
        assert_eq!(
            destination.join("fichier (2).txt").exists(),
            *copie_2,
            "copie renommée inattendue pour {:?} : {}",
            forme,
            journal(&sortie)
        );
    }

    // --conflit-different valide, passé séparément.
    let (bac, source, present) = scenario_conflit("valide-different");
    let destination = bac.chemin().join("dest");
    fs::create_dir_all(&destination).expect("création de la destination");
    let sortie = commande(&bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("valide-different")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("intelligent")
        .arg("--conflit-different")
        .arg("ecraser")
        .arg(&source)
        .output()
        .expect("exécution du moteur");
    assert!(
        sortie.status.success(),
        "--conflit-different ecraser (valide) doit fonctionner : {}",
        journal(&sortie)
    );
    assert_eq!(fs::read(&present).unwrap(), b"NOUVEAU\n");
}

#[test]
fn validation_avant_refus_liste_demander() {
    // Ordre des vérifications (lot 2.6 + lot 6) : une valeur INCONNUE est
    // refusée pour elle-même (message « invalide »), avant le refus
    // « --liste + demander » ; « demander » (valeur VALIDE) garde le message
    // du lot 2.6 — déjà couvert par liste_conflit.rs, revérifié ici.
    let bac = BacASable::nouveau("liste-ordre");
    let source = bac.chemin().join("src/fichier.txt");
    let destination = bac.chemin().join("dest");
    let copie = destination.join("copie.txt");
    let liste = bac.chemin().join("liste.txt");
    ecrire(&source, b"contenu\n");
    ecrire(
        &liste,
        format!("{}\t{}\n", source.display(), copie.display()).as_bytes(),
    );
    fs::create_dir_all(&destination).expect("création de la destination");

    let sortie = commande(&bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("liste-ordre-invalide")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("bogus")
        .arg("--liste")
        .arg(&liste)
        .output()
        .expect("exécution du moteur");
    assert_eq!(sortie.status.code(), Some(64), "{}", journal(&sortie));
    assert!(
        String::from_utf8_lossy(&sortie.stderr).contains("invalide"),
        "une valeur inconnue doit être refusée pour elle-même : {}",
        journal(&sortie)
    );

    let sortie = commande(&bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("liste-ordre-demander")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("demander")
        .arg("--liste")
        .arg(&liste)
        .output()
        .expect("exécution du moteur");
    assert_eq!(sortie.status.code(), Some(64), "{}", journal(&sortie));
    let stderr = String::from_utf8_lossy(&sortie.stderr);
    assert!(
        stderr.contains("demander") && stderr.contains("--liste"),
        "« demander » (valide) doit garder le refus du lot 2.6 : {}",
        journal(&sortie)
    );
    assert!(!copie.exists());
}

#[test]
fn reponse_stdin_conflit_invalide_est_refusee() {
    // Voie de réponse à la question « conflits » : autrefois convertie
    // silencieusement (« bogus » → « ignorer », code 0). Désormais : erreur
    // fatale explicite (code 3), aucune écriture.
    let reponses = [
        "conflit bogus",
        "conflit demander", // redemander n'a pas de sens après la question
        "conflit demander:renommer", // idem, forme combinée
        "conflit intelligent:bogus",
        "conflit", // réponse vide
    ];
    for (i, reponse) in reponses.iter().enumerate() {
        let (bac, source, present) = scenario_conflit(&format!("stdin-invalide-{}", i));
        let destination = bac.chemin().join("dest");
        let sortie = copier_avec_reponse(
            &bac,
            &format!("stdin-invalide-{}", i),
            &destination,
            &source,
            reponse,
        );
        assert_eq!(
            sortie.status.code(),
            Some(3),
            "la réponse {:?} doit être refusée (erreur fatale, code 3) : {}",
            reponse,
            journal(&sortie)
        );
        let stdout = String::from_utf8_lossy(&sortie.stdout);
        assert!(
            stdout.contains("\"t\":\"erreur\"") && stdout.contains("invalide"),
            "l'erreur doit être explicite dans les événements : {}",
            journal(&sortie)
        );
        assert_eq!(
            fs::read(&present).unwrap(),
            b"ANCIEN\n",
            "aucune écriture ne doit avoir lieu : {}",
            journal(&sortie)
        );
        assert!(!destination.join("fichier (2).txt").exists());
    }
}

#[test]
fn reponses_stdin_valides_inchangees() {
    // « ecraser » : la destination est remplacée.
    let (bac, source, present) = scenario_conflit("stdin-ecraser");
    let destination = bac.chemin().join("dest");
    let sortie = copier_avec_reponse(
        &bac,
        "stdin-ecraser",
        &destination,
        &source,
        "conflit ecraser",
    );
    assert!(sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&present).unwrap(), b"NOUVEAU\n");

    // « ignorer » : la destination est conservée.
    let (bac, source, present) = scenario_conflit("stdin-ignorer");
    let destination = bac.chemin().join("dest");
    let sortie = copier_avec_reponse(
        &bac,
        "stdin-ignorer",
        &destination,
        &source,
        "conflit ignorer",
    );
    assert!(sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&present).unwrap(), b"ANCIEN\n");

    // Forme combinée « intelligent:renommer » (ce que envoie l'app Python).
    let (bac, source, present) = scenario_conflit("stdin-combine");
    let destination = bac.chemin().join("dest");
    let sortie = copier_avec_reponse(
        &bac,
        "stdin-combine",
        &destination,
        &source,
        "conflit intelligent:renommer",
    );
    assert!(sortie.status.success(), "{}", journal(&sortie));
    assert_eq!(fs::read(&present).unwrap(), b"ANCIEN\n");
    assert_eq!(
        fs::read(destination.join("fichier (2).txt")).unwrap(),
        b"NOUVEAU\n"
    );

    // EOF sans réponse : le défaut « intelligent:renommer » est conservé.
    let (bac, source, present) = scenario_conflit("stdin-defaut");
    let destination = bac.chemin().join("dest");
    let sortie = copier_conflit(&bac, "stdin-defaut", &destination, "demander", &source);
    assert!(
        sortie.status.success(),
        "le défaut sur EOF doit rester « intelligent:renommer » : {}",
        journal(&sortie)
    );
    assert_eq!(fs::read(&present).unwrap(), b"ANCIEN\n");
    assert_eq!(
        fs::read(destination.join("fichier (2).txt")).unwrap(),
        b"NOUVEAU\n"
    );
}

// ---------------------------------------------------------------------------
// B. Échecs miroir / empreintes comptés au code de retour
// ---------------------------------------------------------------------------

#[test]
fn miroir_non_supprime_compte_dans_le_code_de_retour() {
    if uid_effectif() == Some(0) {
        eprintln!("test ignoré : uid effectif 0, chmod 555 ne bloque pas la suppression");
        return;
    }
    let bac = BacASable::nouveau("miroir-non-supprime");
    let source = bac.chemin().join("src");
    let destination = bac.chemin().join("dest");
    let en_trop = destination.join("src/en-trop");
    let important = en_trop.join("important.txt");
    ecrire(&source.join("a.txt"), b"source\n");
    ecrire(&important, b"destination\n");
    // « en-trop » en lecture seule : remove_dir_all échouera (EACCES).
    fs::set_permissions(&en_trop, fs::Permissions::from_mode(0o555)).unwrap();

    let sortie = commande(&bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("miroir-non-supprime")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("intelligent")
        .arg("--miroir")
        .arg("--miroir-confirme")
        .arg(&source)
        .output()
        .expect("exécution du moteur");

    // Rend le bac supprimable quoi qu'il arrive.
    fs::set_permissions(&en_trop, fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "un échec de suppression miroir doit faire échouer le code de retour : {}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("Non supprimé (miroir)"),
        "la remarque doit être journalisée : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&important).unwrap(),
        b"destination\n",
        "le fichier en trop doit être conservé"
    );
    assert_eq!(
        fs::read(destination.join("src/a.txt")).unwrap(),
        b"source\n",
        "la copie elle-même a réussi : {}",
        journal(&sortie)
    );
}

#[test]
fn miroir_comparaison_incomplete_compte_dans_le_code_de_retour() {
    if uid_effectif() == Some(0) {
        eprintln!("test ignoré : uid effectif 0, chmod 444 ne bloque pas la lecture");
        return;
    }
    let bac = BacASable::nouveau("miroir-comparaison-incomplete");
    let source = bac.chemin().join("src");
    let destination = bac.chemin().join("dest");
    // Sous-dossier présent des deux côtés : vide côté source, avec un fichier
    // côté destination. Le côté source est en lecture SANS traversal (444) :
    // la comparaison miroir ne pourra pas stat() « source/sous/present.txt »
    // (EACCES) → « comparaison incomplète ». Aucun fichier à copier, aucun
    // dossier illisible au parcours : sans le correctif du lot 6, le code de
    // retour serait 0 (simple remarque).
    let sous_source = source.join("sous");
    let present = destination.join("src/sous/present.txt");
    ecrire(&present, b"destination\n");
    fs::create_dir_all(&sous_source).unwrap();
    fs::set_permissions(&sous_source, fs::Permissions::from_mode(0o444)).unwrap();

    let sortie = commande(&bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("miroir-comparaison-incomplete")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("intelligent")
        .arg("--miroir")
        .arg("--miroir-confirme")
        .arg(&source)
        .output()
        .expect("exécution du moteur");

    fs::set_permissions(&sous_source, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(
        destination.join("src/sous"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "une comparaison miroir incomplète doit faire échouer le code de retour : {}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("comparaison incomplète"),
        "la remarque doit être journalisée : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&present).unwrap(),
        b"destination\n",
        "rien n'a pu être comparé, rien ne doit être supprimé"
    );
}

#[test]
fn miroir_refus_utilisateur_reste_sans_erreur() {
    // « Miroir : N élément(s) en trop laissé(s) » est un REFUS utilisateur :
    // informatif, il ne doit PAS compter dans le code de retour (lot 6).
    let bac = BacASable::nouveau("miroir-refus");
    let source = bac.chemin().join("src");
    let destination = bac.chemin().join("dest");
    let en_trop = destination.join("src/en-trop.txt");
    ecrire(&source.join("a.txt"), b"source\n");
    ecrire(&en_trop, b"destination\n");

    let mut enfant = commande(&bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("miroir-refus")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("intelligent")
        .arg("--miroir")
        .arg(&source)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lancement du moteur");
    enfant
        .stdin
        .as_mut()
        .expect("stdin du moteur")
        .write_all(b"miroir non\n")
        .expect("écriture de la réponse");
    enfant
        .stdin
        .as_mut()
        .expect("stdin du moteur")
        .flush()
        .expect("flush de stdin");
    let sortie = enfant.wait_with_output().expect("fin du moteur");

    assert_eq!(
        sortie.status.code(),
        Some(0),
        "le refus utilisateur du miroir ne doit pas faire échouer l'opération : {}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("en trop laissé"),
        "la remarque informative doit être journalisée : {}",
        journal(&sortie)
    );
    assert_eq!(fs::read(&en_trop).unwrap(), b"destination\n");
    assert_eq!(
        fs::read(destination.join("src/a.txt")).unwrap(),
        b"source\n"
    );
}

#[test]
fn echec_ecriture_fichier_empreintes_compte_dans_le_code_de_retour() {
    let bac = BacASable::nouveau("empreintes-inscriptible");
    let source = bac.chemin().join("src/fichier.txt");
    let destination = bac.chemin().join("dest");
    ecrire(&source, b"contenu\n");
    fs::create_dir_all(&destination).expect("création de la destination");
    // Un DOSSIER porte le nom du fichier d'empreintes : fs::write échouera
    // (EISDIR). L'identifiant est passé par --id, donc connu du test.
    let id = "lot6-empreintes";
    fs::create_dir_all(destination.join(format!("empreintes-{}.b2", id))).unwrap();

    let sortie = commande(&bac)
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg(id)
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--fichier-empreintes")
        .arg(&source)
        .output()
        .expect("exécution du moteur");

    assert_eq!(
        sortie.status.code(),
        Some(1),
        "l'échec d'écriture du fichier d'empreintes doit faire échouer le code de retour : {}",
        journal(&sortie)
    );
    assert!(
        remarques_finales(&sortie).contains("fichier d'empreintes"),
        "la remarque doit être journalisée : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(destination.join("fichier.txt")).unwrap(),
        b"contenu\n",
        "la copie elle-même a réussi : {}",
        journal(&sortie)
    );
}
