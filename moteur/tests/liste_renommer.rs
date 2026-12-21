#![cfg(unix)]

//! Fix séparé (contre-revue du lot 4, commit dédié) — `--liste --conflit
//! renommer` avec destination déjà présente.
//!
//! Bug préexistant : dans `planifier_fichier`, le bras `_` du match sur
//! `cfg.conflit` avalait « renommer » comme « ignorer » → saut silencieux
//! (`sautes:1`, `resultat:"ok"`, rien copié). Pour les sources top-level,
//! « renommer » est traité en amont (`reserver_premier_niveau`) ; pour
//! `--liste`, les entrées arrivent directement ici et la politique n'était
//! pas honorée. Correction : bras « renommer » explicite — nom libre calculé
//! à frais via `nom_libre_partage` (qui réserve le nom et son temporaire dans
//! `self.destinations`), `Fichier.dst` mis à jour avec un message, cohérent
//! avec ce que fait `analyser()` quand `conflit_different = renommer`.
//!
//! Les chemins de test sont construits sans caractères spéciaux JSON
//! (temp_dir + nom à tirets) : l'écriture JSON Lines manuelle est sûre ici.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct BacASable {
    racine: PathBuf,
}

impl BacASable {
    fn nouveau(nom: &str) -> Self {
        let racine = std::env::temp_dir().join(format!(
            "mimicopy-liste-renommer-{}-{}",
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

/// Lance `copier --vers DEST --conflit C --liste FICHIER` dans le bac à sable.
fn copier_liste(
    bac: &BacASable,
    id: &str,
    destination: &Path,
    conflit: &str,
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
        .arg(destination)
        .arg("--conflit")
        .arg(conflit)
        .arg("--liste")
        .arg(liste);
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

/// Ligne de l'événement final « fin », si présent.
fn ligne_fin(sortie: &Output) -> String {
    String::from_utf8_lossy(&sortie.stdout)
        .lines()
        .find(|l| l.contains("\"t\":\"fin\""))
        .unwrap_or("")
        .to_string()
}

/// Valeur numérique d'un champ de la ligne (« "cle":123 »).
fn champ_n(ligne: &str, cle: &str) -> Option<u64> {
    let marqueur = format!("\"{}\":", cle);
    let reste = ligne.split(&marqueur).nth(1)?;
    let chiffres: String = reste.chars().take_while(|c| c.is_ascii_digit()).collect();
    chiffres.parse().ok()
}

/// (destination, contenu source attendu, contenu ancien à préserver).
type Paire = (PathBuf, Vec<u8>, Vec<u8>);

/// Prépare un bac à sable avec deux paires source→destination dont les
/// destinations EXISTENT déjà (contenu « OLD »). Renvoie (bac, destination,
/// liste, paires).
fn scenario(nom: &str) -> (BacASable, PathBuf, PathBuf, Vec<Paire>) {
    let bac = BacASable::nouveau(nom);
    let destination = bac.chemin().join("dest");
    let contenu_a = b"contenu A\n".to_vec();
    let contenu_b = b"contenu B\n".to_vec();
    let src_a = bac.chemin().join("srcA/a.txt");
    let src_b = bac.chemin().join("srcB/b.txt");
    let dst_a = destination.join("a.txt");
    let dst_b = destination.join("b.txt");
    ecrire(&src_a, &contenu_a);
    ecrire(&src_b, &contenu_b);
    ecrire(&dst_a, b"OLD A\n");
    ecrire(&dst_b, b"OLD B\n");
    // JSON Lines (format moderne, lot 2.5) : {"src": "...", "dst": "..."}
    let liste = bac.chemin().join("liste.jsonl");
    ecrire(
        &liste,
        format!(
            "{{\"src\": \"{}\", \"dst\": \"{}\"}}\n{{\"src\": \"{}\", \"dst\": \"{}\"}}\n",
            src_a.display(),
            dst_a.display(),
            src_b.display(),
            dst_b.display()
        )
        .as_bytes(),
    );
    (
        bac,
        destination,
        liste,
        vec![
            (dst_a, contenu_a, b"OLD A\n".to_vec()),
            (dst_b, contenu_b, b"OLD B\n".to_vec()),
        ],
    )
}

/// Noms des fichiers renommés attendus (« a (2).txt », « b (2).txt »).
fn nom_renomme(dst: &Path) -> PathBuf {
    let nom = dst.file_name().unwrap().to_string_lossy();
    let (base, ext) = match nom.rfind('.') {
        Some(i) if i > 0 => (&nom[..i], &nom[i..]),
        _ => (&nom[..], ""),
    };
    dst.with_file_name(format!("{} (2){}", base, ext))
}

#[test]
fn liste_renommer_copie_sous_nouveau_nom() {
    let (bac, destination, liste, paires) = scenario("renommer");

    let sortie = copier_liste(&bac, "liste-renommer", &destination, "renommer", &liste);

    assert_eq!(
        sortie.status.code(),
        Some(0),
        "--liste --conflit renommer doit réussir : {}",
        journal(&sortie)
    );
    let fin = ligne_fin(&sortie);
    assert!(
        fin.contains("\"resultat\":\"ok\""),
        "résultat final « ok » : {}",
        journal(&sortie)
    );
    // Pas de saut silencieux : les DEUX entrées ont été copiées et vérifiées.
    assert_eq!(
        champ_n(&fin, "sautes"),
        Some(0),
        "aucun saut silencieux avec « renommer » : {}",
        journal(&sortie)
    );
    assert_eq!(
        champ_n(&fin, "verifies"),
        Some(2),
        "les deux copies doivent être vérifiées : {}",
        journal(&sortie)
    );
    for (dst, contenu_src, contenu_ancien) in &paires {
        // L'original est préservé…
        assert_eq!(
            fs::read(dst).expect("l'original doit exister"),
            *contenu_ancien,
            "la destination existante doit être préservée : {}",
            journal(&sortie)
        );
        // … et la copie existe sous le nom renommé, avec le bon contenu.
        let renomme = nom_renomme(dst);
        assert_eq!(
            fs::read(&renomme).expect("la copie renommée doit exister"),
            *contenu_src,
            "la copie renommée {} doit avoir le contenu source : {}",
            renomme.display(),
            journal(&sortie)
        );
    }
}

#[test]
fn liste_ignorer_saute_toujours() {
    // Non-régression : « ignorer » doit continuer à sauter les destinations
    // existantes (comportement inchangé par le fix « renommer »).
    let (bac, destination, liste, paires) = scenario("ignorer");

    let sortie = copier_liste(&bac, "liste-ignorer", &destination, "ignorer", &liste);

    assert_eq!(
        sortie.status.code(),
        Some(0),
        "--liste --conflit ignorer doit réussir (sauts comptés) : {}",
        journal(&sortie)
    );
    let fin = ligne_fin(&sortie);
    assert_eq!(
        champ_n(&fin, "sautes"),
        Some(2),
        "« ignorer » saute les deux destinations existantes : {}",
        journal(&sortie)
    );
    assert_eq!(
        champ_n(&fin, "verifies"),
        Some(0),
        "« ignorer » ne copie rien : {}",
        journal(&sortie)
    );
    for (dst, _contenu_src, contenu_ancien) in &paires {
        assert_eq!(
            fs::read(dst).expect("l'original doit exister"),
            *contenu_ancien,
            "« ignorer » ne touche pas à la destination : {}",
            journal(&sortie)
        );
        assert!(
            !nom_renomme(dst).exists(),
            "« ignorer » ne crée aucun fichier renommé : {}",
            journal(&sortie)
        );
    }
}
