#![cfg(unix)]

//! Lot 2.5 — Formats non ambigus pour `--liste` et `--attendu`.
//!
//! Les deux options acceptent désormais du JSON Lines (une ligne = un objet
//! JSON plat à valeurs chaînes) en plus de l'ancien format TAB, détecté par
//! la première ligne non vide : commençant par « { » => JSON Lines, sinon
//! TAB. L'ancien format TAB reste accepté avec un avertissement dans les
//! remarques. Un mélange des deux formats dans un même fichier est refusé,
//! et toute ligne invalide est une erreur explicite (code 3), jamais un
//! silence ni un panic.
//!
//! Les chemins contenant tabulation, saut de ligne, guillemet, antislash ou
//! caractères unicode sont correctement parsés en JSON Lines (échappements
//! standards, y compris \uXXXX et paires de substitution).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct BacASable {
    racine: PathBuf,
}

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-formats-lignes-{}-{}",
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

/// Message de l'événement « erreur » (erreur fatale, code 3), si présent.
fn message_erreur(sortie: &Output) -> String {
    let texte = String::from_utf8_lossy(&sortie.stdout);
    match texte.lines().find(|l| l.contains("\"t\":\"erreur\"")) {
        Some(ligne) => match ligne.split("\"message\":\"").nth(1) {
            Some(reste) => reste.split('"').next().unwrap_or("").to_string(),
            None => String::new(),
        },
        None => String::new(),
    }
}

/// Échappe une chaîne comme le fait le moteur pour écrire du JSON : les
/// lignes JSON Lines des tests sont ainsi écrites sans ambiguïté.
fn json_chaine(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn json_paire(cle1: &str, val1: &str, cle2: &str, val2: &str) -> String {
    format!(
        "{{{}: {}, {}: {}}}",
        json_chaine(cle1),
        json_chaine(val1),
        json_chaine(cle2),
        json_chaine(val2)
    )
}

/// Lance `copier --vers DEST --conflit C --liste FICHIER` dans le bac à sable.
fn copier_liste(bac: &BacASable, id: &str, destination: &Path, liste: &Path) -> Output {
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
        .arg("ecraser")
        .arg("--liste")
        .arg(liste);
    cmd.output().expect("exécution du moteur")
}

/// Lance `verifier --attendu FICHIER` (sans chemin : les fichiers listés).
fn verifier_attendu(bac: &BacASable, id: &str, attendu: &Path) -> Output {
    let mut cmd = commande(bac);
    cmd.arg("verifier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg(id)
        .arg("--attendu")
        .arg(attendu);
    cmd.output().expect("exécution du moteur")
}

/// Copie un fichier par le moteur et renvoie le chemin de la copie.
fn copier_fichier(bac: &BacASable, id: &str, source: &Path) -> PathBuf {
    let destination = bac.chemin().join("dest");
    fs::create_dir_all(&destination).expect("création de la destination");
    let mut cmd = commande(bac);
    cmd.arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg(id)
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg(source);
    let sortie = cmd.output().expect("exécution du moteur");
    assert!(
        sortie.status.success(),
        "la copie de préparation doit réussir : {}",
        journal(&sortie)
    );
    destination.join(source.file_name().expect("nom du fichier source"))
}

/// Empreinte « h_src » d'une copie, lue dans l'historique de l'opération.
fn empreinte_historique(bac: &BacASable, id: &str, dst: &Path) -> String {
    let chemin = bac.chemin().join("historique").join(format!("{}.json", id));
    let texte = fs::read_to_string(&chemin).expect("historique lisible");
    let cle = format!("\"dst\":{}", json_chaine(&dst.to_string_lossy()));
    let ligne = texte
        .lines()
        .find(|l| l.contains(&cle))
        .expect("la copie doit apparaître dans l'historique");
    let reste = ligne
        .split("\"h_src\":\"")
        .nth(1)
        .expect("h_src doit être présent pour une copie vérifiée");
    reste
        .split('"')
        .next()
        .expect("empreinte hexadécimale")
        .to_string()
}

#[test]
fn liste_json_lines_accepte_chemins_avec_tab_newline_et_echappements() {
    let bac = BacASable::nouveau("liste-json-speciaux");
    let destination = bac.chemin().join("dest");

    // Chemins contenant tabulation, saut de ligne, guillemet, antislash, accents.
    let src1 = bac.chemin().join("src/étrange\t\"fichier\"\n\\nom.txt");
    let dst1 = destination.join("copie\tde\n\"fichier\"\\.txt");
    ecrire(&src1, b"contenu special\n");

    // Échappement \uXXXX écrit à la main (é) et paire de substitution (emoji).
    let src2 = bac.chemin().join("src/café.txt");
    let dst2 = destination.join("photo😀.txt");
    ecrire(&src2, b"unicode\n");

    let liste = bac.chemin().join("liste.jsonl");
    let ligne1 = json_paire(
        "src",
        &src1.to_string_lossy(),
        "dst",
        &dst1.to_string_lossy(),
    );
    // « café » et « 😀 » échappés à la main : \u00e9 et \ud83d\ude00.
    let src2_echappe = src2.to_string_lossy().replace('é', "\\u00e9");
    let dst2_echappe = dst2.to_string_lossy().replace('😀', "\\ud83d\\ude00");
    let ligne2 = format!(
        "{{\"src\": \"{}\", \"dst\": \"{}\"}}",
        src2_echappe, dst2_echappe
    );
    ecrire(&liste, format!("{}\n{}\n", ligne1, ligne2).as_bytes());

    let sortie = copier_liste(&bac, "liste-json-speciaux", &destination, &liste);

    assert!(
        sortie.status.success(),
        "une liste JSON Lines avec des chemins contenant tab et newline doit fonctionner : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&dst1).expect("la copie 1 doit exister"),
        b"contenu special\n",
        "{}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&dst2).expect("la copie 2 doit exister"),
        b"unicode\n",
        "les échappements \\uXXXX (y compris une paire de substitution) doivent être décodés : {}",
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
fn attendu_json_lines_accepte_chemins_avec_tab_newline() {
    let bac = BacASable::nouveau("attendu-json-speciaux");
    // La copie porte un nom contenant tabulation et saut de ligne.
    let source = bac.chemin().join("src/original\tnom\n.txt");
    ecrire(&source, "à vérifier\n".as_bytes());
    let copie = copier_fichier(&bac, "copie-preparation", &source);
    let empreinte = empreinte_historique(&bac, "copie-preparation", &copie);

    let attendu = bac.chemin().join("attendu.jsonl");
    let ligne = format!(
        "{{\"algo\": \"b2\", \"hash\": {}, \"chemin\": {}}}",
        json_chaine(&empreinte),
        json_chaine(&copie.to_string_lossy())
    );
    ecrire(&attendu, format!("{}\n", ligne).as_bytes());

    let sortie = verifier_attendu(&bac, "attendu-json-speciaux", &attendu);

    assert!(
        sortie.status.success(),
        "un fichier --attendu JSON Lines avec un chemin contenant tab et newline doit vérifier : {}",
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
        texte.contains("\"verifies\":1"),
        "le fichier doit être compté comme vérifié : {}",
        journal(&sortie)
    );
}

#[test]
fn liste_tab_toujours_acceptee_avec_avertissement() {
    let bac = BacASable::nouveau("liste-tab");
    let destination = bac.chemin().join("dest");
    let source = bac.chemin().join("src/fichier.txt");
    let copie = destination.join("copie.txt");
    ecrire(&source, b"contenu\n");
    let liste = bac.chemin().join("liste.txt");
    ecrire(
        &liste,
        format!("{}\t{}\n", source.display(), copie.display()).as_bytes(),
    );

    let sortie = copier_liste(&bac, "liste-tab", &destination, &liste);

    assert!(
        sortie.status.success(),
        "l'ancien format TAB de --liste doit rester accepté : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&copie).expect("la copie doit exister"),
        b"contenu\n",
        "{}",
        journal(&sortie)
    );
    let remarques = remarques_finales(&sortie);
    assert!(
        remarques.contains("TAB") && remarques.contains("JSON Lines"),
        "l'avertissement « format TAB détecté, préférez JSON Lines » doit apparaître dans les remarques : {}",
        journal(&sortie)
    );
}

#[test]
fn attendu_tab_toujours_accepte_avec_avertissement() {
    let bac = BacASable::nouveau("attendu-tab");
    let source = bac.chemin().join("src/fichier.txt");
    ecrire(&source, b"contenu\n");
    let copie = copier_fichier(&bac, "copie-preparation", &source);
    let empreinte = empreinte_historique(&bac, "copie-preparation", &copie);

    let attendu = bac.chemin().join("attendu.txt");
    ecrire(
        &attendu,
        format!("b2\t{}\t{}\n", empreinte, copie.display()).as_bytes(),
    );

    let sortie = verifier_attendu(&bac, "attendu-tab", &attendu);

    assert!(
        sortie.status.success(),
        "l'ancien format TAB de --attendu doit rester accepté : {}",
        journal(&sortie)
    );
    assert_eq!(
        resultat_final(&sortie).as_deref(),
        Some("ok"),
        "{}",
        journal(&sortie)
    );
    let remarques = remarques_finales(&sortie);
    assert!(
        remarques.contains("TAB") && remarques.contains("JSON Lines"),
        "l'avertissement « format TAB détecté, préférez JSON Lines » doit apparaître dans les remarques : {}",
        journal(&sortie)
    );
}

#[test]
fn liste_json_ligne_invalide_refusee_avec_erreur_explicite() {
    // Chaque contenu est une ligne JSON invalide ou inattendue : il doit être
    // refusé avec une erreur explicite (code 3), sans panic ni silence.
    let cas: &[(&str, &str)] = &[
        ("valeur-manquante", "{\"src\": \"a\", \"dst\": }"),
        ("objet-imbrique", "{\"src\": {\"x\": 1}, \"dst\": \"b\"}"),
        ("valeur-numerique", "{\"src\": 42, \"dst\": \"b\"}"),
        ("cle-manquante", "{\"src\": \"a\"}"),
        (
            "cle-inattendue",
            "{\"src\": \"a\", \"dst\": \"b\", \"extra\": \"c\"}",
        ),
        (
            "cle-dupliquee",
            "{\"src\": \"a\", \"src\": \"b\", \"dst\": \"c\"}",
        ),
        ("contenu-apres", "{\"src\": \"a\", \"dst\": \"b\"} trailing"),
        ("chaine-incomplete", "{\"src\": \"a"),
        (
            "echappement-invalide",
            "{\"src\": \"a\\q\", \"dst\": \"b\"}",
        ),
    ];
    for (nom, contenu) in cas {
        let bac = BacASable::nouveau(&format!("liste-json-{}", nom));
        let destination = bac.chemin().join("dest");
        let liste = bac.chemin().join("liste.jsonl");
        ecrire(&liste, format!("{}\n", contenu).as_bytes());

        let sortie = copier_liste(&bac, &format!("liste-json-{}", nom), &destination, &liste);

        assert_eq!(
            sortie.status.code(),
            Some(3),
            "une ligne JSON invalide ({}) doit être refusée avec une erreur fatale, sans panic : {}",
            nom,
            journal(&sortie)
        );
        let message = message_erreur(&sortie);
        assert!(
            message.contains("Ligne 1") && message.contains("invalide"),
            "l'erreur doit être explicite et localisée ligne par ligne ({}) : {}",
            nom,
            journal(&sortie)
        );
        assert!(
            !message.contains("source<TAB>"),
            "la ligne doit être parsée comme du JSON et non comme de l'ancien format TAB ({}) : {}",
            nom,
            journal(&sortie)
        );
    }
}

#[test]
fn attendu_json_ligne_invalide_refusee_avec_erreur_explicite() {
    let cas: &[(&str, &str)] = &[
        ("cle-manquante", "{\"algo\": \"b2\", \"hash\": \"abc\"}"),
        (
            "algo-inconnu",
            "{\"algo\": \"md5\", \"hash\": \"abc\", \"chemin\": \"/tmp/x\"}",
        ),
        (
            "valeur-numerique",
            "{\"algo\": \"b2\", \"hash\": 42, \"chemin\": \"/tmp/x\"}",
        ),
        (
            "hash-vide",
            "{\"algo\": \"b2\", \"hash\": \"\", \"chemin\": \"/tmp/x\"}",
        ),
    ];
    for (nom, contenu) in cas {
        let bac = BacASable::nouveau(&format!("attendu-json-{}", nom));
        let attendu = bac.chemin().join("attendu.jsonl");
        ecrire(&attendu, format!("{}\n", contenu).as_bytes());

        let sortie = verifier_attendu(&bac, &format!("attendu-{}", nom), &attendu);

        assert_eq!(
            sortie.status.code(),
            Some(3),
            "une ligne --attendu invalide ({}) doit être refusée avec une erreur fatale, sans panic : {}",
            nom,
            journal(&sortie)
        );
        let message = message_erreur(&sortie);
        assert!(
            message.contains("Ligne 1"),
            "l'erreur doit être localisée ligne par ligne ({}) : {}",
            nom,
            journal(&sortie)
        );
    }
}

#[test]
fn attendu_tab_lignes_invalides_refusees_avec_erreur_explicite() {
    // L'ancien format TAB de --attendu ignorait silencieusement les lignes
    // invalides : elles sont désormais refusées explicitement.
    let cas: &[(&str, &str)] = &[
        ("algo-inconnu", "md5\tabc\t/tmp/x\n"),
        ("hash-vide", "b2\t\t/tmp/x\n"),
        ("champs-manquants", "b2\tabc\n"),
    ];
    for (nom, contenu) in cas {
        let bac = BacASable::nouveau(&format!("attendu-tab-{}", nom));
        let attendu = bac.chemin().join("attendu.txt");
        ecrire(&attendu, contenu.as_bytes());

        let sortie = verifier_attendu(&bac, &format!("attendu-{}", nom), &attendu);

        assert_eq!(
            sortie.status.code(),
            Some(3),
            "une ligne TAB --attendu invalide ({}) doit être refusée explicitement : {}",
            nom,
            journal(&sortie)
        );
        assert!(
            message_erreur(&sortie).contains("Ligne 1"),
            "l'erreur doit être localisée ligne par ligne ({}) : {}",
            nom,
            journal(&sortie)
        );
    }
}

#[test]
fn melange_de_formats_dans_un_meme_fichier_est_refuse() {
    // Format détecté TAB (1re ligne), puis une ligne JSON : refus explicite.
    let bac = BacASable::nouveau("melange-tab-puis-json");
    let destination = bac.chemin().join("dest");
    let source = bac.chemin().join("src/fichier.txt");
    ecrire(&source, b"contenu\n");
    let liste = bac.chemin().join("liste.txt");
    ecrire(
        &liste,
        format!(
            "{}\t{}\n{}\n",
            source.display(),
            destination.join("copie.txt").display(),
            json_paire(
                "src",
                &source.to_string_lossy(),
                "dst",
                &destination.join("autre.txt").to_string_lossy()
            )
        )
        .as_bytes(),
    );

    let sortie = copier_liste(&bac, "melange-tab-puis-json", &destination, &liste);

    assert_eq!(
        sortie.status.code(),
        Some(3),
        "un mélange TAB puis JSON dans --liste doit être refusé : {}",
        journal(&sortie)
    );
    assert!(
        message_erreur(&sortie).contains("Ligne 2"),
        "le mélange doit être signalé ligne par ligne : {}",
        journal(&sortie)
    );

    // Format détecté JSON (1re ligne), puis une ligne TAB : refus explicite.
    let bac = BacASable::nouveau("melange-json-puis-tab");
    let destination = bac.chemin().join("dest");
    let source = bac.chemin().join("src/fichier.txt");
    ecrire(&source, b"contenu\n");
    let liste = bac.chemin().join("liste.jsonl");
    ecrire(
        &liste,
        format!(
            "{}\n{}\t{}\n",
            json_paire(
                "src",
                &source.to_string_lossy(),
                "dst",
                &destination.join("copie.txt").to_string_lossy()
            ),
            source.display(),
            destination.join("autre.txt").display()
        )
        .as_bytes(),
    );

    let sortie = copier_liste(&bac, "melange-json-puis-tab", &destination, &liste);

    assert_eq!(
        sortie.status.code(),
        Some(3),
        "un mélange JSON puis TAB dans --liste doit être refusé : {}",
        journal(&sortie)
    );
    assert!(
        message_erreur(&sortie).contains("Ligne 2"),
        "le mélange doit être signalé ligne par ligne : {}",
        journal(&sortie)
    );
}

#[test]
fn liste_json_applique_les_memes_validations_que_le_format_tab() {
    // Source et destination identiques.
    let bac = BacASable::nouveau("json-identiques");
    let destination = bac.chemin().join("dest");
    let source = bac.chemin().join("src/fichier.txt");
    ecrire(&source, b"contenu\n");
    let liste = bac.chemin().join("liste.jsonl");
    ecrire(
        &liste,
        format!(
            "{}\n",
            json_paire(
                "src",
                &source.to_string_lossy(),
                "dst",
                &source.to_string_lossy()
            )
        )
        .as_bytes(),
    );
    let sortie = copier_liste(&bac, "json-identiques", &destination, &liste);
    assert_eq!(
        sortie.status.code(),
        Some(3),
        "source == destination doit être refusé en JSON Lines comme en TAB : {}",
        journal(&sortie)
    );
    assert!(
        message_erreur(&sortie).contains("identiques"),
        "{}",
        journal(&sortie)
    );

    // Destination planifiée en double.
    let bac = BacASable::nouveau("json-doublon");
    let destination = bac.chemin().join("dest");
    let src1 = bac.chemin().join("src/a.txt");
    let src2 = bac.chemin().join("src/b.txt");
    ecrire(&src1, b"a\n");
    ecrire(&src2, b"b\n");
    let copie = destination.join("copie.txt");
    let liste = bac.chemin().join("liste.jsonl");
    ecrire(
        &liste,
        format!(
            "{}\n{}\n",
            json_paire(
                "src",
                &src1.to_string_lossy(),
                "dst",
                &copie.to_string_lossy()
            ),
            json_paire(
                "src",
                &src2.to_string_lossy(),
                "dst",
                &copie.to_string_lossy()
            )
        )
        .as_bytes(),
    );
    let sortie = copier_liste(&bac, "json-doublon", &destination, &liste);
    assert_eq!(
        sortie.status.code(),
        Some(3),
        "une destination dupliquée doit être refusée en JSON Lines comme en TAB : {}",
        journal(&sortie)
    );
    assert!(
        message_erreur(&sortie).contains("dupliqué"),
        "{}",
        journal(&sortie)
    );

    // Source qui n'est pas un fichier.
    let bac = BacASable::nouveau("json-source-dossier");
    let destination = bac.chemin().join("dest");
    let dossier = bac.chemin().join("src/dossier");
    fs::create_dir_all(&dossier).expect("création du dossier source");
    let liste = bac.chemin().join("liste.jsonl");
    ecrire(
        &liste,
        format!(
            "{}\n",
            json_paire(
                "src",
                &dossier.to_string_lossy(),
                "dst",
                &destination.join("copie.txt").to_string_lossy()
            )
        )
        .as_bytes(),
    );
    let sortie = copier_liste(&bac, "json-source-dossier", &destination, &liste);
    assert_eq!(
        sortie.status.code(),
        Some(3),
        "une source qui n'est pas un fichier doit être refusée en JSON Lines comme en TAB : {}",
        journal(&sortie)
    );
    assert!(
        message_erreur(&sortie).contains("pas un fichier"),
        "{}",
        journal(&sortie)
    );
}

#[test]
fn liste_tab_chemin_commencant_par_accolade_est_traite_en_tab() {
    // M1 : une liste TAB dont la première ligne non vide commence par « { »
    // (chemin relatif « {dir}/f.txt ») doit rester traitée en TAB — copie
    // effectuée + avertissement — et non détectée JSON puis refusée.
    let bac = BacASable::nouveau("tab-accolade");
    let destination = bac.chemin().join("dest");
    fs::create_dir_all(&destination).expect("création de la destination");
    let source = bac.chemin().join("{dir}/f.txt");
    ecrire(&source, b"contenu\n");
    let copie = destination.join("copie.txt");
    let liste = bac.chemin().join("liste.txt");
    ecrire(
        &liste,
        format!("{{dir}}/f.txt\t{}\n", copie.display()).as_bytes(),
    );

    // Le moteur résout les chemins relatifs depuis son répertoire courant.
    let mut cmd = commande(&bac);
    cmd.current_dir(bac.chemin())
        .arg("copier")
        .arg("--historique")
        .arg(bac.chemin().join("historique"))
        .arg("--id")
        .arg("tab-accolade")
        .arg("--vers")
        .arg(&destination)
        .arg("--conflit")
        .arg("ecraser")
        .arg("--liste")
        .arg(&liste);
    let sortie = cmd.output().expect("exécution du moteur");

    assert!(
        sortie.status.success(),
        "une liste TAB dont la première ligne commence par « {{ » doit rester traitée en TAB : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&copie).expect("la copie doit exister"),
        b"contenu\n",
        "{}",
        journal(&sortie)
    );
    let remarques = remarques_finales(&sortie);
    assert!(
        remarques.contains("TAB") && remarques.contains("JSON Lines"),
        "l'avertissement « format TAB détecté » doit apparaître dans les remarques : {}",
        journal(&sortie)
    );
}

#[test]
fn json_lines_avec_bom_est_acceptee() {
    // M2 : un BOM UTF-8 (U+FEFF) en tête de fichier ne doit pas faire
    // détecter le format TAB avec un message trompeur.
    let bac = BacASable::nouveau("bom-json");
    let destination = bac.chemin().join("dest");
    let source = bac.chemin().join("src/fichier.txt");
    let copie = destination.join("copie.txt");
    ecrire(&source, b"contenu\n");
    let liste = bac.chemin().join("liste.jsonl");
    let ligne = json_paire(
        "src",
        &source.to_string_lossy(),
        "dst",
        &copie.to_string_lossy(),
    );
    ecrire(&liste, format!("\u{feff}{}\n", ligne).as_bytes());

    let sortie = copier_liste(&bac, "bom-json", &destination, &liste);

    assert!(
        sortie.status.success(),
        "un fichier JSON Lines avec BOM en tête doit être accepté comme JSON : {}",
        journal(&sortie)
    );
    assert_eq!(
        fs::read(&copie).expect("la copie doit exister"),
        b"contenu\n",
        "{}",
        journal(&sortie)
    );

    // Le BOM est aussi retiré devant l'ancien format TAB.
    let bac = BacASable::nouveau("bom-tab");
    let destination = bac.chemin().join("dest");
    let source = bac.chemin().join("src/fichier.txt");
    let copie = destination.join("copie.txt");
    ecrire(&source, b"contenu\n");
    let liste = bac.chemin().join("liste.txt");
    ecrire(
        &liste,
        format!("\u{feff}{}\t{}\n", source.display(), copie.display()).as_bytes(),
    );

    let sortie = copier_liste(&bac, "bom-tab", &destination, &liste);

    assert!(
        sortie.status.success(),
        "un fichier TAB avec BOM en tête doit rester accepté : {}",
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
fn premiere_ligne_tableau_json_refusee_avec_message_exact() {
    // M3 : une première ligne « [...] » (tableau JSON) ne doit pas être
    // détectée TAB avec le message trompeur « paire source<TAB>… ».
    let bac = BacASable::nouveau("tableau-liste");
    let destination = bac.chemin().join("dest");
    let liste = bac.chemin().join("liste.jsonl");
    ecrire(&liste, b"[\"a\", \"b\"]\n");

    let sortie = copier_liste(&bac, "tableau-liste", &destination, &liste);

    assert_eq!(
        sortie.status.code(),
        Some(3),
        "un tableau JSON en première ligne de --liste doit être refusé : {}",
        journal(&sortie)
    );
    let message = message_erreur(&sortie);
    assert!(
        message.contains("tableau"),
        "le message doit nommer le tableau JSON : {}",
        journal(&sortie)
    );
    assert!(
        !message.contains("source<TAB>"),
        "le message ne doit pas évoquer le format TAB : {}",
        journal(&sortie)
    );

    // Même exigence pour --attendu.
    let bac = BacASable::nouveau("tableau-attendu");
    let attendu = bac.chemin().join("attendu.jsonl");
    ecrire(&attendu, b"[\"b2\", \"hash\", \"/chemin\"]\n");

    let sortie = verifier_attendu(&bac, "tableau-attendu", &attendu);

    assert_eq!(
        sortie.status.code(),
        Some(3),
        "un tableau JSON en première ligne de --attendu doit être refusé : {}",
        journal(&sortie)
    );
    let message = message_erreur(&sortie);
    assert!(
        message.contains("tableau") && !message.contains("algo<TAB>"),
        "le message doit nommer le tableau JSON, pas le format TAB : {}",
        journal(&sortie)
    );
}
