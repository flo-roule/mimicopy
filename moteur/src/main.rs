//! mimicopy-moteur : copie, déplacement et revérification de fichiers
//! avec contrôle d'intégrité par empreinte.
//!
//! Utilisation :
//!   mimicopy-moteur copier   --vers DOSSIER [options] [--] SOURCE...
//!   mimicopy-moteur deplacer --vers DOSSIER [options] [--] SOURCE...
//!   mimicopy-moteur verifier [--attendu FICHIER] [--] CHEMIN...
//!
//! Options :
//!   --conflit demander|intelligent|ignorer|recent|ecraser|renommer  (défaut : demander)
//!                           intelligent : compare le fichier présent ; identique → rien,
//!                           copie interrompue → reprise, copie abîmée → recopie
//!   --conflit-different X   pour « intelligent », fichiers vraiment différents
//!                           (ignorer|recent|ecraser|renommer, défaut : renommer)
//!                           Toute valeur inconnue de --conflit ou
//!                           --conflit-different est refusée (code 64), y
//!                           compris chaque partie des formes combinées
//!                           « intelligent:renommer » (« demander » ne prend
//!                           pas de suffixe) ; une réponse invalide à la
//!                           question « conflits » est une erreur fatale
//!                           (code 3) — plus de conversion silencieuse.
//!   --algo b2|sha256        empreinte (défaut : b2 = BLAKE2b-512)
//!   --essais N              nouvelles copies si l'empreinte diffère (défaut : 2)
//!   --strict                relit depuis le disque et non depuis le cache
//!   --miroir                supprime de la destination ce qui n'est plus dans la source
//!   --miroir-confirme       sans demander confirmation (sinon : question)
//!   --exclure MOTIF         nom de fichier à ignorer (* et ?), répétable
//!   --limite OCTETS         débit maximum par seconde (0 = illimité)
//!   --fils N                fichiers traités en parallèle (défaut : automatique)
//!   --fichier-empreintes    écrit empreintes-ID.ALGO dans la destination
//!   --historique DOSSIER    où enregistrer l'historique
//!   --id ID                 identifiant de l'opération
//!   --liste FICHIER         paires à copier, une par ligne. Deux formats,
//!                           détectés d'après la première ligne non vide :
//!                           « { » suivi (après les espaces) d'un guillemet
//!                           ou de « } » => JSON Lines
//!                           (« {"src": "...", "dst": "..."} » par ligne) ;
//!                           « [ » => refusé (tableau JSON, message exact) ;
//!                           sinon ancien format « source<TAB>destination »
//!                           (encore accepté, avec un avertissement dans les
//!                           remarques). Un BOM UTF-8 en tête est ignoré. Mélanger les deux formats dans un
//!                           même fichier est refusé ; une ligne invalide
//!                           est une erreur explicite. En JSON Lines, les
//!                           chemins peuvent contenir tabulations, sauts de
//!                           ligne, guillemets, antislashs et unicode
//!                           (échappements JSON standards).
//!                           (« --conflit demander », y compris en forme
//!                           combinée « demander:X » ou par défaut,
//!                           y est refusé : code 64)
//!   --attendu FICHIER       pour « verifier » : empreintes attendues, une
//!                           par ligne, mêmes formats et détection que
//!                           --liste : JSON Lines
//!                           (« {"algo": "b2", "hash": "...", "chemin": "..."} »)
//!                           ou ancien format « algo<TAB>hash<TAB>chemin »
//!                           (avertissement dans les remarques). Une ligne
//!                           invalide, un algorithme inconnu ou une
//!                           empreinte vide sont des erreurs explicites.
//!   --attente-reseau S      attente maximale d'une reconnexion (défaut : 600)
//!   --simulation             dry-run (copier/deplacer/miroir) : AUCUNE écriture
//!                           persistante (destination, backups
//!                           .mimicopy-backup-*, temporaires, renommages,
//!                           suppressions, historique) ; un événement « action »
//!                           est émis par opération qui aurait été faite
//!                           (copier, supprimer-source, renommer,
//!                           supprimer-miroir, restaurer-backup,
//!                           supprimer-backup, ecrire-empreintes ; champs
//!                           source, destination, empreinte le cas échéant) ;
//!                           les questions interactives (conflits, miroir,
//!                           backups orphelins) sont posées comme en réel et
//!                           leurs réponses honorées ; le verrou de destination
//!                           est pris comme en réel pendant toute la
//!                           simulation ; le code de retour est identique au
//!                           mode réel pour tout échec détectable sans écrire —
//!                           une simulation suppose que les écritures
//!                           réussiraient : permissions en écriture, disque
//!                           plein et stockage défaillant ne sont PAS détectés.
//!                           Refusé explicitement (code 64)
//!                           avec « verifier » (qui n'écrit jamais rien) et
//!                           avec --attendu (réservé à verifier) ; --liste
//!                           reste utilisable. Seuls fichiers écrits : ceux
//!                           du verrou de destination.
//!
//! Sortie : un événement JSON par ligne. En --simulation, s'y ajoutent les
//! événements « action » (absents du mode réel, dont le flux est inchangé) ;
//! rien n'est écrit dans l'historique (le champ « historique » de l'événement
//! « fin » indique le chemin que le mode réel écrirait). Entrée : commandes « pause »,
//! « reprendre », « annuler », « limite N », « conflit X », « miroir oui|non »,
//! « backups restaurer|supprimer|ignorer » (lot 10 : sauvegardes orphelines
//! `.mimicopy-backup-*` détectées après acquisition du verrou, question posée
//! avant toute écriture ; fermeture/EOF/réponse invalide = ignorer, cette
//! question n'annule jamais l'opération).
//!
//! Verrou interprocessus (flock(2), sans dépendance) : « copier » et
//! « deplacer » prennent un verrou exclusif sur la destination, « verifier »
//! un verrou partagé sur chaque chemin racine, avant tout parcours. Les
//! fichiers de verrou vivent dans XDG_RUNTIME_DIR/mimicopy/verrous/ (repli :
//! /tmp/mimicopy-<uid>/verrous/), nommés par hash du chemin canonique. Une
//! opération qui attend le verrou émet « attente_verrou » (au début de
//! l'attente puis toutes les 5 s) puis « verrou_pris » ; une annulation
//! pendant l'attente sort en code 2. Limites : même machine uniquement,
//! chevauchements parent/enfant non détectés.

mod empreinte;
mod etat;
mod json;
mod operation;
mod systeme;
mod verrou;

use empreinte::Algo;
use operation::{Config, Mode};
use std::path::PathBuf;

fn aide() -> ! {
    let texte = include_str!("main.rs");
    for l in texte.lines().take_while(|l| l.starts_with("//!")) {
        println!(
            "{}",
            l.trim_start_matches("//!").strip_prefix(' ').unwrap_or("")
        );
    }
    std::process::exit(0)
}

fn sortir(msg: &str) -> ! {
    eprintln!("mimicopy-moteur : {}", msg);
    std::process::exit(64)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = match args.next().as_deref() {
        Some("copier") => Mode::Copier,
        Some("deplacer") => Mode::Deplacer,
        Some("verifier") => Mode::Verifier,
        Some("--version") => {
            println!("mimicopy-moteur {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => aide(),
    };
    let donnees = std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
                .join(".local/share")
        });
    let mut cfg = Config {
        mode,
        dest: PathBuf::new(),
        sources: Vec::new(),
        conflit: "demander".into(),
        conflit_different: "renommer".into(),
        algo: Algo::B2,
        essais: 2,
        strict: false,
        miroir: false,
        miroir_confirme: false,
        exclusions: Vec::new(),
        limite: 0,
        fils: 0,
        fichier_empreintes: false,
        historique: donnees.join("mimicopy/historique"),
        id: format!("{}-{}", etat::maintenant(), std::process::id()),
        liste: None,
        attendu: None,
        attente_max: 600,
        tampon: 1 << 20,
        simulation: false,
    };
    let mut fin_options = false;
    while let Some(a) = args.next() {
        if fin_options || !a.starts_with("--") {
            cfg.sources.push(PathBuf::from(a));
            continue;
        }
        let mut valeur = || {
            args.next()
                .unwrap_or_else(|| sortir(&format!("valeur manquante pour {}", a)))
        };
        match a.as_str() {
            "--" => fin_options = true,
            "--vers" => cfg.dest = PathBuf::from(valeur()),
            "--conflit" => cfg.conflit = valeur(),
            "--conflit-different" => cfg.conflit_different = valeur(),
            "--algo" => {
                cfg.algo = Algo::depuis(&valeur())
                    .unwrap_or_else(|| sortir("algorithme inconnu (b2 ou sha256)"))
            }
            "--essais" => cfg.essais = valeur().parse().unwrap_or(2),
            "--strict" => cfg.strict = true,
            "--miroir" => cfg.miroir = true,
            "--miroir-confirme" => {
                cfg.miroir = true;
                cfg.miroir_confirme = true
            }
            "--exclure" => cfg.exclusions.push(valeur()),
            "--limite" => cfg.limite = valeur().parse().unwrap_or(0),
            "--fils" => cfg.fils = valeur().parse().unwrap_or(0),
            "--fichier-empreintes" => cfg.fichier_empreintes = true,
            "--historique" => cfg.historique = PathBuf::from(valeur()),
            "--id" => cfg.id = valeur(),
            "--liste" => cfg.liste = Some(PathBuf::from(valeur())),
            "--attendu" => cfg.attendu = Some(PathBuf::from(valeur())),
            "--attente-reseau" => cfg.attente_max = valeur().parse().unwrap_or(600),
            "--simulation" => cfg.simulation = true,
            "--aide" | "--help" => aide(),
            _ => sortir(&format!("option inconnue : {}", a)),
        }
    }
    if cfg.id.contains('/') || cfg.id.starts_with('.') {
        sortir("identifiant invalide");
    }
    if mode != Mode::Verifier && cfg.dest.as_os_str().is_empty() {
        sortir("--vers DOSSIER est obligatoire");
    }
    if mode == Mode::Deplacer && cfg.miroir {
        sortir("--miroir est incompatible avec deplacer");
    }
    // Lot D1 (dry-run, docs/plan-dry-run.md) : « verifier --simulation » est
    // refusé explicitement (code 64) plutôt qu'accepté sans effet — verifier
    // n'écrit jamais rien, la simulation y est sans objet (leçon du fix
    // --limite du lot 7 : une combinaison sans objet ne doit pas être
    // laissée silencieuse).
    if mode == Mode::Verifier && cfg.simulation {
        sortir(
            "--simulation est refusé avec verifier : la vérification n'écrit rien, la simulation y est sans objet",
        );
    }
    // --attendu n'a de sens que pour « verifier » : sa combinaison avec
    // --simulation est sans objet dans TOUS les modes, refusée explicitement.
    if cfg.simulation && cfg.attendu.is_some() {
        sortir("--attendu est réservé à verifier : combinaison sans objet avec --simulation");
    }
    // Durcissement « demander:* » (défense en profondeur) — hook de TEST
    // uniquement, compilé sous #[cfg(debug_assertions)] donc INERTE dans le
    // binaire release (même pattern que CS_TEST_DIRECT / CS_TEST_CORROMPRE,
    // cf. tests/integration.sh). Il court-circuite la validation amont de
    // --conflit / --conflit-different CI-DESSOUS pour permettre aux tests
    // d'intégration (moteur/tests/silencieux.rs) d'exercer executer() et
    // planifier_fichier() DIRECTEMENT avec une valeur que main.rs refuserait
    // (ex. « demander:renommer ») : la validation amont est précisément ce
    // que ces tests doivent contourner pour prouver la défense en profondeur
    // dans executer(). Ne jamais utiliser hors tests.
    #[cfg(debug_assertions)]
    let conflit_brut = std::env::var("CS_TEST_CONFLIT_BRUT").is_ok();
    #[cfg(not(debug_assertions))]
    let conflit_brut = false;
    // Lot 6 : refus explicite des valeurs --conflit / --conflit-different
    // invalides, y compris CHAQUE partie des formes combinées
    // « intelligent:renommer » (auparavant converties silencieusement en
    // « ignorer » / « renommer » dans executer()). Placé AVANT le refus
    // « --liste + demander » (lot 2.6) : une valeur inconnue est refusée pour
    // elle-même, quel que soit le mode ; « demander » reste une valeur
    // valide, refusée ensuite avec --liste comme avant.
    // Revue lot 6 (trou réel) : une forme combinée dont la première partie
    // est « demander » est refusée — executer() ne posait la question que sur
    // la chaîne exacte « demander », donc « demander:renommer » était dégradé
    // silencieusement en « ignorer » sans poser la question. « demander »
    // SEUL reste accepté (hors --liste) et pose la question comme avant.
    // Durcissement ultérieur (défense en profondeur, sans changer le
    // comportement CLI) : executer() pose désormais la question dès que la
    // PREMIÈRE partie est « demander », la réponse stdin « demander:* » est
    // refusée (code 3) et planifier_fichier() échoue bruyamment sur
    // « demander » — ce refus amont reste la première ligne de défense.
    if !conflit_brut
        && cfg
            .conflit
            .split_once(':')
            .is_some_and(|(premiere, _)| premiere == "demander")
    {
        sortir(
            "--conflit demander ne prend pas de suffixe ; utilisez demander seul ou intelligent:renommer",
        );
    }
    if !conflit_brut {
        if let Err(message) = operation::valider_conflit(&cfg.conflit, true) {
            sortir(&format!("--conflit : {}", message));
        }
        if let Err(message) = operation::valider_conflit_different(&cfg.conflit_different) {
            sortir(&format!("--conflit-different : {}", message));
        }
    }
    if !conflit_brut && cfg.liste.is_some() && cfg.conflit.split(':').next() == Some("demander") {
        sortir("--conflit demander n'est pas supporté avec --liste ; utilisez ignorer, intelligent, recent, ecraser ou renommer");
    }
    if cfg.sources.is_empty() && cfg.liste.is_none() && cfg.attendu.is_none() {
        sortir("aucune source");
    }
    let sources: Vec<PathBuf> = cfg
        .sources
        .iter()
        .map(|s| std::path::absolute(s).unwrap_or_else(|_| s.clone()))
        .collect();
    cfg.sources = sources;
    std::process::exit(operation::executer(cfg));
}
