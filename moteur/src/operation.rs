//! Copie, déplacement et revérification.

use crate::empreinte::Algo;
use crate::etat::{maintenant, Etat, Fichier, MetaSource};
use crate::json::{self, Obj};
use crate::systeme::{self, Genre, Stockage};
use crate::verrou::{self, Acquisition};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering::*};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Copier,
    Deplacer,
    Verifier,
}

/// Valeurs acceptées de `--conflit` (lot 6) : toute autre valeur est refusée
/// explicitement — code 64 dans main.rs, erreur fatale dans executer() — au
/// lieu d'être convertie silencieusement en « ignorer ».
pub const VALEURS_CONFLIT: &[&str] = &[
    "demander",
    "intelligent",
    "ignorer",
    "recent",
    "ecraser",
    "renommer",
];

/// Valeurs acceptées de `--conflit-different` et de la seconde partie des
/// formes combinées « conflit:different » (lot 6 : refus explicite de toute
/// autre valeur, autrefois convertie silencieusement en « renommer »).
pub const VALEURS_CONFLIT_DIFFERENT: &[&str] = &["ignorer", "recent", "ecraser", "renommer"];

/// Valide une valeur de `--conflit-different`.
pub fn valider_conflit_different(valeur: &str) -> Result<(), String> {
    if VALEURS_CONFLIT_DIFFERENT.contains(&valeur) {
        Ok(())
    } else {
        Err(format!(
            "valeur invalide « {} » (valeurs acceptées : {})",
            valeur,
            VALEURS_CONFLIT_DIFFERENT.join(", ")
        ))
    }
}

/// Valide une valeur de `--conflit`, y compris la forme combinée
/// « conflit:conflit_different » : CHAQUE partie est vérifiée séparément.
/// `demander_permis` vaut faux pour une réponse à la question « conflits » :
/// redemander n'y a pas de sens, la question vient d'être posée.
pub fn valider_conflit(valeur: &str, demander_permis: bool) -> Result<(), String> {
    let (conflit, different) = match valeur.split_once(':') {
        Some((a, b)) => (a, Some(b)),
        None => (valeur, None),
    };
    let conflit_ok =
        VALEURS_CONFLIT.contains(&conflit) && (demander_permis || conflit != "demander");
    let different_ok = different.is_none_or(|d| VALEURS_CONFLIT_DIFFERENT.contains(&d));
    if conflit_ok && different_ok {
        return Ok(());
    }
    Err(format!(
        "valeur invalide « {} » (conflit : {}{} ; fichiers différents : {})",
        valeur,
        VALEURS_CONFLIT.join(", "),
        if demander_permis {
            ""
        } else {
            ", sans « demander » (réponse à la question)"
        },
        VALEURS_CONFLIT_DIFFERENT.join(", ")
    ))
}

pub struct Config {
    pub mode: Mode,
    pub dest: PathBuf,
    pub sources: Vec<PathBuf>,
    pub conflit: String,
    pub conflit_different: String,
    pub algo: Algo,
    pub essais: u32,
    pub strict: bool,
    pub miroir: bool,
    pub miroir_confirme: bool,
    pub exclusions: Vec<String>,
    pub limite: u64,
    pub fils: usize,
    pub fichier_empreintes: bool,
    pub historique: PathBuf,
    pub id: String,
    pub liste: Option<PathBuf>,
    pub attendu: Option<PathBuf>,
    pub attente_max: u64,
    pub tampon: usize,
    /// Mode --simulation (lot D1, docs/plan-dry-run.md) : aucune écriture
    /// persistante hors fichiers de verrou ; les opérations qui auraient été
    /// faites sont émises en événements « action » ; le code de retour est
    /// identique au mode réel pour tout échec détectable sans écrire (une
    /// simulation suppose que les écritures réussiraient — permissions en
    /// écriture, disque plein, stockage défaillant non détectés). Refusé
    /// avec verifier (main.rs, code 64).
    pub simulation: bool,
}

/// Contexte figé d'une opération, partagé par les fils d'exécution.
pub struct Ctx {
    pub cfg: Config,
    pub dest: Stockage,
    pub reseau: bool,
    pub strict: bool,
    pub direct: bool, // écriture directe sous le nom final (MTP)
    pub etat: &'static Etat,
    algo: AtomicU8,
    destinations: Mutex<HashSet<PathBuf>>,
    sauvegardes: Mutex<HashMap<PathBuf, Option<PathBuf>>>,
    prochain_sauvegarde: AtomicU64,
    /// Registre des écritures SIMULÉES (lot D1) : destination → empreinte
    /// que le fichier contiendrait en mode réel. Consulté par relire() pour
    /// que la phase de vérification aboutisse comme en réel (CA3) sans rien
    /// écrire. Vide hors simulation.
    simule_empreintes: Mutex<HashMap<PathBuf, String>>,
    /// Destinations issues d'un renommage (politique « renommer », lot D1) :
    /// l'action émise est « renommer » plutôt que « copier ».
    simule_renomes: Mutex<HashSet<PathBuf>>,
    /// Sources qui seraient supprimées (déplacement, lot D1) : sert à mirorer
    /// le contrôle « dossier vide » du nettoyage réel sans rien supprimer.
    simule_supprimes: Mutex<HashSet<PathBuf>>,
}

fn code_algo(a: Algo) -> u8 {
    match a {
        Algo::B2 => 0,
        Algo::Sha256 => 1,
    }
}

enum Erreur {
    Annule,
    Io(io::Error),
}

impl From<io::Error> for Erreur {
    fn from(e: io::Error) -> Self {
        Erreur::Io(e)
    }
}

fn transitoire(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(5 | 6 | 11 | 19 | 100 | 101 | 103 | 104 | 107 | 110 | 112 | 113 | 116)
    ) || matches!(
        e.kind(),
        io::ErrorKind::TimedOut
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::NotConnected
    )
}

fn message_io(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(28) => "plus de place sur la destination".into(),
        Some(13) | Some(1) => "accès refusé".into(),
        Some(36) => "nom trop long pour la destination".into(),
        Some(22) => "nom de fichier refusé par la destination (caractères interdits ?)".into(),
        Some(95) => "opération non prise en charge par la destination".into(),
        _ => e.to_string(),
    }
}

pub fn correspond(motif: &[u8], nom: &[u8]) -> bool {
    match (motif.first(), nom.first()) {
        (None, None) => true,
        (Some(b'*'), _) => {
            correspond(&motif[1..], nom) || (!nom.is_empty() && correspond(motif, &nom[1..]))
        }
        (Some(b'?'), Some(_)) => correspond(&motif[1..], &nom[1..]),
        (Some(a), Some(b)) if a == b => correspond(&motif[1..], &nom[1..]),
        _ => false,
    }
}

fn temporaire(dst: &Path) -> PathBuf {
    let nom = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    dst.with_file_name(format!(".{}.mimicopy-tmp", nom))
}

fn reserver_destination(
    destinations: &Mutex<HashSet<PathBuf>>,
    dst: &Path,
    avec_temporaire: bool,
) -> Result<(), String> {
    let cle = cle_chemin(dst);
    let cle_temporaire = avec_temporaire.then(|| cle_chemin(&temporaire(dst)));
    let mut reservees = destinations.lock().unwrap();
    if reservees.contains(&cle)
        || cle_temporaire
            .as_ref()
            .is_some_and(|cle| reservees.contains(cle))
    {
        return Err(format!(
            "Destination ou temporaire planifié en double : {}",
            dst.display()
        ));
    }
    reservees.insert(cle);
    if let Some(cle_temporaire) = cle_temporaire {
        reservees.insert(cle_temporaire);
    }
    Ok(())
}

fn nom_libre_partage(
    dossier: &Path,
    nom: &str,
    est_dossier: bool,
    avec_temporaire: bool,
    destinations: &Mutex<HashSet<PathBuf>>,
) -> PathBuf {
    let (base, ext) = match nom.rfind('.') {
        Some(i) if !est_dossier && i > 0 => (&nom[..i], &nom[i..]),
        _ => (nom, ""),
    };
    let mut n = 2;
    loop {
        let p = dossier.join(format!("{} ({}){}", base, n, ext));
        let cle = cle_chemin(&p);
        let chemin_temporaire = avec_temporaire.then(|| temporaire(&p));
        let cle_temporaire = chemin_temporaire.as_ref().map(|p| cle_chemin(p));
        let mut reservees = destinations.lock().unwrap();
        let absent =
            matches!(fs::symlink_metadata(&p), Err(e) if e.kind() == io::ErrorKind::NotFound);
        let temporaire_absent = chemin_temporaire.as_ref().is_none_or(
            |p| matches!(fs::symlink_metadata(p), Err(e) if e.kind() == io::ErrorKind::NotFound),
        );
        let temporaire_libre = cle_temporaire
            .as_ref()
            .is_none_or(|cle| !reservees.contains(cle));
        if absent && temporaire_absent && temporaire_libre && !reservees.contains(&cle) {
            reservees.insert(cle);
            if let Some(cle_temporaire) = cle_temporaire {
                reservees.insert(cle_temporaire);
            }
            return p;
        }
        n += 1;
    }
}

fn cle_chemin(p: &Path) -> PathBuf {
    let absolu = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    if let Ok(canon) = fs::canonicalize(&absolu) {
        return canon;
    }
    if let (Some(parent), Some(nom)) = (absolu.parent(), absolu.file_name()) {
        if let Ok(canon) = fs::canonicalize(parent) {
            return canon.join(nom);
        }
    }
    absolu
}

// ------------------------------------------------------- mode simulation --
//
// Lot D1 (dry-run) : en --simulation, aucune écriture persistante hors
// fichiers de verrou. Chaque acte d'écriture du mode réel est soit supprimé,
// soit miroité par un contrôle en LECTURE qui reproduit les erreurs
// détectables sans écrire (mêmes messages, donc mêmes codes de retour — CA3).
// Limites assumées et documentées : une simulation ne peut pas détecter les
// échecs qui ne se manifestent qu'à l'écriture (permissions sur un
// sous-dossier, disque plein, stockage défaillant) ; elle suppose que les
// écritures réussiraient. Les errno ci-dessous sont les valeurs Linux
// (le projet cible Ubuntu/Nautilus, comme verrou.rs et transitoire()).

/// ENOTDIR (20) : un composant du chemin n'est pas un dossier.
const ENOTDIR: i32 = 20;
/// EEXIST (17) : le chemin existe déjà (erreur de create_dir_all sur un
/// fichier existant).
const EEXIST: i32 = 17;

/// Miroir en lecture de la résolution de chemin par le noyau : remonte les
/// ancêtres de `cible` jusqu'au premier existant. Renvoie l'erreur que le
/// mode réel rencontrerait à l'ouverture ou à la création (ancêtre non
/// dossier → ENOTDIR, ancêtre illisible → erreur système) ; None si le
/// chemin est resolvable. Un ancêtre absent sera créé par le mode réel
/// (create_dir_all en amont) : tenu pour créable — limite documentée, les
/// permissions ne sont pas testables sans écrire.
fn ancetre_bloquant(cible: &Path) -> Option<io::Error> {
    let mut courant = cible.parent();
    while let Some(ancetre) = courant {
        match fs::symlink_metadata(ancetre) {
            Ok(m) => {
                return if m.is_dir() {
                    None
                } else {
                    Some(io::Error::from_raw_os_error(ENOTDIR))
                };
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => courant = ancetre.parent(),
            // ENOTDIR entre autres : un ancêtre plus haut n'est pas un dossier.
            Err(e) => return Some(e),
        }
    }
    None
}

/// Miroir en lecture de `fs::create_dir_all` pour le mode simulation :
/// reproduit les échecs détectables sans écrire (chemin existant non
/// dossier → EEXIST comme create_dir_all, ancêtre non dossier → ENOTDIR) ;
/// un dossier absent sous un ancêtre dossier est tenu pour créable (limite
/// documentée : permissions non testables sans écriture).
fn creation_dossier_simulee(chemin: &Path) -> io::Result<()> {
    match fs::symlink_metadata(chemin) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(io::Error::from_raw_os_error(EEXIST)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => match ancetre_bloquant(chemin) {
            Some(e) => Err(e),
            None => Ok(()),
        },
        Err(e) => Err(e),
    }
}

/// Corrompt une empreinte simulée (hooks de test CS_TEST_CORROMPRE /
/// CS_TEST_TOUJOURS en mode simulation) : le mode réel abîme le fichier
/// écrit, la simulation abîme l'empreinte du registre pour que la
/// vérification détecte la « corruption » exactement comme en réel (CA3).
#[cfg(debug_assertions)]
fn corrompre_empreinte_simulee(empreinte: &mut String) {
    if empreinte.is_empty() {
        return;
    }
    if empreinte.starts_with('a') {
        empreinte.replace_range(..1, "b");
    } else {
        empreinte.replace_range(..1, "a");
    }
}

/// Réservation des destinations de premier niveau : détection des doublons
/// dans l'opération et calcul des noms libres pour les éléments à renommer.
///
/// Appelée APRÈS l'acquisition du verrou exclusif de la destination (revue à
/// froid du lot 4) : c'est le seul moment où l'état de la destination est
/// fiable. Entre la planification initiale et le verrou, un autre processus a
/// pu écrire dans la destination et périmer des noms libres calculés trop
/// tôt — la politique « renommer » était alors violée (le second processus
/// perdait sa copie). La politique de conflit est déjà choisie (éventuellement
/// via la question, posée avant le verrou) : on ne re-pose aucune question,
/// on re-détecte mécaniquement les conflits sur l'état frais. Les autres
/// politiques sont tranchées à frais au moment de la planification et de la
/// copie (planifier_fichier et analyser relisent l'état réel).
fn reserver_premier_niveau(
    ctx: &Ctx,
    dest: &Path,
    elements: &mut [Element],
    a_renommer: &mut Vec<usize>,
) -> Result<(), String> {
    let cfg = &ctx.cfg;
    if cfg.conflit == "renommer" {
        for (i, el) in elements.iter().enumerate() {
            if !a_renommer.contains(&i) && fs::symlink_metadata(&el.dst).is_ok() {
                a_renommer.push(i);
            }
        }
    }
    let renommer_auto = cfg.conflit == "renommer"
        || (cfg.conflit == "intelligent" && cfg.conflit_different == "renommer");
    for (i, el) in elements.iter().enumerate() {
        if a_renommer.contains(&i) {
            continue;
        }
        if let Err(message) =
            reserver_destination(&ctx.destinations, &el.dst, !el.dossier && !el.lien)
        {
            if renommer_auto {
                a_renommer.push(i);
            } else {
                return Err(message);
            }
        }
    }
    for i in std::mem::take(a_renommer) {
        let el = &mut elements[i];
        let nom = el
            .dst
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        el.dst = nom_libre_partage(
            dest,
            &nom,
            el.dossier,
            !el.dossier && !el.lien,
            &ctx.destinations,
        );
        if cfg.simulation {
            // Lot D1 : la copie aboutira à ce nom renommé — l'action émise
            // sera « renommer » (CA2).
            ctx.simule_renomes.lock().unwrap().insert(el.dst.clone());
        }
    }
    Ok(())
}

struct EntreeListe {
    src: PathBuf,
    dst: PathBuf,
    taille: u64,
}

// ------------------------------------------------- fichiers de lignes --
//
// --liste et --attendu acceptent deux formats, détectés d'après la première
// ligne non vide du fichier (voir detecter_format) : JSON Lines (une ligne =
// un objet JSON plat à valeurs chaînes) ou ancien format TAB. Un mélange des
// deux formats dans un même fichier est refusé : chaque ligne est parsée
// selon le format détecté et toute ligne non conforme est une erreur
// explicite, jamais silencieuse ; il n'y a pas de repli TAB sur un parsing
// JSON échoué.

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormatLignes {
    Json,
    Tab,
    /// Première ligne non vide en « [ » : un tableau JSON n'est pas une
    /// ligne valide ici ; le fichier est refusé avec un message exact.
    Tableau,
}

/// Détecte le format d'un fichier de lignes d'après sa première ligne non
/// vide (espaces initiaux ignorés) ; renvoie aussi son numéro (base 1).
/// None si le fichier est vide.
///
/// Critère strict : une ligne JSON Lines d'objet commence par « { » suivi,
/// après les espaces, d'un guillemet (clé) ou de « } » (objet vide) ; une
/// ligne commençant par « [ » est un tableau JSON, refusé avec un message
/// exact ; tout le reste est de l'ancien format TAB. Une ligne TAB dont le
/// chemin commence par « { » suivi d'autre chose (ex. « {dir}/f.txt »)
/// reste ainsi traitée en TAB. Limite assumée et documentée : une ligne TAB
/// dont le chemin commence par « {" » est détectée JSON, puis refusée avec
/// une erreur explicite localisée (jamais de repli silencieux).
fn detecter_format(contenu: &str) -> Option<(FormatLignes, usize)> {
    for (index, ligne) in contenu.lines().enumerate() {
        let l = ligne.trim_start();
        if l.is_empty() {
            continue;
        }
        let format = match l.strip_prefix('{') {
            Some(reste) => {
                let reste = reste.trim_start();
                if reste.is_empty() || reste.starts_with('"') || reste.starts_with('}') {
                    FormatLignes::Json
                } else {
                    FormatLignes::Tab
                }
            }
            None if l.starts_with('[') => FormatLignes::Tableau,
            None => FormatLignes::Tab,
        };
        return Some((format, index + 1));
    }
    // Fichier non vide sans aucune ligne non vide : comportement historique
    // TAB (--liste y refuse la ligne vide, --attendu l'ignore).
    contenu.lines().next().map(|_| (FormatLignes::Tab, 1))
}

/// Extrait les champs d'une ligne JSON Lines selon les clés attendues.
/// Refuse les clés manquantes ou inattendues et les valeurs vides.
fn champs_json(
    ligne: &str,
    numero: usize,
    chemin: &Path,
    cles: &[&str],
) -> Result<Vec<String>, String> {
    let paires = json::objet_plat(ligne).map_err(|e| {
        format!(
            "Ligne {} invalide dans {} : {}",
            numero,
            chemin.display(),
            e
        )
    })?;
    let mut champs = Vec::with_capacity(cles.len());
    for cle in cles {
        match paires.iter().find(|(k, _)| k == cle) {
            Some((_, v)) if v.is_empty() => {
                return Err(format!(
                    "Ligne {} invalide dans {} : valeur vide pour la clé « {} »",
                    numero,
                    chemin.display(),
                    cle
                ))
            }
            Some((_, v)) => champs.push(v.clone()),
            None => {
                return Err(format!(
                    "Ligne {} invalide dans {} : clé « {} » manquante (clés attendues : {})",
                    numero,
                    chemin.display(),
                    cle,
                    cles.join(", ")
                ))
            }
        }
    }
    if paires.len() != cles.len() {
        let inattendues: Vec<&str> = paires
            .iter()
            .map(|(k, _)| k.as_str())
            .filter(|k| !cles.contains(k))
            .collect();
        return Err(format!(
            "Ligne {} invalide dans {} : clé(s) inattendue(s) : {}",
            numero,
            chemin.display(),
            inattendues.join(", ")
        ));
    }
    Ok(champs)
}

/// Avertissement journalisé dans les remarques quand l'ancien format TAB
/// est détecté (rétrocompatibilité).
fn avertissement_tab(chemin: &Path, option: &str) -> String {
    format!(
        "Format TAB détecté dans {} ({}) : ce format ancien est ambigu pour les chemins contenant tabulations ou sauts de ligne ; préférez JSON Lines (une ligne = un objet JSON).",
        chemin.display(),
        option
    )
}

/// Lit --liste : paires source -> destination, en JSON Lines ou en ancien
/// format TAB. Renvoie les entrées validées et, si le format TAB a été
/// détecté, l'avertissement à journaliser dans les remarques.
///
/// Le parsing (JSON Lines ou TAB) produit d'abord des champs ; les
/// validations (source lisible et fichier, source != destination, doublons)
/// sont ensuite appliquées une seule fois, identiques pour les deux formats.
fn lire_liste(chemin: &Path) -> Result<(Vec<EntreeListe>, Option<String>), String> {
    let contenu = fs::read_to_string(chemin)
        .map_err(|e| format!("Liste illisible {} : {}", chemin.display(), message_io(&e)))?;
    // Un BOM UTF-8 en tête de fichier n'en fait pas partie.
    let contenu = contenu.strip_prefix('\u{feff}').unwrap_or(&contenu);
    let mut entrees = Vec::new();
    let mut sources = HashSet::new();
    let mut destinations = HashSet::new();
    let mut tab = false;
    if let Some((format, premiere)) = detecter_format(contenu) {
        if format == FormatLignes::Tableau {
            return Err(format!(
                "Ligne {} invalide dans {} : un objet JSON est attendu par ligne, pas un tableau JSON",
                premiere,
                chemin.display()
            ));
        }
        for (index, ligne) in contenu.lines().enumerate() {
            let numero = index + 1;
            let champs: Vec<String> = match format {
                FormatLignes::Json => {
                    if ligne.trim().is_empty() {
                        continue; // ligne vide ignorée en JSON Lines
                    }
                    champs_json(ligne, numero, chemin, &["src", "dst"])?
                }
                FormatLignes::Tab => {
                    tab = true;
                    let champs: Vec<&str> = ligne.split('\t').collect();
                    if champs.len() != 2 || champs.iter().any(|c| c.is_empty()) {
                        return Err(format!("Ligne {} invalide dans {} : une paire source<TAB>destination est attendue", numero, chemin.display()));
                    }
                    champs.iter().map(|c| c.to_string()).collect()
                }
                // Déjà refusé avant la boucle ; garde-fou sans panic.
                FormatLignes::Tableau => {
                    return Err(format!(
                        "Ligne {} invalide dans {} : un objet JSON est attendu par ligne, pas un tableau JSON",
                        numero,
                        chemin.display()
                    ))
                }
            };
            let src = std::path::absolute(&champs[0]).unwrap_or_else(|_| PathBuf::from(&champs[0]));
            let dst = std::path::absolute(&champs[1]).unwrap_or_else(|_| PathBuf::from(&champs[1]));
            let meta = fs::metadata(&src).map_err(|e| {
                format!(
                    "Ligne {} : source illisible {} : {}",
                    numero,
                    src.display(),
                    message_io(&e)
                )
            })?;
            if !meta.is_file() {
                return Err(format!(
                    "Ligne {} : la source {} n'est pas un fichier",
                    numero,
                    src.display()
                ));
            }
            if let Ok(md) = fs::metadata(&dst) {
                if meta.dev() == md.dev() && meta.ino() == md.ino() {
                    return Err(format!(
                        "Ligne {} : source et destination identiques : {}",
                        numero,
                        src.display()
                    ));
                }
                if md.is_dir() {
                    return Err(format!(
                        "Ligne {} : la destination {} est un dossier",
                        numero,
                        dst.display()
                    ));
                }
            }
            let cle_source = cle_chemin(&src);
            let cle_destination = cle_chemin(&dst);
            let cle_temporaire = cle_chemin(&temporaire(&dst));
            if destinations.contains(&cle_destination) || destinations.contains(&cle_temporaire) {
                return Err(format!(
                    "Ligne {} : destination ou temporaire dupliqué : {}",
                    numero,
                    dst.display()
                ));
            }
            destinations.insert(cle_destination);
            destinations.insert(cle_temporaire);
            sources.insert(cle_source);
            entrees.push(EntreeListe {
                src,
                dst,
                taille: meta.len(),
            });
        }
    }
    if let Some(chemin) = sources.intersection(&destinations).next() {
        return Err(format!(
            "Une source est aussi une destination ou un temporaire d'une autre ligne : {}",
            chemin.display()
        ));
    }
    let avertissement = tab.then(|| avertissement_tab(chemin, "--liste"));
    Ok((entrees, avertissement))
}

/// Empreintes attendues lues dans --attendu : chemin -> (algo, empreinte).
type Attendus = HashMap<PathBuf, (Algo, String)>;

/// Lit --attendu : empreintes attendues (algo, hash, chemin), en JSON Lines
/// ou en ancien format TAB. Une ligne invalide, un algorithme inconnu ou une
/// empreinte vide sont des erreurs explicites (l'ancien format TAB les
/// ignorait silencieusement). Renvoie la table des empreintes et, si le
/// format TAB a été détecté, l'avertissement à journaliser.
fn lire_attendu(chemin: &Path) -> Result<(Attendus, Option<String>), String> {
    let contenu = fs::read_to_string(chemin).map_err(|e| {
        format!(
            "Attendu illisible {} : {}",
            chemin.display(),
            message_io(&e)
        )
    })?;
    // Un BOM UTF-8 en tête de fichier n'en fait pas partie.
    let contenu = contenu.strip_prefix('\u{feff}').unwrap_or(&contenu);
    let mut attendus: Attendus = HashMap::new();
    let mut tab = false;
    if let Some((format, premiere)) = detecter_format(contenu) {
        if format == FormatLignes::Tableau {
            return Err(format!(
                "Ligne {} invalide dans {} : un objet JSON est attendu par ligne, pas un tableau JSON",
                premiere,
                chemin.display()
            ));
        }
        for (index, ligne) in contenu.lines().enumerate() {
            let numero = index + 1;
            let champs: Vec<String> = match format {
                FormatLignes::Json => {
                    if ligne.trim().is_empty() {
                        continue; // ligne vide ignorée en JSON Lines
                    }
                    champs_json(ligne, numero, chemin, &["algo", "hash", "chemin"])?
                }
                FormatLignes::Tab => {
                    // Comme avant : une ligne vide ou blanche est ignorée.
                    if ligne.trim().is_empty() {
                        continue;
                    }
                    tab = true;
                    // Comme avant : le chemin (3e champ) garde la fin de
                    // ligne, tabulations comprises (splitn et non split).
                    let champs: Vec<&str> = ligne.splitn(3, '\t').collect();
                    if champs.len() != 3 {
                        return Err(format!("Ligne {} invalide dans {} : un triplet algo<TAB>empreinte<TAB>chemin est attendu", numero, chemin.display()));
                    }
                    champs.iter().map(|c| c.to_string()).collect()
                }
                // Déjà refusé avant la boucle ; garde-fou sans panic.
                FormatLignes::Tableau => {
                    return Err(format!(
                        "Ligne {} invalide dans {} : un objet JSON est attendu par ligne, pas un tableau JSON",
                        numero,
                        chemin.display()
                    ))
                }
            };
            // Validation commune aux deux formats.
            let algo = Algo::depuis(&champs[0]).ok_or_else(|| {
                format!(
                    "Ligne {} invalide dans {} : algorithme inconnu « {} » (b2 ou sha256 attendus)",
                    numero,
                    chemin.display(),
                    champs[0]
                )
            })?;
            if champs[1].is_empty() {
                return Err(format!(
                    "Ligne {} invalide dans {} : empreinte vide",
                    numero,
                    chemin.display()
                ));
            }
            if champs[2].is_empty() {
                return Err(format!(
                    "Ligne {} invalide dans {} : chemin vide",
                    numero,
                    chemin.display()
                ));
            }
            attendus.insert(PathBuf::from(&champs[2]), (algo, champs[1].clone()));
        }
    }
    let avertissement = tab.then(|| avertissement_tab(chemin, "--attendu"));
    Ok((attendus, avertissement))
}

impl Ctx {
    fn algo(&self) -> Algo {
        if self.algo.load(Relaxed) == 1 {
            Algo::Sha256
        } else {
            Algo::B2
        }
    }

    fn exclu(&self, nom: &str) -> bool {
        self.cfg
            .exclusions
            .iter()
            .any(|m| correspond(m.as_bytes(), nom.as_bytes()))
    }

    /// Réessaie après une coupure réseau ou un téléphone débranché, tant que
    /// le délai maximum n'est pas dépassé.
    fn avec_reprise<T>(
        &self,
        chemins: &[&Path],
        mut f: impl FnMut() -> Result<T, Erreur>,
    ) -> Result<T, String> {
        loop {
            match f() {
                Ok(v) => return Ok(v),
                Err(Erreur::Annule) => return Err("annulé".into()),
                Err(Erreur::Io(e)) => {
                    if !(self.reseau && transitoire(&e)) {
                        return Err(message_io(&e));
                    }
                    let debut = Instant::now();
                    self.etat.attente_depuis.store(maintenant(), SeqCst);
                    self.etat.emettre(
                        Obj::new()
                            .s("t", "attente_reseau")
                            .s("erreur", &e.to_string())
                            .s("chemin", &chemins[0].to_string_lossy())
                            .fin(),
                    );
                    loop {
                        thread::sleep(Duration::from_secs(2));
                        if self.etat.annule() {
                            self.etat.attente_depuis.store(0, SeqCst);
                            return Err("annulé".into());
                        }
                        if debut.elapsed().as_secs() > self.cfg.attente_max {
                            self.etat.attente_depuis.store(0, SeqCst);
                            return Err(format!("connexion perdue ({})", message_io(&e)));
                        }
                        let accessibles = chemins
                            .iter()
                            .all(|p| p.parent().is_none_or(|d| fs::metadata(d).is_ok()));
                        if accessibles {
                            break;
                        }
                    }
                    self.etat.attente_depuis.store(0, SeqCst);
                }
            }
        }
    }

    fn lire_dans<W: FnMut(&[u8]) -> Result<(), Erreur>>(
        &self,
        entree: &mut File,
        slot: usize,
        verif: bool,
        compte: &mut u64,
        mut ecrire: W,
    ) -> Result<(), Erreur> {
        let e = self.etat;
        let mut buf = vec![0u8; self.cfg.tampon];
        loop {
            if !e.attendre_si_pause() {
                return Err(Erreur::Annule);
            }
            let n = match entree.read(&mut buf) {
                Ok(n) => n,
                Err(x) if x.kind() == io::ErrorKind::Interrupted => continue,
                Err(x) => return Err(x.into()),
            };
            if n == 0 {
                return Ok(());
            }
            ecrire(&buf[..n])?;
            *compte += n as u64;
            e.emplacements[slot].fait.fetch_add(n as u64, Relaxed);
            if verif {
                &e.verif_faits
            } else {
                &e.copie_faits
            }
            .fetch_add(n as u64, Relaxed);
            e.limiter(n as u64);
        }
    }

    fn occuper(&self, slot: usize, nom: &Path, taille: u64) {
        let n = nom
            .file_name()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_default();
        *self.etat.emplacements[slot].fichier.lock().unwrap() = Some((n, taille));
        self.etat.emplacements[slot].fait.store(0, Relaxed);
    }

    fn liberer(&self, slot: usize) {
        *self.etat.emplacements[slot].fichier.lock().unwrap() = None;
    }

    fn chemin_sauvegarde(&self, dst: &Path) -> PathBuf {
        loop {
            let numero = self.prochain_sauvegarde.fetch_add(1, Relaxed);
            let mut nom = OsString::from(".");
            nom.push(dst.file_name().unwrap_or_default());
            nom.push(format!(
                ".mimicopy-backup-{}-{}-{}",
                std::process::id(),
                self.etat.debut_epoch,
                numero
            ));
            let chemin = dst.with_file_name(nom);
            if fs::symlink_metadata(&chemin).is_err() {
                return chemin;
            }
        }
    }

    fn preparer_remplacement(&self, dst: &Path, direct: bool) -> Result<(), io::Error> {
        let mut sauvegardes = self.sauvegardes.lock().unwrap();
        if sauvegardes.contains_key(dst) {
            return Ok(());
        }
        let meta = match fs::symlink_metadata(dst) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // None : le fichier à cette destination est créé par cette opération.
                sauvegardes.insert(dst.to_path_buf(), None);
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        if meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("La destination {} est un dossier", dst.display()),
            ));
        }
        let sauvegarde = self.chemin_sauvegarde(dst);
        if self.cfg.simulation {
            // Lot D1 : AUCUN acte (ni rename ni hard_link) — la sauvegarde
            // .mimicopy-backup-* n'est pas créée. Tous les contrôles
            // ci-dessus (destination absente, dossier, métadonnées) sont
            // identiques au réel : les mêmes erreurs sont renvoyées. On
            // enregistre seulement ce que le réel aurait fait, pour que
            // restaurer_sauvegarde/finaliser_sauvegardes suivent le même
            // déroulé logique.
            sauvegardes.insert(dst.to_path_buf(), Some(sauvegarde));
            return Ok(());
        }
        if direct {
            // En écriture directe, un lien physique pointerait vers l'inode tronqué.
            fs::rename(dst, &sauvegarde)?;
        } else if fs::hard_link(dst, &sauvegarde).is_err() {
            // Certains systèmes de fichiers ne gèrent pas les liens physiques.
            fs::rename(dst, &sauvegarde)?;
        }
        sauvegardes.insert(dst.to_path_buf(), Some(sauvegarde));
        Ok(())
    }

    fn restaurer_sauvegarde(&self, dst: &Path) {
        let sauvegarde = self.sauvegardes.lock().unwrap().get(dst).cloned();
        let Some(sauvegarde) = sauvegarde else {
            return;
        };
        if self.cfg.simulation {
            // Lot D1 : rien n'a été écrit ni sauvegardé, il n'y a rien à
            // restaurer — on oublie simplement l'entrée (même déroulé
            // logique que le réel, aucun acte).
            self.sauvegardes.lock().unwrap().remove(dst);
            return;
        }
        match sauvegarde {
            Some(sauvegarde) => {
                let _ = fs::remove_file(dst);
                match fs::rename(&sauvegarde, dst) {
                    Ok(_) => {
                        self.sauvegardes.lock().unwrap().remove(dst);
                    }
                    Err(e) => self.etat.remarque(format!(
                        "Impossible de restaurer {} ; sauvegarde conservée dans {} : {}",
                        dst.display(),
                        sauvegarde.display(),
                        message_io(&e)
                    )),
                }
            }
            None => match fs::remove_file(dst) {
                Ok(_) => {
                    self.sauvegardes.lock().unwrap().remove(dst);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    self.sauvegardes.lock().unwrap().remove(dst);
                }
                Err(e) => self.etat.remarque(format!(
                    "Impossible de supprimer la copie non vérifiée {} : {}",
                    dst.display(),
                    message_io(&e)
                )),
            },
        }
    }

    fn finaliser_sauvegardes(&self) {
        let sauvegardes: Vec<(PathBuf, Option<PathBuf>)> = self
            .sauvegardes
            .lock()
            .unwrap()
            .iter()
            .map(|(dst, sauvegarde)| (dst.clone(), sauvegarde.clone()))
            .collect();
        for (dst, sauvegarde) in sauvegardes {
            let etat_fichier = self
                .etat
                .fichiers
                .lock()
                .unwrap()
                .iter()
                .find(|f| f.dst == dst)
                .map(|f| f.etat);
            // Une copie vérifiée est conservée, même si le nettoyage ou une étape
            // ultérieure échoue ou si l'utilisateur annule ensuite.
            let succes = matches!(
                etat_fichier,
                Some("verifie" | "corrige" | "echec_nettoyage")
            );
            if succes {
                if let Some(sauvegarde) = sauvegarde {
                    if self.cfg.simulation {
                        // Lot D1 : la sauvegarde n'a jamais été créée, rien
                        // à supprimer — on oublie l'entrée.
                        self.sauvegardes.lock().unwrap().remove(&dst);
                        continue;
                    }
                    match fs::remove_file(&sauvegarde) {
                        Ok(_) => {
                            self.sauvegardes.lock().unwrap().remove(&dst);
                        }
                        Err(e) => self.etat.remarque(format!(
                            "Sauvegarde non supprimée {} : {}",
                            sauvegarde.display(),
                            message_io(&e)
                        )),
                    }
                } else {
                    self.sauvegardes.lock().unwrap().remove(&dst);
                }
            } else {
                self.restaurer_sauvegarde(&dst);
            }
        }
    }

    /// Émet l'événement « action » d'une opération qui aurait été faite en
    /// mode réel (lot D1, --simulation uniquement). Garde-fou d'exécution :
    /// hors simulation la fonction ne fait RIEN — le flux JSON du mode réel
    /// (parsé par l'application) ne peut donc jamais être pollué par un
    /// événement « action », même si un site d'appel oubliait sa garde.
    /// Champs : « action » (copier, supprimer-source, renommer,
    /// supprimer-miroir, restaurer-backup, supprimer-backup), « source » et
    /// « destination » (null si sans objet), « empreinte » le cas échéant.
    fn emettre_action(
        &self,
        action: &str,
        source: Option<&Path>,
        destination: Option<&Path>,
        empreinte: Option<&str>,
    ) {
        if !self.cfg.simulation {
            return;
        }
        let src = source.map(|p| p.to_string_lossy().into_owned());
        let dst = destination.map(|p| p.to_string_lossy().into_owned());
        let h = empreinte.map(str::to_string);
        self.etat.emettre(
            Obj::new()
                .s("t", "action")
                .s("action", action)
                .opt_s("source", &src)
                .opt_s("destination", &dst)
                .opt_s("empreinte", &h)
                .fin(),
        );
    }

    /// Type d'action émis pour une copie simulée aboutissant à `dst` :
    /// « renommer » si la destination est issue de la politique de conflit
    /// « renommer », « copier » sinon (lot D1, CA2).
    fn action_copie_simulee(&self, dst: &Path) -> &'static str {
        if self.simule_renomes.lock().unwrap().contains(dst) {
            "renommer"
        } else {
            "copier"
        }
    }

    /// Mode --simulation : miroir en lecture de `copier` — mêmes contrôles,
    /// mêmes erreurs, mêmes messages, AUCUNE écriture. L'empreinte est
    /// calculée sur la source (ce que la copie contiendrait), enregistrée
    /// dans le registre simulé pour que la phase de vérification aboutisse
    /// comme en réel (CA3), et l'événement « action » est émis (CA2).
    fn copier_simule(
        &self,
        slot: usize,
        src: &Path,
        dst: &Path,
        compte: &mut u64,
    ) -> Result<String, Erreur> {
        // Mêmes premières étapes que le réel : ouverture et métadonnées de
        // la source (mêmes erreurs si absente ou illisible).
        let mut entree = File::open(src)?;
        entree.metadata()?;
        if self.direct {
            // Même ordre que le réel : la sauvegarde est préparée AVANT
            // l'écriture (contrôles identiques, aucun acte — voir
            // preparer_remplacement).
            self.preparer_remplacement(dst, true)?;
        }
        // Miroir de l'échec d'ouverture de la cible : le réel échouerait ici,
        // avant toute lecture (ancêtre non dossier, ancêtre illisible).
        let cible = if self.direct {
            dst.to_path_buf()
        } else {
            temporaire(dst)
        };
        if let Some(e) = ancetre_bloquant(&cible) {
            return Err(Erreur::Io(e));
        }
        // Lecture complète de la source, empreinte au passage : les
        // compteurs, la pause, la limite de débit et les erreurs de lecture
        // se comportent comme en réel.
        let mut h = self.algo().nouveau();
        self.lire_dans(&mut entree, slot, false, compte, |b| {
            h.maj(b);
            Ok(())
        })?;
        if !self.direct {
            // Même ordre que le réel : la sauvegarde est préparée APRÈS
            // l'écriture (contrôles identiques, aucun acte).
            self.preparer_remplacement(dst, false)?;
        }
        let hex = h.hex();
        // « Installation » simulée : registre + événement action, aucun acte.
        self.simule_empreintes
            .lock()
            .unwrap()
            .insert(dst.to_path_buf(), hex.clone());
        let action = self.action_copie_simulee(dst);
        self.emettre_action(action, Some(src), Some(dst), Some(&hex));
        Ok(hex)
    }

    /// Copie un fichier en calculant l'empreinte de la source au passage.
    pub fn copier(
        &self,
        slot: usize,
        src: &Path,
        dst: &Path,
        taille: u64,
    ) -> Result<String, String> {
        self.occuper(slot, src, taille);
        let r = self.avec_reprise(&[src, dst], || {
            self.etat.emplacements[slot].fait.store(0, Relaxed);
            let mut compte = 0u64;
            if self.cfg.simulation {
                // Lot D1 : miroir en lecture, aucune écriture (voir
                // copier_simule). Les compteurs d'octets sont défaits en
                // cas d'erreur, comme dans le chemin réel ci-dessous.
                let r = self.copier_simule(slot, src, dst, &mut compte);
                if r.is_err() {
                    self.etat.copie_faits.fetch_sub(compte, Relaxed);
                }
                return r;
            }
            let cible = if self.direct {
                dst.to_path_buf()
            } else {
                temporaire(dst)
            };
            let destination_existait = fs::symlink_metadata(dst).is_ok();
            let mut cible_ouverte = false;
            let r = (|| -> Result<String, Erreur> {
                #[cfg(debug_assertions)]
                if std::env::var("CS_TEST_ECHEC_REPRISE").is_ok()
                    && self.sauvegardes.lock().unwrap().contains_key(dst)
                {
                    return Err(Erreur::Io(io::Error::other(
                        "échec injecté avant la reprise",
                    )));
                }
                let mut entree = File::open(src)?;
                let meta = entree.metadata()?;
                if self.direct {
                    self.preparer_remplacement(dst, true)?;
                }
                let mut sortie = OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&cible)?;
                cible_ouverte = true;
                let mut h = self.algo().nouveau();
                self.lire_dans(&mut entree, slot, false, &mut compte, |b| {
                    h.maj(b);
                    sortie.write_all(b).map_err(Erreur::Io)
                })?;
                sortie.flush()?;
                drop(sortie);
                if !self.direct {
                    if let (Ok(a), Ok(m)) = (meta.accessed(), meta.modified()) {
                        if let Ok(f) = File::options().write(true).open(&cible) {
                            let _ = f.set_times(FileTimes::new().set_accessed(a).set_modified(m));
                        }
                    }
                    if self.dest.posix {
                        let _ = fs::set_permissions(&cible, meta.permissions());
                    }
                    self.preparer_remplacement(dst, false)?;
                    fs::rename(&cible, dst)?;
                }
                Ok(h.hex())
            })();
            if r.is_err() {
                self.etat.copie_faits.fetch_sub(compte, Relaxed);
                if cible_ouverte && !(self.direct && destination_existait) {
                    let _ = fs::remove_file(&cible);
                }
                self.restaurer_sauvegarde(dst);
            }
            r
        });
        self.liberer(slot);
        r
    }

    /// Relit un fichier et renvoie son empreinte.
    pub fn relire(&self, slot: usize, p: &Path, taille: u64) -> Result<String, String> {
        if self.cfg.simulation {
            // Lot D1 : si le fichier a été « écrit » par cette opération, sa
            // content simulé est dans le registre (la vérification aboutit
            // comme en réel, CA3) ; sinon on lit le fichier réel, inchangé
            // par la simulation.
            if let Some(h) = self.simule_empreintes.lock().unwrap().get(p) {
                return Ok(h.clone());
            }
        }
        self.occuper(slot, p, taille);
        let r = self.avec_reprise(&[p], || {
            self.etat.emplacements[slot].fait.store(0, Relaxed);
            let mut compte = 0u64;
            let r = (|| -> Result<String, Erreur> {
                let mut f = File::open(p)?;
                if self.strict {
                    systeme::oublier_cache(&f);
                }
                let mut h = self.algo().nouveau();
                self.lire_dans(&mut f, slot, true, &mut compte, |b| {
                    h.maj(b);
                    Ok(())
                })?;
                Ok(h.hex())
            })();
            if r.is_err() {
                self.etat.verif_faits.fetch_sub(compte, Relaxed);
            }
            r
        });
        self.liberer(slot);
        r
    }

    fn synchroniser(&self) {
        // Lot D1 : en simulation rien n'a été écrit, il n'y a rien à
        // synchroniser — et l'invariant « zéro effet de bord » est ainsi
        // total (syncfs purgerait les pages sales de tout le système de
        // fichiers, y compris celles d'autres processus).
        if self.cfg.simulation {
            return;
        }
        if !self.direct {
            let e = self.etat;
            let ancienne = *e.phase.lock().unwrap();
            e.phase("ecriture");
            systeme::synchroniser(&self.cfg.dest);
            e.phase(ancienne);
        }
    }
}

// ------------------------------------------------------------------ analyse --

impl Ctx {
    fn empreinte_fichier(&self, slot: usize, p: &Path) -> Result<String, Erreur> {
        let mut f = File::open(p)?;
        let mut h = self.algo().nouveau();
        let mut buf = vec![0u8; self.cfg.tampon];
        loop {
            if !self.etat.attendre_si_pause() {
                return Err(Erreur::Annule);
            }
            let n = f.read(&mut buf)?;
            if n == 0 {
                return Ok(h.hex());
            }
            h.maj(&buf[..n]);
            self.etat.emplacements[slot]
                .fait
                .fetch_add(n as u64, Relaxed);
        }
    }

    /// Un fichier existe déjà (ou un reste de copie interrompue). On compare
    /// pour savoir s'il est identique, interrompu, abîmé ou vraiment différent.
    /// Renvoie None si rien n'est à copier, sinon le résultat de la copie.
    fn analyser(
        &self,
        slot: usize,
        i: usize,
        src: &Path,
        dst: &Path,
        taille: u64,
    ) -> Option<Result<String, String>> {
        let e = self.etat;
        let tmp = temporaire(dst);
        // Les métadonnées de la découverte servent à toute l'analyse : si le
        // fichier devient illisible ensuite, sa lecture échoue et le dit.
        let (candidat, est_tmp, mc) = match (fs::metadata(dst), fs::metadata(&tmp)) {
            (Ok(m), _) if m.is_file() => (dst.to_path_buf(), false, m),
            (_, Ok(m)) if m.is_file() => (tmp.clone(), true, m),
            _ => return Some(self.copier(slot, src, dst, taille)),
        };
        // Test uniquement (version de débogage) : le fichier présent disparaît
        // juste après sa découverte.
        #[cfg(debug_assertions)]
        if let Ok(nom) = std::env::var("CS_TEST_DISPARITION") {
            if !self.cfg.simulation && candidat.file_name().is_some_and(|n| n == nom.as_str()) {
                let _ = fs::remove_file(&candidat);
            }
        }
        let lc = mc.len();
        self.occuper(slot, src, taille + lc);
        let marquer = |etat: &'static str, msg: String, h: Option<String>| {
            let mut v = e.fichiers.lock().unwrap();
            v[i].etat = etat;
            v[i].message = msg;
            v[i].h_src = h.clone();
            v[i].h_dst = h;
        };
        let pareil_date = (mtime(src) - mc.mtime()).abs() <= 2;

        // Contenu du fichier présent, puis début de la source de même longueur.
        let resultat = (|| -> Result<Option<(Empreinte2, u64)>, Erreur> {
            if lc > taille {
                return Ok(None);
            }
            let hd = self.empreinte_fichier(slot, &candidat)?;
            let mut entree = File::open(src)?;
            let mut h = self.algo().nouveau();
            let mut reste = lc;
            let mut buf = vec![0u8; self.cfg.tampon];
            while reste > 0 {
                if !e.attendre_si_pause() {
                    return Err(Erreur::Annule);
                }
                let n = entree.read(&mut buf[..(reste.min(self.cfg.tampon as u64) as usize)])?;
                if n == 0 {
                    break;
                }
                h.maj(&buf[..n]);
                reste -= n as u64;
                e.copie_faits.fetch_add(n as u64, Relaxed);
                e.emplacements[slot].fait.fetch_add(n as u64, Relaxed);
            }
            let compte = lc - reste;
            if h.clone().hex() == hd {
                Ok(Some((Empreinte2(h), compte)))
            } else {
                e.copie_faits.fetch_sub(compte, Relaxed);
                Ok(None)
            }
        })();
        let resultat = match resultat {
            Ok(r) => r,
            Err(Erreur::Annule) => {
                self.liberer(slot);
                return Some(Err("annulé".into()));
            }
            Err(Erreur::Io(x)) => {
                self.liberer(slot);
                return Some(Err(message_io(&x)));
            }
        };
        self.liberer(slot);

        // Un fichier final plus court n'est pas une copie temporaire : on applique
        // la politique de conflit au lieu de le modifier par ajout sur place.
        let resultat = match resultat {
            Some((h, deja)) if lc == taille || est_tmp => Some((h, deja)),
            _ => None,
        };
        match resultat {
            // Identique : rien à copier, la comparaison vaut vérification.
            Some((h, _)) if lc == taille => {
                let hex = h.0.hex();
                if est_tmp {
                    if let Err(x) = self.preparer_remplacement(dst, false) {
                        return Some(Err(message_io(&x)));
                    }
                    if self.cfg.simulation {
                        // Lot D1 : le temporaire préexistant serait installé
                        // sous le nom final (rename) — AUCUN acte ; on
                        // enregistre l'empreinte pour la vérification et on
                        // émet l'action (CA2).
                        self.simule_empreintes
                            .lock()
                            .unwrap()
                            .insert(dst.to_path_buf(), hex.clone());
                        let action = self.action_copie_simulee(dst);
                        self.emettre_action(action, Some(src), Some(dst), Some(&hex));
                    } else if fs::rename(&tmp, dst).is_err() {
                        self.restaurer_sauvegarde(dst);
                        return Some(self.copier(slot, src, dst, taille));
                    }
                }
                marquer(
                    "verifie",
                    "déjà identique : rien à recopier".into(),
                    Some(hex),
                );
                e.verif_faits.fetch_add(taille, Relaxed);
                e.fichiers_copies.fetch_add(1, Relaxed);
                e.fichiers_verifies.fetch_add(1, Relaxed);
                e.evenement_fichier(i);
                None
            }
            // Copie interrompue : seuls les temporaires arrivent jusqu'ici.
            Some((h, deja)) => {
                {
                    let mut v = e.fichiers.lock().unwrap();
                    v[i].message = format!("copie interrompue reprise à {} octets", deja);
                }
                Some(self.reprendre(slot, src, dst, &candidat, est_tmp, deja, taille, h.0))
            }
            // Même taille, même date, contenu différent : une copie abîmée.
            None if pareil_date && lc == taille => {
                e.fichiers.lock().unwrap()[i].message = "copie abîmée remplacée".into();
                Some(self.copier(slot, src, dst, taille))
            }
            // Reste d'une copie interrompue qui ne correspond pas : on le jette.
            None if est_tmp => {
                // Lot D1 : en simulation le temporaire n'est PAS supprimé
                // (aucun acte) ; ce nettoyage interne n'émet pas d'événement
                // « action » (types prévus par le plan, documenté au rapport).
                if !self.cfg.simulation {
                    let _ = fs::remove_file(&tmp);
                }
                Some(self.copier(slot, src, dst, taille))
            }
            // Un autre fichier qui porte le même nom : politique choisie.
            None => {
                let garder = match self.cfg.conflit_different.as_str() {
                    "ecraser" => false,
                    "renommer" => {
                        let nom = dst
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        let nouveau = nom_libre_partage(
                            dst.parent().unwrap_or(Path::new("/")),
                            &nom,
                            false,
                            true,
                            &self.destinations,
                        );
                        if self.cfg.simulation {
                            // Lot D1 : la copie aboutira à un nom renommé —
                            // l'action émise sera « renommer » (CA2).
                            self.simule_renomes.lock().unwrap().insert(nouveau.clone());
                        }
                        {
                            let mut v = e.fichiers.lock().unwrap();
                            v[i].dst = nouveau.clone();
                            v[i].message = "fichier différent déjà présent : copie renommée".into();
                        }
                        return Some(self.copier(slot, src, &nouveau, taille));
                    }
                    "recent" => mtime(src) <= mc.mtime() + 2,
                    _ => true,
                };
                if garder {
                    marquer(
                        "garde",
                        "fichier différent déjà présent, laissé tel quel".into(),
                        None,
                    );
                    e.total.fetch_sub(taille, Relaxed);
                    e.fichiers_total.fetch_sub(1, Relaxed);
                    e.sautes.fetch_add(1, Relaxed);
                    e.evenement_fichier(i);
                    None
                } else {
                    e.fichiers.lock().unwrap()[i].message = "fichier différent remplacé".into();
                    Some(self.copier(slot, src, dst, taille))
                }
            }
        }
    }

    /// Ajoute la fin de la source au fichier interrompu, en continuant
    /// l'empreinte déjà calculée sur le début.
    #[allow(clippy::too_many_arguments)]
    fn reprendre(
        &self,
        slot: usize,
        src: &Path,
        dst: &Path,
        partiel: &Path,
        est_tmp: bool,
        deja: u64,
        taille: u64,
        mut h: crate::empreinte::Empreinte,
    ) -> Result<String, String> {
        use std::io::{Seek, SeekFrom};
        self.occuper(slot, src, taille);
        self.etat.emplacements[slot].fait.store(deja, Relaxed);
        let mut compte = 0u64;
        let r = (|| -> Result<String, Erreur> {
            let mut entree = File::open(src)?;
            let meta = entree.metadata()?;
            entree.seek(SeekFrom::Start(deja))?;
            if self.cfg.simulation {
                // Lot D1 : reprise simulée — on continue l'empreinte sur la
                // fin de la source SANS rien écrire (pas d'append, pas de
                // rename) ; le fichier « repris » est enregistré dans le
                // registre pour la vérification (CA3) et l'action est émise.
                self.lire_dans(&mut entree, slot, false, &mut compte, |b| {
                    h.maj(b);
                    Ok(())
                })?;
                if est_tmp {
                    // Contrôles identiques au réel, aucun acte.
                    self.preparer_remplacement(dst, false)?;
                }
                let hex = h.hex();
                self.simule_empreintes
                    .lock()
                    .unwrap()
                    .insert(dst.to_path_buf(), hex.clone());
                let action = self.action_copie_simulee(dst);
                self.emettre_action(action, Some(src), Some(dst), Some(&hex));
                return Ok(hex);
            }
            let mut sortie = OpenOptions::new().append(true).open(partiel)?;
            self.lire_dans(&mut entree, slot, false, &mut compte, |b| {
                h.maj(b);
                sortie.write_all(b).map_err(Erreur::Io)
            })?;
            sortie.flush()?;
            drop(sortie);
            if let (Ok(a), Ok(m)) = (meta.accessed(), meta.modified()) {
                if let Ok(f) = File::options().write(true).open(partiel) {
                    let _ = f.set_times(FileTimes::new().set_accessed(a).set_modified(m));
                }
            }
            if self.dest.posix {
                let _ = fs::set_permissions(partiel, meta.permissions());
            }
            if est_tmp {
                self.preparer_remplacement(dst, false)?;
                fs::rename(partiel, dst)?;
            }
            Ok(h.hex())
        })();
        self.liberer(slot);
        match r {
            Ok(x) => Ok(x),
            Err(Erreur::Annule) => {
                self.etat.copie_faits.fetch_sub(compte + deja, Relaxed);
                self.restaurer_sauvegarde(dst);
                Err("annulé".into())
            }
            Err(Erreur::Io(x)) => {
                // La reprise a échoué : on refait une copie complète.
                self.etat.copie_faits.fetch_sub(compte + deja, Relaxed);
                let _ = x;
                self.restaurer_sauvegarde(dst);
                self.copier(slot, src, dst, taille)
            }
        }
    }
}

struct Empreinte2(crate::empreinte::Empreinte);

// ------------------------------------------------------------ planification --

struct Element {
    src: PathBuf,
    dst: PathBuf,
    dossier: bool,
    lien: bool,
}

struct Plan {
    liens: Vec<(PathBuf, PathBuf)>,
    dossiers: Vec<(PathBuf, PathBuf)>,
    incomplets: Vec<PathBuf>,
}

fn mtime(p: &Path) -> i64 {
    fs::metadata(p).map(|m| m.mtime()).unwrap_or(0)
}

impl Ctx {
    fn planifier_fichier(
        &self,
        src: &Path,
        dst: &Path,
        taille: u64,
        tx: &std::sync::mpsc::Sender<usize>,
        mut deja_reserve: bool,
    ) {
        let e = self.etat;
        let meta_source = fs::metadata(src).ok();
        let mut dst = dst.to_path_buf();
        let mut msg = String::new();
        let intelligent = self.cfg.conflit == "intelligent";
        let mut analyse = intelligent
            && fs::metadata(temporaire(&dst))
                .map(|m| m.is_file())
                .unwrap_or(false);
        if let Ok(md) = fs::symlink_metadata(&dst) {
            if let Ok(ms) = fs::metadata(src) {
                if ms.dev() == md.dev() && ms.ino() == md.ino() {
                    e.remarque(format!(
                        "Source et destination identiques : {}",
                        src.display()
                    ));
                    return;
                }
            }
            if md.is_dir() {
                e.erreur_planification(format!("Un dossier porte déjà ce nom : {}", dst.display()));
                return;
            }
            match self.cfg.conflit.as_str() {
                "ecraser" => {}
                "intelligent" => analyse = md.is_file(),
                "recent" => {
                    // tolérance de 2 s : les clés FAT arrondissent les dates
                    if mtime(src) <= mtime(&dst) + 2 {
                        e.sautes.fetch_add(1, Relaxed);
                        return;
                    }
                }
                "renommer" => {
                    // Politique documentée : garder les deux, la copie devient
                    // « nom (2) ». Fix séparé (contre-revue) : pour --liste,
                    // les entrées arrivent directement ici sans passe amont de
                    // renommage — le bras `_` avalait « renommer » comme
                    // « ignorer » (saut silencieux). Cohérent avec analyser()
                    // (conflit_different = renommer) : nom_libre_partage
                    // calcule le nom à frais et réserve le nom ET son
                    // temporaire dans self.destinations.
                    let nom = dst
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    dst = nom_libre_partage(
                        dst.parent().unwrap_or(Path::new("/")),
                        &nom,
                        false,
                        true,
                        &self.destinations,
                    );
                    if self.cfg.simulation {
                        // Lot D1 : la copie aboutira à ce nom renommé —
                        // l'action émise sera « renommer » (CA2).
                        self.simule_renomes.lock().unwrap().insert(dst.clone());
                    }
                    // nom_libre_partage a déjà réservé le nouveau nom : ne pas
                    // réserver une seconde fois dans le bloc ci-dessous.
                    deja_reserve = true;
                    msg = format!(
                        "destination déjà présente : copie renommée en {}",
                        dst.display()
                    );
                }
                // « ignorer » : politique validée, saut silencieux compté
                // (comportement inchangé) — bras explicite pour ne pas
                // partager le bras par défaut avec les valeurs qui ne
                // devraient jamais parvenir ici.
                "ignorer" => {
                    e.sautes.fetch_add(1, Relaxed);
                    return;
                }
                // Durcissement (défense en profondeur) : « demander » ne doit
                // JAMAIS atteindre la planification — la question « conflits »
                // est posée en amont dans executer() et sa réponse remplace
                // cfg.conflit. Si cette valeur parvient ici (validation amont
                // contournée, ou conflit apparu en cours d'opération après la
                // passe de détection), échec BRUYANT au lieu du saut
                // silencieux qui dégradait la politique en « ignorer ».
                "demander" => {
                    e.erreur_planification(format!(
                        "Conflit avec la politique « demander » sans question préalable : {}",
                        dst.display()
                    ));
                    return;
                }
                // Toute autre valeur inconnue ne devrait pas non plus parvenir
                // ici (filet de validation d'executer()) : échec bruyant.
                _ => {
                    e.erreur_planification(format!(
                        "Politique de conflit inconnue « {} » : {}",
                        self.cfg.conflit,
                        dst.display()
                    ));
                    return;
                }
            }
        }
        if !deja_reserve {
            if let Err(message) = reserver_destination(&self.destinations, &dst, true) {
                let renommer = self.cfg.conflit == "renommer"
                    || (intelligent && self.cfg.conflit_different == "renommer");
                if renommer {
                    let nom = dst
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    dst = nom_libre_partage(
                        dst.parent().unwrap_or(Path::new("/")),
                        &nom,
                        false,
                        true,
                        &self.destinations,
                    );
                    if self.cfg.simulation {
                        // Lot D1 : action « renommer » pour cette destination.
                        self.simule_renomes.lock().unwrap().insert(dst.clone());
                    }
                    e.remarque(format!(
                        "Destination déjà planifiée : copie renommée en {}",
                        dst.display()
                    ));
                } else {
                    let idx = e.ajouter_fichier(Fichier {
                        src: src.into(),
                        dst,
                        taille,
                        source: meta_source.as_ref().map(MetaSource::depuis),
                        h_src: None,
                        h_dst: None,
                        etat: "echec_copie",
                        analyse: false,
                        message,
                    });
                    e.erreurs.fetch_add(1, Relaxed);
                    e.evenement_fichier(idx);
                    return;
                }
            }
        }
        let idx = e.ajouter_fichier(Fichier {
            src: src.into(),
            dst,
            taille,
            source: meta_source.as_ref().map(MetaSource::depuis),
            h_src: None,
            h_dst: None,
            etat: "prevu",
            analyse,
            message: msg,
        });
        e.total.fetch_add(taille, Relaxed);
        e.fichiers_total.fetch_add(1, Relaxed);
        let _ = tx.send(idx);
    }

    fn parcourir(
        &self,
        src: &Path,
        dst: &Path,
        plan: &mut Plan,
        tx: &std::sync::mpsc::Sender<usize>,
    ) {
        let e = self.etat;
        if e.annule() {
            return;
        }
        // Lot D1 : en simulation, miroir en lecture de create_dir_all (mêmes
        // erreurs détectables sans écrire, aucun dossier créé).
        let creation = if self.cfg.simulation {
            creation_dossier_simulee(dst)
        } else {
            fs::create_dir_all(dst)
        };
        if let Err(x) = creation {
            e.erreur_planification(format!(
                "Impossible de créer le dossier {} : {}",
                dst.display(),
                message_io(&x)
            ));
            plan.incomplets.push(src.into());
            return;
        }
        plan.dossiers.push((src.into(), dst.into()));
        let mut entrees = Vec::new();
        match fs::read_dir(src) {
            Ok(r) => {
                for entree in r {
                    match entree {
                        Ok(entree) => entrees.push(entree),
                        Err(x) => {
                            e.erreur_planification(format!(
                                "Dossier illisible {} : {}",
                                src.display(),
                                message_io(&x)
                            ));
                            plan.incomplets.push(src.into());
                        }
                    }
                }
            }
            Err(x) => {
                e.erreur_planification(format!(
                    "Dossier illisible {} : {}",
                    src.display(),
                    message_io(&x)
                ));
                plan.incomplets.push(src.into());
                return;
            }
        }
        entrees.sort_by_key(|x| x.file_name());
        for ent in entrees {
            if e.annule() {
                return;
            }
            let nom = ent.file_name();
            let nom_s = nom.to_string_lossy();
            if self.exclu(&nom_s) {
                e.exclus.fetch_add(1, Relaxed);
                continue;
            }
            let (s, d) = (ent.path(), dst.join(&nom));
            match fs::symlink_metadata(&s) {
                Ok(m) if m.is_dir() => self.parcourir(&s, &d, plan, tx),
                Ok(m) if m.is_file() => self.planifier_fichier(&s, &d, m.len(), tx, false),
                Ok(m) if m.file_type().is_symlink() => {
                    if let Err(message) = reserver_destination(&self.destinations, &d, false) {
                        // Lot 7 (retouche A) : faisait échouer le code de
                        // retour via plan.incomplets avec simple remarque() —
                        // la ligne « Erreurs » de la progression restait à 0.
                        // erreur_planification() la compte désormais (pas de
                        // double comptage : le code de retour est un booléen
                        // et ce n'est pas un fichier de e.fichiers).
                        e.erreur_planification(message);
                        plan.incomplets.push(src.into());
                    } else {
                        plan.liens.push((s, d));
                    }
                }
                Ok(_) => e.remarque(format!("Fichier spécial ignoré : {}", s.display())),
                Err(x) => {
                    // Lot 7 (retouche A) : idem — « Illisible » faisait
                    // échouer via plan.incomplets sans compter dans la
                    // progression.
                    e.erreur_planification(format!(
                        "Illisible {} : {}",
                        s.display(),
                        message_io(&x)
                    ));
                    plan.incomplets.push(s);
                }
            }
        }
    }
}

// ------------------------------------------------- sauvegardes orphelines --
//
// Lot 10 : après un arrêt brutal, un fichier `.<nom>.mimicopy-backup-<pid>-<epoch>-<n>`
// (cf. Ctx::chemin_sauvegarde) peut rester dans la destination alors que
// l'original est invisible. Grâce au verrou exclusif du lot 4, à l'acquisition
// aucun autre moteur ne travaille sur le dossier : les backups trouvés sont
// orphelins. La détection a lieu APRÈS l'acquisition du verrou et AVANT toute
// écriture ; la question « backups » attend la réponse sans tenir de fichier
// ouvert. Règles de sécurité non négociables
// (docs/plan-lot10-backups-orphelins.md), corrigées par la revue 10 :
// - le scan n'a lieu QUE si le verrou est acquis (bloquant B) : en fail-open,
//   sans coordination, un backup visible peut être ACTIF (autre moteur) —
//   on ne touche à rien ;
// - jamais d'écrasement d'une destination existante : restauration atomique
//   par hard_link (bloquant C), EEXIST = refus propre, sans fenêtre de course ;
// - jamais de suppression d'un backup dont la destination n'est pas un
//   FICHIER RÉGULIER confirmé (bloquant A) : absente, dossier, lien
//   symbolique (valide ou cassé), état indéterminable = CONSERVÉ ;
// - cette question ne doit JAMAIS annuler l'opération (ignorer/fermeture/EOF/
//   réponse invalide = rien faire).

/// Marqueur d'un backup dans son nom : `.<dest>.mimicopy-backup-<pid>-<epoch>-<n>`.
const MARQUEUR_BACKUP: &[u8] = b".mimicopy-backup-";

/// Epoch minimal plausible (revue 10, E) : tous les vrais backups Mimicopy
/// ont un epoch >= 1_000_000_000 (2001-09-09) ; un suffixe « date » (ex.
/// `.config.mimicopy-backup-2024-01-15`) donne un epoch minuscule et n'est
/// PAS un backup.
const EPOCH_MIN: u64 = 1_000_000_000;

/// Déduit le nom de la destination d'un nom de backup, ou None si le nom ne
/// correspond pas EXACTEMENT au motif (point initial, destination non vide,
/// suffixe = trois nombres dont l'epoch — le 2e — est >= EPOCH_MIN).
///
/// Revue 10 (G) : le parsing se fait sur les OCTETS (OsStr), pas sur
/// to_string_lossy — un nom de destination non-UTF8 est préservé octet par
/// octet (l'affichage JSON reste en to_string_lossy, sans effet sur l'acte).
/// Robustesse : le suffixe est cherché à la DERNIÈRE occurrence du marqueur
/// — un nom contenant lui-même `.mimicopy-backup-` est résolu correctement
/// (`.rapport.mimicopy-backup-2023.mimicopy-backup-1-2-3` donne
/// `rapport.mimicopy-backup-2023`). Limite assumée et documentée : un
/// fichier créé à la main dont le nom entier épouse le motif (avec epoch
/// plausible) est indistinguable d'un vrai backup et sera traité comme tel.
fn analyser_nom_sauvegarde(nom: &OsStr) -> Option<OsString> {
    let reste = nom.as_bytes().strip_prefix(b".")?;
    let i = reste
        .windows(MARQUEUR_BACKUP.len())
        .rposition(|w| w == MARQUEUR_BACKUP)?;
    let (destination, suffixe) = reste.split_at(i);
    let suffixe = &suffixe[MARQUEUR_BACKUP.len()..];
    let numeros: Vec<&[u8]> = suffixe.split(|b| *b == b'-').collect();
    if numeros.len() != 3
        || destination.is_empty()
        || numeros
            .iter()
            .any(|p| p.is_empty() || !p.iter().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    // Garde-fou epoch (revue 10, E) : le 2e nombre du suffixe est l'epoch.
    let epoch = std::str::from_utf8(numeros[1]).ok()?.parse::<u64>().ok()?;
    if epoch < EPOCH_MIN {
        return None;
    }
    Some(OsString::from_vec(destination.to_vec()))
}

/// Un backup orphelin trouvé au premier niveau de la destination.
struct BackupOrphelin {
    sauvegarde: PathBuf,
    destination: PathBuf,
    /// Destination absente (NotFound franc) au scan : restaurable.
    dest_absente: bool,
    /// Destination présente en FICHIER RÉGULIER au scan : supprimable
    /// (revue 10, bloquant A — dossier, lien symbolique valide ou cassé,
    /// tout autre objet : ni restaurable ni supprimable, protégé).
    dest_fichier: bool,
    taille: u64,
    date: u64,
}

/// Scanne le PREMIER NIVEAU de la destination (pas de récursion — limite
/// documentée) pour les backups orphelins. Ne retient que les fichiers
/// réguliers correspondant exactement au motif : ni dossier, ni lien
/// symbolique. Une destination dont l'état est indéterminable (erreur autre
/// que NotFound) écarte l'entrée avec remarque : dans le doute, on conserve.
///
/// Revue 10 (bloquant B) : appelé UNIQUEMENT si le verrou exclusif a été
/// acquis — en fail-open, un backup visible peut être actif (autre moteur)
/// et on ne touche à rien.
fn scanner_backups_orphelins(etat: &Etat, dest: &Path) -> Vec<BackupOrphelin> {
    let mut trouves = Vec::new();
    let entrees = match fs::read_dir(dest) {
        Ok(r) => r,
        Err(x) => {
            etat.remarque(format!(
                "Sauvegardes orphelines non recherchées, destination illisible {} : {}",
                dest.display(),
                message_io(&x)
            ));
            return trouves;
        }
    };
    for entree in entrees.flatten() {
        let nom = entree.file_name();
        let Some(nom_destination) = analyser_nom_sauvegarde(&nom) else {
            continue;
        };
        let chemin = entree.path();
        let Ok(meta) = fs::symlink_metadata(&chemin) else {
            continue;
        };
        if !meta.is_file() {
            // Seuls les fichiers réguliers sont touchés.
            continue;
        }
        let destination = dest.join(&nom_destination);
        let (dest_absente, dest_fichier) = match fs::symlink_metadata(&destination) {
            Ok(m) if m.is_file() => (false, true),
            // Dossier, lien symbolique (valide ou cassé), autre objet :
            // la destination « existe » mais n'est pas un fichier régulier.
            Ok(_) => (false, false),
            Err(x) if x.kind() == io::ErrorKind::NotFound => (true, false),
            Err(x) => {
                etat.remarque(format!(
                    "Backup {} ignoré, état de sa destination {} indéterminable ({}) : conservé.",
                    chemin.display(),
                    destination.display(),
                    message_io(&x)
                ));
                continue;
            }
        };
        trouves.push(BackupOrphelin {
            sauvegarde: chemin,
            destination,
            dest_absente,
            dest_fichier,
            taille: meta.len(),
            date: meta.mtime().max(0) as u64,
        });
    }
    trouves.sort_by(|a, b| a.sauvegarde.cmp(&b.sauvegarde));
    trouves
}

/// Pose la question « backups » et applique la réponse. Appelé verrou en main,
/// avant toute écriture. Choix documentés (revues 10 et 10b) :
/// - restauration = installation ATOMIQUE par `fs::hard_link` puis
///   `fs::remove_file` du backup (même répertoire, donc même FS) : hard_link
///   échoue avec EEXIST si la destination existe — y compris réapparue
///   pendant la question — refuser proprement, jamais d'écrasement, SANS
///   fenêtre de course (revue 10, C). Revue 10b (M1) : juste avant hard_link,
///   re-vérification que le backup est TOUJOURS un fichier régulier —
///   pendant la délibération (fenêtre de minutes) un processus externe a pu
///   le remplacer par un lien symbolique (hard_link ne déréférence pas les
///   liens : la destination deviendrait un lien vers une cible choisie) ou
///   le supprimer ; si ce n'est plus un fichier régulier → remarque
///   explicite, AUCUN acte, backup conservé. Limite résiduelle documentée :
///   fenêtre de quelques microsecondes entre ce contrôle et hard_link.
///   Revue 10b (M3, arbitrage « remarque + poursuivre ») : TOUT échec de
///   l'acte autre que EEXIST (FS sans liens physiques type exFAT,
///   permission…) → remarque explicite nommant le backup, backup conservé,
///   AUCUNE erreur de planification : le sens sûr est « acte ≤
///   consentement » (on fait moins que prévu, jamais plus), l'opération
///   poursuit et réussit (code 0) et le backup sera re-détecté au run
///   suivant. Si le remove_file qui suit hard_link échoue, la destination
///   est déjà en place (même inode) : simple remarque, rien perdu.
/// - suppression = UNIQUEMENT les backups dont la destination est un fichier
///   régulier, re-vérifié AU MOMENT de supprimer ; destination absente,
///   dossier, lien (valide ou cassé) ou état indéterminable → backup
///   CONSERVÉ avec remarque explicite, même sur demande explicite.
///   Limite résiduelle acceptée et documentée (revue 10, D) : fenêtre de
///   quelques microsecondes entre le contrôle is_file() et remove_file,
///   pour un processus externe hors verrou.
/// - « ignorer », EOF (défaut), fermeture ou réponse invalide : rien n'est
///   touché ; une réponse invalide est journalisée (repli fail-safe, jamais
///   d'action sur une réponse ambiguë) et n'annule pas l'opération.
///
/// Compteurs de la question (exhaustifs, la liste étant tronquée à
/// MAX_LISTE entrées — revue 10, F) : `n_absentes` = restaurables
/// (destination absente), `n_presentes` = supprimables (destination fichier
/// régulier) ; les entrées protégées (destination non fichier) ne comptent
/// dans aucun des deux. Champs par entrée : `absente`, `supprimable`.
fn traiter_backups_orphelins(ctx: &Ctx, backups: &[BackupOrphelin]) {
    let etat = ctx.etat;
    const MAX_LISTE: usize = 100;
    let n_absentes = backups.iter().filter(|b| b.dest_absente).count();
    let n_presentes = backups.iter().filter(|b| b.dest_fichier).count();
    let liste: Vec<String> = backups
        .iter()
        .take(MAX_LISTE)
        .map(|b| {
            Obj::new()
                .s(
                    "backup",
                    &b.sauvegarde
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                )
                .s(
                    "destination",
                    &b.destination
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                )
                .b("absente", b.dest_absente)
                .b("supprimable", b.dest_fichier)
                .n("taille", b.taille)
                .n("date", b.date)
                .fin()
        })
        .collect();
    let q = Obj::new()
        .s("t", "question")
        .s("q", "backups")
        .n("n", backups.len() as u64)
        .n("n_absentes", n_absentes as u64)
        .n("n_presentes", n_presentes as u64)
        .brut("liste", &format!("[{}]", liste.join(",")))
        .fin();
    let reponse = etat.demander(q, "backups", "ignorer");
    match reponse.as_str() {
        "restaurer" => {
            for b in backups {
                if !b.dest_absente {
                    etat.remarque(format!(
                        "Backup {} non restauré : sa destination {} existe déjà (jamais d'écrasement) ; backup conservé.",
                        b.sauvegarde.display(),
                        b.destination.display()
                    ));
                    continue;
                }
                // Revue 10b (M1) : re-vérifier que le backup est TOUJOURS un
                // fichier régulier juste avant l'acte — pendant la
                // délibération (fenêtre de minutes) un processus externe a
                // pu le remplacer par un lien symbolique (hard_link ne
                // déréférence pas les liens) ou le supprimer. Sinon : aucun
                // acte, backup conservé, remarque explicite.
                match fs::symlink_metadata(&b.sauvegarde) {
                    Ok(m) if m.is_file() => {}
                    Ok(_) => {
                        etat.remarque(format!(
                            "Backup {} non restauré : ce n'est plus un fichier régulier au moment de l'acte (lien symbolique, dossier…) ; aucun acte, conservé.",
                            b.sauvegarde.display()
                        ));
                        continue;
                    }
                    Err(x) => {
                        etat.remarque(format!(
                            "Backup {} non restauré : illisible au moment de l'acte ({}) ; aucun acte.",
                            b.sauvegarde.display(),
                            message_io(&x)
                        ));
                        continue;
                    }
                }
                // Limite résiduelle documentée (revue 10b, M1) : fenêtre de
                // quelques microsecondes entre ce contrôle et hard_link.
                if ctx.cfg.simulation {
                    // Lot D1 (choix 8 du plan) : AUCUN acte — l'action
                    // « aurait restauré » est émise. Miroir du contrôle
                    // EEXIST du réel (hard_link refuserait si la destination
                    // est réapparue pendant la question) : mêmes remarques,
                    // action émise seulement là où le réel agirait.
                    match fs::symlink_metadata(&b.destination) {
                        Ok(_) => {
                            etat.remarque(format!(
                                "Backup {} non restauré : sa destination {} existe (jamais d'écrasement) ; backup conservé.",
                                b.sauvegarde.display(),
                                b.destination.display()
                            ));
                            continue;
                        }
                        Err(x) if x.kind() == io::ErrorKind::NotFound => {}
                        Err(x) => {
                            etat.remarque(format!(
                                "Backup {} non restauré vers {} ({}) : backup conservé, opération poursuivie ; il sera re-proposé au run suivant.",
                                b.sauvegarde.display(),
                                b.destination.display(),
                                message_io(&x)
                            ));
                            continue;
                        }
                    }
                    ctx.emettre_action(
                        "restaurer-backup",
                        Some(&b.sauvegarde),
                        Some(&b.destination),
                        None,
                    );
                    continue;
                }
                // Installation atomique (revue 10, C) : hard_link échoue avec
                // EEXIST si la destination existe, sans fenêtre de course.
                match fs::hard_link(&b.sauvegarde, &b.destination) {
                    Ok(_) => {
                        if let Err(x) = fs::remove_file(&b.sauvegarde) {
                            // La destination est en place (même inode) : rien
                            // perdu, copie surnuméraire conservée.
                            etat.remarque(format!(
                                "Backup {} restauré vers {} mais non supprimé ({}) : copie surnuméraire conservée.",
                                b.sauvegarde.display(),
                                b.destination.display(),
                                message_io(&x)
                            ));
                        }
                    }
                    Err(x) if x.kind() == io::ErrorKind::AlreadyExists => {
                        etat.remarque(format!(
                            "Backup {} non restauré : sa destination {} existe (jamais d'écrasement) ; backup conservé.",
                            b.sauvegarde.display(),
                            b.destination.display()
                        ));
                    }
                    Err(x) => {
                        // Revue 10b (M3, arbitrage « remarque + poursuivre ») :
                        // tout échec de l'acte autre que EEXIST (FS sans liens
                        // physiques type exFAT, permission…) → remarque
                        // explicite, backup conservé, AUCUNE erreur de
                        // planification : « acte ≤ consentement », l'opération
                        // poursuit et réussit ; le backup sera re-détecté au
                        // run suivant.
                        etat.remarque(format!(
                            "Backup {} non restauré vers {} ({}) : backup conservé, opération poursuivie ; il sera re-proposé au run suivant.",
                            b.sauvegarde.display(),
                            b.destination.display(),
                            message_io(&x)
                        ));
                    }
                }
            }
        }
        "supprimer" => {
            for b in backups {
                if b.dest_absente {
                    // Règle non négociable : même sur demande explicite, un
                    // backup dont la destination est absente est la seule copie
                    // de l'original — conservé, avec remarque explicite.
                    etat.remarque(format!(
                        "Backup {} conservé : sa destination {} est absente, c'est la seule copie de l'original (suppression refusée).",
                        b.sauvegarde.display(),
                        b.destination.display()
                    ));
                    continue;
                }
                if !b.dest_fichier {
                    // Revue 10 (bloquant A) : destination dossier, lien
                    // symbolique (valide ou cassé) ou autre objet → état
                    // indéterminé → conservé, JAMAIS supprimé.
                    etat.remarque(format!(
                        "Backup {} conservé : sa destination {} existe mais n'est pas un fichier régulier (dossier, lien…) ; suppression refusée.",
                        b.sauvegarde.display(),
                        b.destination.display()
                    ));
                    continue;
                }
                // Re-vérification AU MOMENT de supprimer (revue 10, A et D) :
                // la destination doit être un fichier régulier confirmé.
                match fs::symlink_metadata(&b.destination) {
                    Ok(m) if m.is_file() => {}
                    Ok(_) => {
                        etat.remarque(format!(
                            "Backup {} conservé : sa destination {} n'est plus un fichier régulier au moment de la suppression.",
                            b.sauvegarde.display(),
                            b.destination.display()
                        ));
                        continue;
                    }
                    Err(x) if x.kind() == io::ErrorKind::NotFound => {
                        etat.remarque(format!(
                            "Backup {} conservé : sa destination {} a disparu, c'est la seule copie de l'original (suppression refusée).",
                            b.sauvegarde.display(),
                            b.destination.display()
                        ));
                        continue;
                    }
                    Err(x) => {
                        etat.remarque(format!(
                            "Backup {} conservé : état de sa destination {} indéterminable ({}).",
                            b.sauvegarde.display(),
                            b.destination.display(),
                            message_io(&x)
                        ));
                        continue;
                    }
                }
                // Limite résiduelle documentée (revue 10, D) : fenêtre de
                // quelques microsecondes entre ce contrôle et remove_file,
                // pour un processus externe hors verrou.
                if ctx.cfg.simulation {
                    // Lot D1 (choix 8 du plan) : AUCUN acte — l'action
                    // « aurait supprimé » est émise, le backup est conservé.
                    ctx.emettre_action(
                        "supprimer-backup",
                        Some(&b.sauvegarde),
                        Some(&b.destination),
                        None,
                    );
                    continue;
                }
                if let Err(x) = fs::remove_file(&b.sauvegarde) {
                    // Précédent du lot 6 (miroir) : l'utilisateur a confirmé la
                    // suppression, son échec n'est pas un refus — erreur
                    // explicite qui fait échouer le code de retour.
                    etat.erreur_planification(format!(
                        "Impossible de supprimer le backup {} : {}",
                        b.sauvegarde.display(),
                        message_io(&x)
                    ));
                }
            }
        }
        // « annuler » ne vient que de la commande globale « annuler » (qui pose
        // le drapeau d'annulation, honoré partout ailleurs) : CETTE question ne
        // doit jamais annuler l'opération — rien n'est fait aux backups.
        "ignorer" | "annuler" => {}
        _ => {
            etat.remarque(format!(
                "Réponse invalide « {} » à la question « backups » : ignorée (aucun backup touché, opération poursuivie).",
                reponse
            ));
        }
    }
}

// ------------------------------------------------------------- historique --

pub fn ecrire_historique(ctx: &Ctx, resultat: &str, supprimes: &[String]) -> PathBuf {
    let e = ctx.etat;
    let cfg = &ctx.cfg;
    let chemin = cfg.historique.join(format!("{}.json", cfg.id));
    if cfg.simulation {
        // Lot D1 (invariant central du dry-run) : AUCUNE écriture
        // d'historique — ni à la fin (fin()), ni périodiquement (fil
        // rapporteur, résultat « en_cours »), ni create_dir_all. Le chemin
        // retourné est celui que le mode réel écrirait : le champ
        // « historique » de l'événement « fin » reste renseigné à l'identique.
        return chemin;
    }
    let _ = fs::create_dir_all(&cfg.historique);
    let fichiers: Vec<String> = e
        .fichiers
        .lock()
        .unwrap()
        .iter()
        .map(|f| f.json())
        .collect();
    let ech: Vec<String> = e
        .echantillons
        .lock()
        .unwrap()
        .iter()
        .map(|(t, v)| format!("[{},{}]", t, v))
        .collect();
    let remarques = e.remarques.lock().unwrap().clone();
    let (mut ok, mut echecs, mut corriges, mut directs) = (0u64, 0u64, 0u64, 0u64);
    let mut corrompus = 0u64;
    let mut sans = 0u64;
    let mut modifies = 0u64;
    for f in e.fichiers.lock().unwrap().iter() {
        match f.etat {
            "verifie" => ok += 1,
            "corrige" => {
                ok += 1;
                corriges += 1
            }
            "deplace_direct" => directs += 1,
            "corrompu" => corrompus += 1,
            // Lot 7 : « modifie » et « sans_empreinte » comptent aussi dans
            // « echecs » (cohérence avec le champ « echecs » de l'événement
            // fin pour la même opération) ; les compteurs distincts sont
            // conservés. « corrompu » garde son compteur séparé, hors de
            // « echecs » (périmètre inchangé). Précédent assumé : « verifies »
            // inclut déjà « corriges » dans les deux enregistrements.
            "sans_empreinte" => {
                sans += 1;
                echecs += 1;
            }
            "modifie" => {
                modifies += 1;
                echecs += 1;
            }
            "prevu" | "copie" | "garde" => {}
            _ => echecs += 1,
        }
    }
    let compteurs = Obj::new()
        .n("verifies", ok)
        .n("echecs", echecs)
        .n("corriges", corriges)
        .n("deplaces_directement", directs)
        .n("sautes", e.sautes.load(Relaxed))
        .n("exclus", e.exclus.load(Relaxed))
        .n("supprimes_miroir", supprimes.len() as u64)
        .n("corrompus", corrompus)
        .n("sans_empreinte", sans)
        .n("modifies", modifies)
        .n("octets", e.total.load(Relaxed))
        .fin();
    let type_op = match cfg.mode {
        Mode::Copier => "copie",
        Mode::Deplacer => "deplacement",
        Mode::Verifier => "verification",
    };
    let fin = if resultat == "en_cours" {
        "null".to_string()
    } else {
        maintenant().to_string()
    };
    let mut doc = Obj::new();
    // « version » est celle du format ; « application » celle de Mimicopy,
    // transmise par cs_noyau.py (absente si le moteur est lancé seul).
    doc = doc.n("version", 1);
    if let Ok(application) = std::env::var("MIMICOPY_APPLICATION") {
        doc = doc.s("application", &application);
    }
    let doc = doc
        .s("id", &cfg.id)
        .s("type", type_op)
        .n("debut", e.debut_epoch)
        .brut("fin", &fin)
        .n("duree", e.debut.elapsed().as_secs())
        .s("dest", &cfg.dest.to_string_lossy())
        .brut(
            "sources",
            &json::liste_chaines(cfg.sources.iter().map(|p| p.to_string_lossy().into_owned())),
        )
        .s("algo", cfg.algo.nom())
        .b("strict", ctx.strict)
        .s("conflit", &cfg.conflit)
        .b("miroir", cfg.miroir)
        .brut("exclusions", &json::liste_chaines(cfg.exclusions.iter()))
        .s("stockage_dest", ctx.dest.genre.nom())
        .s("resultat", resultat)
        .brut("compteurs", &compteurs)
        .brut("echantillons", &format!("[{}]", ech.join(",")))
        .brut("remarques", &json::liste_chaines(remarques.iter()))
        .brut("supprimes", &json::liste_chaines(supprimes.iter()))
        .brut("fichiers", &format!("[\n{}\n]", fichiers.join(",\n")))
        .fin();
    let tmp = chemin.with_extension("json.tmp");
    if fs::write(&tmp, doc).is_ok() {
        let _ = fs::rename(&tmp, &chemin);
    }
    chemin
}

// ----------------------------------------------------------- exécution --

/// Lance des fils qui traitent les indices reçus.
fn pool(ctx: &'static Ctx, n: usize, rx: Receiver<usize>, travail: fn(&'static Ctx, usize, usize)) {
    let rx = Arc::new(Mutex::new(rx));
    let fils: Vec<_> = (0..n)
        .map(|slot| {
            let rx = rx.clone();
            thread::spawn(move || loop {
                let idx = { rx.lock().unwrap().recv() };
                match idx {
                    Ok(i) => {
                        if ctx.etat.annule() {
                            continue;
                        }
                        travail(ctx, slot, i)
                    }
                    Err(_) => break,
                }
            })
        })
        .collect();
    for f in fils {
        let _ = f.join();
    }
}

fn travail_copie(ctx: &'static Ctx, slot: usize, i: usize) {
    let e = ctx.etat;
    let (src, dst, taille, analyse) = {
        let v = e.fichiers.lock().unwrap();
        (
            v[i].src.clone(),
            v[i].dst.clone(),
            v[i].taille,
            v[i].analyse,
        )
    };
    if let Some(parent) = dst.parent() {
        // Lot D1 : en simulation aucun dossier n'est créé ; les échecs
        // détectables sans écrire sont miroités dans copier_simule
        // (ancetre_bloquant), comme le réel qui échouerait à l'ouverture.
        if !ctx.cfg.simulation {
            let _ = fs::create_dir_all(parent);
        }
    }
    let r = if analyse {
        match ctx.analyser(slot, i, &src, &dst, taille) {
            Some(r) => r,
            None => return, // identique ou laissé tel quel : déjà traité
        }
    } else {
        ctx.copier(slot, &src, &dst, taille)
    };
    {
        let mut v = e.fichiers.lock().unwrap();
        match &r {
            Ok(h) => {
                v[i].h_src = Some(h.clone());
                v[i].etat = "copie";
                e.fichiers_copies.fetch_add(1, Relaxed);
            }
            Err(m) if m == "annulé" => return,
            Err(m) => {
                v[i].etat = "echec_copie";
                v[i].message = m.clone();
                e.erreurs.fetch_add(1, Relaxed);
            }
        }
    }
    e.evenement_fichier(i);
}

fn travail_verif(ctx: &'static Ctx, slot: usize, i: usize) {
    let e = ctx.etat;
    let (dst, taille, attendu) = {
        let v = e.fichiers.lock().unwrap();
        (v[i].dst.clone(), v[i].taille, v[i].h_src.clone())
    };
    let r = ctx.relire(slot, &dst, taille);
    {
        let mut v = e.fichiers.lock().unwrap();
        let verif_seule = ctx.cfg.mode == Mode::Verifier;
        match r {
            Ok(h) => {
                let bon = Some(&h) == attendu.as_ref();
                v[i].h_dst = Some(h);
                if bon {
                    v[i].etat = "verifie";
                    e.fichiers_verifies.fetch_add(1, Relaxed);
                } else {
                    v[i].etat = if verif_seule {
                        "corrompu"
                    } else {
                        "echec_verif"
                    };
                    v[i].message = "empreinte différente".into();
                    e.erreurs.fetch_add(1, Relaxed);
                }
            }
            Err(m) if m == "annulé" => return,
            Err(m) => {
                v[i].etat = if verif_seule {
                    "illisible"
                } else {
                    "echec_verif"
                };
                v[i].message = m;
                e.erreurs.fetch_add(1, Relaxed);
            }
        }
    }
    e.evenement_fichier(i);
}

fn indices(ctx: &Ctx, etats: &[&str]) -> Vec<usize> {
    ctx.etat
        .fichiers
        .lock()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, f)| etats.contains(&f.etat))
        .map(|(i, _)| i)
        .collect()
}

fn lancer_verification(ctx: &'static Ctx, n: usize, liste: Vec<usize>) {
    let (tx, rx) = channel();
    for i in liste {
        let _ = tx.send(i);
    }
    drop(tx);
    pool(ctx, n, rx, travail_verif);
}

fn fin(
    ctx: &'static Ctx,
    resultat: &str,
    supprimes: &[String],
    rapporteur: thread::JoinHandle<()>,
) -> i32 {
    let e = ctx.etat;
    e.fini.store(true, SeqCst);
    let _ = rapporteur.join();
    ctx.finaliser_sauvegardes();
    let hist = ecrire_historique(ctx, resultat, supprimes);
    let v = e.fichiers.lock().unwrap();
    let compte = |etats: &[&str]| v.iter().filter(|f| etats.contains(&f.etat)).count() as u64;
    // Lot 7 : « modifie » et « sans_empreinte » sont des erreurs (choix
    // validé) — ils rejoignent le détail « liste_echecs », comme « corrompu »
    // qui y figure déjà bien que hors du compteur « echecs ».
    let echecs: Vec<String> = v
        .iter()
        .filter(|f| {
            matches!(
                f.etat,
                "echec_copie"
                    | "echec_verif"
                    | "echec_nettoyage"
                    | "corrompu"
                    | "illisible"
                    | "modifie"
                    | "sans_empreinte"
            )
        })
        .take(200)
        .map(|f| f.json())
        .collect();
    e.emettre(
        Obj::new()
            .s("t", "fin")
            .s("resultat", resultat)
            .n("verifies", compte(&["verifie", "corrige"]))
            .n("corriges", compte(&["corrige"]))
            .n(
                "echecs",
                // Lot 7 : inclut « modifie » et « sans_empreinte » (comptés
                // comme erreurs). « corrompu » reste hors de « echecs » :
                // périmètre inchangé, compteur « corrompus » distinct.
                compte(&[
                    "echec_copie",
                    "echec_verif",
                    "echec_nettoyage",
                    "illisible",
                    "modifie",
                    "sans_empreinte",
                ]),
            )
            .n("corrompus", compte(&["corrompu"]))
            .n("modifies", compte(&["modifie"]))
            .n("sans_empreinte", compte(&["sans_empreinte"]))
            .n("deplaces_directement", compte(&["deplace_direct"]))
            .n("sautes", e.sautes.load(Relaxed))
            .n("exclus", e.exclus.load(Relaxed))
            .n("supprimes_miroir", supprimes.len() as u64)
            .n("octets", e.total.load(Relaxed))
            .n("duree", e.debut.elapsed().as_secs())
            .s("historique", &hist.to_string_lossy())
            .brut(
                "remarques",
                &json::liste_chaines(e.remarques.lock().unwrap().iter()),
            )
            .brut("liste_echecs", &format!("[{}]", echecs.join(",")))
            .fin(),
    );
    match resultat {
        "ok" => 0,
        "annule" => 2,
        _ => 1,
    }
}

fn erreur_fatale(msg: &str) -> i32 {
    println!("{}", Obj::new().s("t", "erreur").s("message", msg).fin());
    3
}

pub fn executer(cfg: Config) -> i32 {
    if cfg.mode == Mode::Verifier {
        return verifier(cfg);
    }
    let dest = match fs::canonicalize(&cfg.dest) {
        Ok(d) if d.is_dir() => d,
        _ => {
            return erreur_fatale(&format!(
                "La destination n'est pas un dossier accessible : {}",
                cfg.dest.display()
            ))
        }
    };
    let mut cfg = cfg;
    cfg.dest = dest.clone();
    // L'avertissement « format TAB détecté » est journalisé dans les
    // remarques, une fois l'état créé (lire_liste arrive avant lui).
    let mut avertissement_liste: Option<String> = None;
    let entrees_liste = match &cfg.liste {
        Some(chemin) => match lire_liste(chemin) {
            Ok((entrees, avertissement)) => {
                avertissement_liste = avertissement;
                Some(entrees)
            }
            Err(message) => return erreur_fatale(&message),
        },
        None => None,
    };
    let st_dest = systeme::stockage(&dest);
    let genres: Vec<Genre> = cfg
        .sources
        .iter()
        .map(|s| systeme::stockage(s).genre)
        .collect();
    let mtp = st_dest.genre == Genre::Mtp || genres.contains(&Genre::Mtp);
    let reseau = st_dest.genre != Genre::Local || genres.iter().any(|g| *g != Genre::Local);
    let fils = if mtp {
        1
    } else if cfg.fils > 0 {
        cfg.fils
    } else if reseau {
        4
    } else {
        2
    };
    let strict = cfg.strict || st_dest.amovible || st_dest.genre == Genre::Partage;
    let etat = Etat::new(fils);
    etat.changer_limite(cfg.limite);
    if let Some(avertissement) = avertissement_liste {
        etat.remarque(avertissement);
    }
    let st_dest_genre = st_dest.genre;
    #[cfg(debug_assertions)]
    let direct_test = std::env::var("CS_TEST_DIRECT").is_ok();
    #[cfg(not(debug_assertions))]
    let direct_test = false;
    etat.emettre(
        Obj::new()
            .s("t", "debut")
            .s("id", &cfg.id)
            .s(
                "mode",
                if cfg.mode == Mode::Deplacer {
                    "deplacer"
                } else {
                    "copier"
                },
            )
            .s("dest", &dest.to_string_lossy())
            .s("algo", cfg.algo.nom())
            .b("strict", strict)
            .s("stockage_dest", st_dest_genre.nom())
            .s("fstype_dest", &st_dest.fstype)
            .b("amovible", st_dest.amovible)
            .b("reseau", reseau)
            .n("fils", fils as u64)
            .fin(),
    );

    // --- éléments de premier niveau, conflits ---------------------------
    let mut elements: Vec<Element> = Vec::new();
    let mut conflits: Vec<usize> = Vec::new();
    let mut a_renommer: Vec<usize> = Vec::new();
    if cfg.liste.is_none() {
        for s in &cfg.sources {
            let Ok(m) = fs::symlink_metadata(s) else {
                etat.erreur_planification(format!("Introuvable : {}", s.display()));
                continue;
            };
            let Some(nom) = s.file_name() else { continue };
            let meme_dossier = s
                .parent()
                .and_then(|p| fs::canonicalize(p).ok())
                .is_some_and(|p| p == dest);
            let dossier = m.is_dir();
            if meme_dossier && cfg.mode == Mode::Deplacer {
                etat.remarque(format!("Déjà dans la destination : {}", s.display()));
                continue;
            }
            if dossier {
                if let Ok(c) = fs::canonicalize(s) {
                    if dest.starts_with(&c) {
                        etat.erreur_planification(format!(
                            "Impossible de copier un dossier dans lui-même : {}",
                            s.display()
                        ));
                        continue;
                    }
                }
            }
            let dst = dest.join(nom);
            let idx = elements.len();
            if fs::symlink_metadata(&dst).is_ok() {
                if meme_dossier {
                    a_renommer.push(idx);
                } else {
                    conflits.push(idx);
                }
            }
            elements.push(Element {
                src: s.clone(),
                dst,
                dossier,
                lien: m.file_type().is_symlink(),
            });
        }
    }
    let mut annule_question = false;
    // Durcissement (défense en profondeur) : la question est posée dès que la
    // PREMIÈRE partie de cfg.conflit (split_once sur ':') est « demander »,
    // pas seulement sur l'égalité stricte — une forme « demander:X » qui
    // parviendrait ici en contournant la validation de main.rs pose la
    // question au lieu d'être dégradée silencieusement en « ignorer » par
    // planifier_fichier. Comportement CLI inchangé : main.rs refuse déjà
    // ces formes en amont (code 64).
    let demande_conflits = cfg
        .conflit
        .split_once(':')
        .map_or(cfg.conflit.as_str(), |(premiere, _)| premiere)
        == "demander";
    if !conflits.is_empty() && demande_conflits {
        let exemples: Vec<String> = conflits
            .iter()
            .take(5)
            .map(|&i| {
                let el = &elements[i];
                let ms = fs::metadata(&el.src).ok();
                let md = fs::metadata(&el.dst).ok();
                Obj::new()
                    .s(
                        "nom",
                        &el.dst.file_name().unwrap_or_default().to_string_lossy(),
                    )
                    .b("dossier", el.dossier)
                    .n("taille_src", ms.as_ref().map_or(0, |m| m.len()))
                    .n("taille_dst", md.as_ref().map_or(0, |m| m.len()))
                    .n(
                        "date_src",
                        ms.as_ref().map_or(0, |m| m.mtime().max(0) as u64),
                    )
                    .n(
                        "date_dst",
                        md.as_ref().map_or(0, |m| m.mtime().max(0) as u64),
                    )
                    .fin()
            })
            .collect();
        let q = Obj::new()
            .s("t", "question")
            .s("q", "conflits")
            .n("n", conflits.len() as u64)
            .brut("exemples", &format!("[{}]", exemples.join(",")))
            .fin();
        let r = etat.demander(q, "conflit", "intelligent:renommer");
        if r == "annuler" {
            annule_question = true;
            etat.annule.store(true, SeqCst);
        } else {
            // Lot 6 : la réponse stdin est validée (chaque partie des formes
            // combinées) ; une valeur invalide est refusée explicitement au
            // lieu d'être convertie silencieusement en « ignorer » par le
            // fallback ci-dessous (supprimé). demander_permis = false : une
            // réponse « demander » ou « demander:* » y est refusée (redemander
            // n'a pas de sens après la question) — revérifié de bout en bout
            // par le durcissement « demander:* » (test
            // reponse_demander_suffixe_refusee_si_validation_contournee).
            if let Err(message) = valider_conflit(&r, false) {
                return erreur_fatale(&format!("Réponse à la question « conflits » : {}", message));
            }
            cfg.conflit = r;
        }
    }
    if let Some((a, b)) = cfg.conflit.clone().split_once(':') {
        cfg.conflit = a.to_string();
        cfg.conflit_different = b.to_string();
    }
    // Lot 6 : suppression des fallbacks silencieux (cfg.conflit = "ignorer",
    // cfg.conflit_different = "renommer"). Les arguments sont validés dans
    // main.rs (code 64) et la réponse stdin ci-dessus ; ce filet de sécurité
    // refuse explicitement toute valeur invalide qui parviendrait ici au lieu
    // de la convertir silencieusement.
    if let Err(message) = valider_conflit(&cfg.conflit, true) {
        return erreur_fatale(&format!("Politique de conflit : {}", message));
    }
    if let Err(message) = valider_conflit_different(&cfg.conflit_different) {
        return erreur_fatale(&format!("Politique « fichiers différents » : {}", message));
    }
    // La réservation de premier niveau (détection de doublons et calcul des
    // noms libres) n'est PAS faite ici : elle est rejouée sur l'état frais
    // après l'acquisition du verrou (voir reserver_premier_niveau, appelée
    // plus bas). Entre la planification et le verrou, un autre processus a
    // pu écrire dans la destination et périmer des noms libres calculés trop
    // tôt — la politique « renommer » était alors violée (copie perdue).
    let destinations = Mutex::new(HashSet::new());

    let algo = AtomicU8::new(code_algo(cfg.algo));
    let ctx: &'static Ctx = Box::leak(Box::new(Ctx {
        direct: st_dest_genre == Genre::Mtp || direct_test,
        dest: st_dest,
        reseau,
        strict,
        etat,
        algo,
        destinations,
        sauvegardes: Mutex::new(HashMap::new()),
        prochain_sauvegarde: AtomicU64::new(0),
        simule_empreintes: Mutex::new(HashMap::new()),
        simule_renomes: Mutex::new(HashSet::new()),
        simule_supprimes: Mutex::new(HashSet::new()),
        cfg,
    }));
    let cfg = &ctx.cfg;
    let rapporteur = etat.lancer_rapporteur(
        reseau,
        Box::new(move |r| {
            ecrire_historique(ctx, r, &[]);
        }),
    );
    if annule_question {
        return fin(ctx, "annule", &[], rapporteur);
    }

    // --- verrou interprocessus sur la destination (lot 4) -------------------
    // Pris après l'événement « debut » et la phase de questions (aucune
    // écriture n'a encore eu lieu : la planification ne fait que lire), donc
    // avant tout renommage ou copie. Le garde vit jusqu'à la fin de
    // executer() : le verrou couvre toute l'opération, et flock(2) le libère
    // de toute façon à la mort du processus. Annulation pendant l'attente :
    // on sort par le chemin « annule » habituel (code 2). Verrou impossible :
    // remarque explicite et poursuite sans coordination plutôt qu'un échec.
    let _verrou_destination = match verrou::acquerir(etat, &dest, verrou::Genre::Exclusif) {
        Ok(Acquisition::Acquis(v)) => Some(v),
        Ok(Acquisition::Annule) => return fin(ctx, "annule", &[], rapporteur),
        Err(message) => {
            etat.remarque(format!(
                "Verrou de destination impossible ({}) : opération poursuivie sans coordination interprocessus.",
                message
            ));
            None
        }
    };

    // --- sauvegardes orphelines (lot 10) -------------------------------------
    // APRÈS l'acquisition du verrou et AVANT toute écriture. Revue 10
    // (bloquant B) : le scan n'a lieu QUE si le verrou exclusif a été acquis —
    // en fail-open (verrou impossible, lot 4), sans coordination un backup
    // visible peut être ACTIF (appartenant à un autre moteur) : on ne scanne
    // pas, on ne pose pas de question, l'opération poursuit normalement.
    // La réservation de premier niveau qui suit relit l'état frais : une
    // restauration faite ici est donc prise en compte par la planification.
    if _verrou_destination.is_some() {
        let backups = scanner_backups_orphelins(etat, &dest);
        if !backups.is_empty() {
            traiter_backups_orphelins(ctx, &backups);
            // Seule la commande globale « annuler » peut interrompre l'opération
            // ici (drapeau posé par le fil stdin) ; la question « backups », elle,
            // ne l'annule jamais.
            if etat.annule() {
                return fin(ctx, "annule", &[], rapporteur);
            }
        }
    }

    // --- réservation de premier niveau à frais, verrou en main ------------
    // (revue à froid du lot 4) : les noms libres et les réservations sont
    // recalculés sur l'état réel de la destination, sans re-poser la question
    // « conflits » (la politique est déjà choisie).
    if let Err(message) = reserver_premier_niveau(ctx, &dest, &mut elements, &mut a_renommer) {
        return erreur_fatale(&message);
    }

    // --- déplacement sur le même disque : un simple renommage -------------
    if cfg.mode == Mode::Deplacer && ctx.dest.genre == Genre::Local {
        let dev_dest = fs::metadata(&dest).map(|m| m.dev()).ok();
        elements.retain(|el| {
            let meme = fs::symlink_metadata(&el.src).map(|m| m.dev()).ok() == dev_dest;
            if meme && fs::symlink_metadata(&el.dst).is_err() {
                if ctx.cfg.simulation {
                    // Lot D1 : renommage direct SIMULÉ — aucun acte. Les
                    // contrôles en lecture (même disque, destination
                    // absente) sont identiques au réel ; le rename est tenu
                    // pour réussissable (limite documentée : un échec
                    // d'écriture n'est pas détectable sans écrire). L'action
                    // « renommer » est émise et la source tenue pour
                    // supprimée (miroir du nettoyage de dossiers sources).
                    let taille = fs::symlink_metadata(&el.src)
                        .map(|m| if m.is_file() { m.len() } else { 0 })
                        .unwrap_or(0);
                    let i = etat.ajouter_fichier(Fichier {
                        src: el.src.clone(),
                        dst: el.dst.clone(),
                        taille,
                        source: None,
                        h_src: None,
                        h_dst: None,
                        etat: "deplace_direct",
                        analyse: false,
                        message: "même disque : déplacé sans copie".into(),
                    });
                    etat.evenement_fichier(i);
                    ctx.emettre_action("renommer", Some(&el.src), Some(&el.dst), None);
                    ctx.simule_supprimes.lock().unwrap().insert(el.src.clone());
                    return false;
                }
                if fs::rename(&el.src, &el.dst).is_ok() {
                    let taille = fs::symlink_metadata(&el.dst)
                        .map(|m| if m.is_file() { m.len() } else { 0 })
                        .unwrap_or(0);
                    let i = etat.ajouter_fichier(Fichier {
                        src: el.src.clone(),
                        dst: el.dst.clone(),
                        taille,
                        source: None,
                        h_src: None,
                        h_dst: None,
                        etat: "deplace_direct",
                        analyse: false,
                        message: "même disque : déplacé sans copie".into(),
                    });
                    etat.evenement_fichier(i);
                    return false;
                }
            }
            true
        });
    }

    // --- planification (en parallèle de la copie) -------------------------
    let (tx, rx) = channel::<usize>();
    let liste = entrees_liste;
    let planificateur = thread::spawn(move || {
        let mut plan = Plan {
            liens: Vec::new(),
            dossiers: Vec::new(),
            incomplets: Vec::new(),
        };
        let e = ctx.etat;
        if let Some(entrees) = liste {
            for entree in entrees {
                ctx.planifier_fichier(&entree.src, &entree.dst, entree.taille, &tx, false);
            }
        } else {
            for el in &elements {
                if e.annule() {
                    break;
                }
                if el.lien {
                    plan.liens.push((el.src.clone(), el.dst.clone()));
                } else if el.dossier {
                    ctx.parcourir(&el.src, &el.dst, &mut plan, &tx);
                } else {
                    let taille = fs::metadata(&el.src).map(|m| m.len()).unwrap_or(0);
                    ctx.planifier_fichier(&el.src, &el.dst, taille, &tx, true);
                }
            }
        }
        e.plan_fini.store(true, SeqCst);
        (plan, elements)
    });

    etat.phase("copie");
    pool(ctx, fils, rx, travail_copie);
    let (plan, elements) = planificateur.join().unwrap_or_else(|_| {
        (
            Plan {
                liens: vec![],
                dossiers: vec![],
                incomplets: vec![PathBuf::from("/")],
            },
            vec![],
        )
    });
    if etat.annule() {
        return fin(ctx, "annule", &[], rapporteur);
    }

    // --- liens symboliques ------------------------------------------------
    let mut liens_faits = Vec::new();
    for (s, d) in &plan.liens {
        if !ctx.dest.posix {
            etat.erreur_planification(format!(
                "Lien symbolique non copié ({} ne les gère pas) : {}",
                ctx.dest.fstype,
                s.display()
            ));
            continue;
        }
        if fs::symlink_metadata(d).is_ok() {
            if ctx.cfg.conflit != "ecraser" {
                etat.sautes.fetch_add(1, Relaxed);
                continue;
            }
            // Lot D1 : en simulation l'existant n'est pas supprimé.
            if !ctx.cfg.simulation {
                let _ = fs::remove_file(d);
            }
        }
        // Lecture du lien commune aux deux modes (mêmes erreurs, même
        // message) ; seule la CRÉATION du lien est conditionnée.
        let cible = match fs::read_link(s) {
            Ok(cible) => cible,
            Err(x) => {
                etat.erreur_planification(format!(
                    "Lien non copié {} : {}",
                    s.display(),
                    message_io(&x)
                ));
                continue;
            }
        };
        if ctx.cfg.simulation {
            // Lot D1 : création du lien simulée — aucun acte, action émise,
            // lien tenu pour fait (le nettoyage « deplacer » émettra alors
            // « supprimer-source » comme en réel).
            liens_faits.push(s.clone());
            ctx.emettre_action("copier", Some(s), Some(d), None);
            continue;
        }
        match std::os::unix::fs::symlink(cible, d) {
            Ok(_) => liens_faits.push(s.clone()),
            Err(x) => etat.erreur_planification(format!(
                "Lien non copié {} : {}",
                s.display(),
                message_io(&x)
            )),
        }
    }

    // --- écriture sur le disque, vérification -----------------------------
    ctx.synchroniser();
    #[cfg(debug_assertions)]
    if let Ok(nom) = std::env::var("CS_TEST_CORROMPRE") {
        // Test uniquement (version de débogage) : abîme une copie pour
        // vérifier que la vérification et la nouvelle copie fonctionnent.
        // Lot D1 : en simulation, le fichier n'existe pas (ou est l'ancien) —
        // c'est l'empreinte du REGISTRE simulé qui est abîmée, pour que la
        // vérification détecte la « corruption » exactement comme en réel
        // (CA3). Les destinations sont collectées AVANT toute prise de
        // verrou du registre (pas de verrous imbriqués).
        let cibles: Vec<PathBuf> = etat
            .fichiers
            .lock()
            .unwrap()
            .iter()
            .filter(|f| {
                f.dst
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy() == nom)
            })
            .map(|f| f.dst.clone())
            .collect();
        for dst in cibles {
            if ctx.cfg.simulation {
                if let Some(h) = ctx.simule_empreintes.lock().unwrap().get_mut(&dst) {
                    corrompre_empreinte_simulee(h);
                }
            } else if let Ok(mut d) = fs::read(&dst) {
                if let Some(o) = d.first_mut() {
                    *o ^= 0xff;
                }
                let _ = fs::write(&dst, d);
            }
        }
    }
    etat.phase("verification");
    lancer_verification(ctx, fils, indices(ctx, &["copie"]));
    if etat.annule() {
        return fin(ctx, "annule", &[], rapporteur);
    }

    // --- nouvelles copies des fichiers en échec ---------------------------
    etat.phase("nouvelle_copie");
    for i in indices(ctx, &["echec_verif", "echec_copie"]) {
        let (src, dst, taille, etat_initial) = {
            let v = etat.fichiers.lock().unwrap();
            (v[i].src.clone(), v[i].dst.clone(), v[i].taille, v[i].etat)
        };
        let mut reussi = false;
        let mut copie_installee = etat_initial == "echec_verif";
        for _ in 0..ctx.cfg.essais {
            if etat.annule() {
                break;
            }
            let h = match ctx.copier(0, &src, &dst, taille) {
                Ok(h) => {
                    copie_installee = true;
                    h
                }
                Err(_) => {
                    copie_installee = false;
                    continue;
                }
            };
            #[cfg(debug_assertions)]
            if std::env::var("CS_TEST_TOUJOURS").is_ok() {
                // Lot D1 : en simulation, c'est l'empreinte du REGISTRE qui
                // est abîmée (rien n'est écrit sur le disque) — même effet
                // sur la vérification qu'en réel (CA3).
                if ctx.cfg.simulation {
                    if let Some(h) = ctx.simule_empreintes.lock().unwrap().get_mut(&dst) {
                        corrompre_empreinte_simulee(h);
                    }
                } else if let Ok(mut d) = fs::read(&dst) {
                    if let Some(o) = d.first_mut() {
                        *o ^= 0xff;
                    }
                    let _ = fs::write(&dst, d);
                }
            }
            ctx.synchroniser();
            if let Ok(h2) = ctx.relire(0, &dst, taille) {
                if h2 == h {
                    let mut v = etat.fichiers.lock().unwrap();
                    v[i].h_src = Some(h);
                    v[i].h_dst = Some(h2);
                    v[i].etat = "corrige";
                    v[i].message = "recopié après un échec".into();
                    reussi = true;
                    etat.erreurs.fetch_sub(1, Relaxed);
                    break;
                }
            }
        }
        // Lot D1 : en simulation rien n'a été installé, il n'y a pas de
        // « copie fautive » à supprimer ou renommer — le bloc est sauté.
        // Le code de retour reste identique : l'état « echec_verif » est
        // conservé et compte dans les erreurs (CA3).
        if !reussi && copie_installee && !ctx.cfg.simulation && fs::symlink_metadata(&dst).is_ok() {
            // La copie fautive ne doit pas passer pour bonne.
            let mut v = etat.fichiers.lock().unwrap();
            if v[i].etat == "echec_verif" {
                if ctx.direct {
                    let _ = fs::remove_file(&dst);
                    v[i].message = format!("{} ; copie fautive supprimée", v[i].message);
                } else {
                    let marque = PathBuf::from(format!("{}.echec-verification", dst.display()));
                    if fs::rename(&dst, &marque).is_ok() {
                        v[i].message = format!(
                            "{} ; copie fautive renommée en {}",
                            v[i].message,
                            marque.display()
                        );
                    }
                }
            }
        }
        etat.evenement_fichier(i);
    }
    if etat.annule() {
        return fin(ctx, "annule", &[], rapporteur);
    }

    // --- empreintes enregistrées dans les attributs des fichiers -----------
    // Lot D1 : en simulation, AUCUN setxattr — il écrirait un attribut sur
    // des fichiers préexistants (effet de bord interdit) ou échouerait sur
    // des fichiers jamais créés (fausse remarque).
    if !ctx.direct && !ctx.cfg.simulation {
        let v = etat.fichiers.lock().unwrap();
        let mut refus = 0;
        let mut essais = 0;
        for f in v.iter().filter(|f| matches!(f.etat, "verifie" | "corrige")) {
            if let (Some(h), Ok(m)) = (&f.h_src, fs::metadata(&f.dst)) {
                essais += 1;
                if !systeme::ecrire_attribut(
                    &f.dst,
                    &format!("{}:{}:{}:{}", ctx.cfg.algo.nom(), h, m.len(), m.mtime()),
                ) {
                    refus += 1;
                }
            }
        }
        if essais > 0 && refus == essais {
            etat.remarque(format!(
                "La destination ({}) ne garde pas les empreintes dans les fichiers : la revérification passera par l'historique.",
                ctx.dest.fstype
            ));
        }
    }

    // --- dates et permissions des dossiers --------------------------------
    for (s, d) in plan.dossiers.iter().rev() {
        if plan
            .incomplets
            .iter()
            .any(|incomplet| s.starts_with(incomplet))
        {
            continue;
        }
        // Lot D1 : en simulation, aucune écriture de métadonnées (dates,
        // permissions) sur les dossiers de destination.
        if ctx.cfg.simulation {
            continue;
        }
        if let Ok(m) = fs::metadata(s) {
            if let (Ok(a), Ok(t)) = (m.accessed(), m.modified()) {
                if let Ok(f) = File::open(d) {
                    let _ = f.set_times(FileTimes::new().set_accessed(a).set_modified(t));
                }
            }
            if ctx.dest.posix {
                let _ = fs::set_permissions(d, m.permissions());
            }
        }
    }

    // --- déplacement : suppression des originaux vérifiés ------------------
    if ctx.cfg.mode == Mode::Deplacer {
        etat.phase("nettoyage");
        let v = etat.fichiers.lock().unwrap().clone();
        for (i, f) in v
            .iter()
            .enumerate()
            .filter(|(_, f)| matches!(f.etat, "verifie" | "corrige"))
        {
            if etat.annule() {
                return fin(ctx, "annule", &[], rapporteur);
            }
            let suppression = match (&f.source, fs::metadata(&f.src)) {
                (Some(source), Ok(meta)) if source.identique(&meta) => {
                    if ctx.cfg.simulation {
                        // Lot D1 (CA7) : la source n'est PAS supprimée —
                        // l'action « aurait supprimé la source » est émise et
                        // la source est tenue pour supprimée (miroir du
                        // contrôle « dossier vide » ci-dessous). Les
                        // contrôles en lecture (métadonnées identiques) sont
                        // identiques au réel ; la suppression est tenue pour
                        // réussissable (limite documentée).
                        ctx.emettre_action("supprimer-source", Some(&f.src), Some(&f.dst), None);
                        ctx.simule_supprimes.lock().unwrap().insert(f.src.clone());
                        Ok(())
                    } else {
                        fs::remove_file(&f.src).map_err(|e| {
                            format!(
                                "Suppression impossible de {} : {}",
                                f.src.display(),
                                message_io(&e)
                            )
                        })
                    }
                }
                (Some(_), Ok(_)) => Err(format!(
                    "Source modifiée pendant l'opération, original conservé : {}",
                    f.src.display()
                )),
                (Some(_), Err(e)) => Err(format!(
                    "Source illisible au nettoyage, original conservé {} : {}",
                    f.src.display(),
                    message_io(&e)
                )),
                (None, _) => Err(format!(
                    "Métadonnées source indisponibles, original conservé : {}",
                    f.src.display()
                )),
            };
            if let Err(message) = suppression {
                {
                    let mut fichiers = etat.fichiers.lock().unwrap();
                    fichiers[i].etat = "echec_nettoyage";
                    fichiers[i].message = message;
                }
                etat.erreurs.fetch_add(1, Relaxed);
                etat.evenement_fichier(i);
            }
        }
        for s in liens_faits {
            if ctx.cfg.simulation {
                // Lot D1 : source de lien non supprimée, action émise.
                ctx.emettre_action("supprimer-source", Some(&s), None, None);
                ctx.simule_supprimes.lock().unwrap().insert(s.clone());
            } else {
                let _ = fs::remove_file(s);
            }
        }
        for (s, _) in plan.dossiers.iter().rev() {
            if ctx.cfg.simulation {
                // Lot D1 : le réel ne supprime que les dossiers DEVENUS
                // vides (remove_dir échoue sinon, silencieusement). Miroir
                // en lecture : un dossier est « vide » si toutes ses entrées
                // sont tenues pour supprimées plus haut (fichiers vérifiés,
                // liens, sous-dossiers déjà traités — ordre bottom-up).
                let vide = match fs::read_dir(s) {
                    Ok(entrees) => {
                        let supprimes = ctx.simule_supprimes.lock().unwrap();
                        entrees.flatten().all(|e| supprimes.contains(&e.path()))
                    }
                    Err(_) => false,
                };
                if vide {
                    ctx.emettre_action("supprimer-source", Some(s), None, None);
                    ctx.simule_supprimes.lock().unwrap().insert(s.clone());
                }
            } else {
                let _ = fs::remove_dir(s); // échoue sans rien faire s'il reste des fichiers
            }
        }
    }

    // --- miroir : ce qui n'existe plus dans la source -----------------------
    let mut supprimes: Vec<String> = Vec::new();
    if ctx.cfg.miroir {
        etat.phase("miroir");
        if etat.annule() {
            return fin(ctx, "annule", &[], rapporteur);
        }
        let mut a_supprimer: Vec<PathBuf> = Vec::new();
        for el in elements.iter().filter(|el| el.dossier) {
            if plan
                .incomplets
                .iter()
                .any(|p| el.src.starts_with(p) || p.starts_with(&el.src))
            {
                // Lot 6 : reste une simple remarque, délibérément. La
                // condition ci-dessus garantit qu'un chemin de
                // plan.incomplets est préfixe de el.src (ou l'inverse) :
                // plan.incomplets est donc non vide et le calcul final
                // (`!plan.incomplets.is_empty()`) fait déjà échouer le code
                // de retour. Incrémenter erreur_planification ici
                // dupliquerait le comptage (vérifié par miroir_incomplet.rs
                // et le test 11 de tests/integration.sh).
                etat.remarque(format!(
                    "Miroir ignoré, source incomplète : {}",
                    el.src.display()
                ));
                continue;
            }
            let mut candidats = Vec::new();
            if !collecter_miroir(ctx, &el.src, &el.dst, &mut candidats) {
                // Lot 6 : une comparaison incomplète signifie que des
                // éléments n'ont pas pu être comparés — les supprimer
                // serait hasardeux et les laisser passer inaperçu aussi :
                // erreur explicite qui fait échouer le code de retour.
                etat.erreur_planification(format!(
                    "Miroir ignoré, comparaison incomplète : {}",
                    el.src.display()
                ));
                continue;
            }
            a_supprimer.extend(candidats);
        }
        if !a_supprimer.is_empty() {
            let reponse = if ctx.cfg.miroir_confirme {
                "oui".to_string()
            } else {
                let liste: Vec<String> = a_supprimer
                    .iter()
                    .take(1000)
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                let q = Obj::new()
                    .s("t", "question")
                    .s("q", "miroir")
                    .n("n", a_supprimer.len() as u64)
                    .brut("liste", &json::liste_chaines(liste.iter()))
                    .fin();
                etat.demander(q, "miroir", "non")
            };
            if reponse == "annuler" {
                return fin(ctx, "annule", &[], rapporteur);
            }
            if reponse == "oui" {
                for p in &a_supprimer {
                    if etat.annule() {
                        return fin(ctx, "annule", &[], rapporteur);
                    }
                    if ctx.cfg.simulation {
                        // Lot D1 (CA8) : AUCUNE suppression — l'action
                        // « aurait supprimé (miroir) » est émise et l'élément
                        // compté comme supprimé dans le résumé final, comme
                        // en réel. La suppression est tenue pour réussissable
                        // (limite documentée : un échec d'écriture n'est pas
                        // détectable sans écrire).
                        supprimes.push(p.to_string_lossy().into_owned());
                        ctx.emettre_action("supprimer-miroir", None, Some(p), None);
                        continue;
                    }
                    let r = if fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false) {
                        fs::remove_dir_all(p)
                    } else {
                        fs::remove_file(p)
                    };
                    match r {
                        Ok(_) => supprimes.push(p.to_string_lossy().into_owned()),
                        // Lot 6 : l'utilisateur a confirmé la suppression,
                        // son échec n'est pas un refus — erreur explicite
                        // qui fait échouer le code de retour.
                        Err(x) => etat.erreur_planification(format!(
                            "Non supprimé (miroir) {} : {}",
                            p.display(),
                            message_io(&x)
                        )),
                    }
                }
            } else {
                // Lot 6 : refus utilisateur, informatif — ne compte PAS
                // dans le code de retour (test miroir_refus_utilisateur).
                etat.remarque(format!(
                    "Miroir : {} élément(s) en trop laissé(s) dans la destination",
                    a_supprimer.len()
                ));
            }
        }
    }

    // --- fichier d'empreintes ------------------------------------------------
    if ctx.cfg.fichier_empreintes {
        let v = etat.fichiers.lock().unwrap();
        let mut texte = String::new();
        for f in v.iter().filter(|f| matches!(f.etat, "verifie" | "corrige")) {
            if let (Some(h), Ok(rel)) = (&f.h_src, f.dst.strip_prefix(&dest)) {
                texte.push_str(&format!("{}  {}\n", h, rel.display()));
            }
        }
        if !texte.is_empty() {
            let p = dest.join(format!("empreintes-{}.{}", ctx.cfg.id, ctx.cfg.algo.nom()));
            if ctx.cfg.simulation {
                // Lot D1 (arbitrage de revue) : le fichier n'est PAS écrit,
                // mais l'opération qui aurait été faite est émise (CA2) —
                // type « ecrire-empreintes », chemin du fichier en
                // destination.
                ctx.emettre_action("ecrire-empreintes", None, Some(&p), None);
            } else {
                // Lot 6 : l'échec d'écriture est une erreur explicite (code de
                // retour non nul) et non une simple remarque — l'utilisateur
                // croirait disposer d'empreintes qui n'existent pas.
                if let Err(x) = fs::write(&p, texte) {
                    etat.erreur_planification(format!(
                        "Le fichier d'empreintes n'a pas pu être écrit ({}) : {}",
                        p.display(),
                        message_io(&x)
                    ));
                }
            }
        }
    }

    ctx.synchroniser();
    let erreurs = !plan.incomplets.is_empty()
        || etat.erreurs_planification.load(Relaxed) > 0
        || !indices(ctx, &["echec_copie", "echec_verif", "echec_nettoyage"]).is_empty();
    fin(
        ctx,
        if erreurs { "erreurs" } else { "ok" },
        &supprimes,
        rapporteur,
    )
}

fn collecter_miroir(ctx: &Ctx, src: &Path, dst: &Path, out: &mut Vec<PathBuf>) -> bool {
    let r = match fs::read_dir(dst) {
        Ok(r) => r,
        Err(_) => return false,
    };
    let mut complet = true;
    let mut entrees = Vec::new();
    for entree in r {
        match entree {
            Ok(entree) => entrees.push(entree),
            Err(_) => complet = false,
        }
    }
    entrees.sort_by_key(|x| x.file_name());
    for ent in entrees {
        let nom = ent.file_name();
        let n = nom.to_string_lossy();
        if ctx.exclu(&n)
            || n.ends_with(".mimicopy-tmp")
            || n.ends_with(".cs-tmp")
            || n.ends_with(".echec-verification")
            || n.contains(".mimicopy-backup-")
        {
            continue;
        }
        let (s, d) = (src.join(&nom), ent.path());
        match (fs::symlink_metadata(&s), fs::symlink_metadata(&d)) {
            (Err(e), Ok(_)) if e.kind() == io::ErrorKind::NotFound => out.push(d),
            (Err(_), _) | (_, Err(_)) => complet = false,
            (Ok(ms), Ok(md))
                if ms.is_dir() && md.is_dir() && !collecter_miroir(ctx, &s, &d, out) =>
            {
                complet = false;
            }
            _ => {}
        }
    }
    complet
}

// --------------------------------------------------------- revérification --

fn verifier(cfg: Config) -> i32 {
    // Lot D1 — défense en profondeur : main.rs refuse déjà
    // « verifier --simulation » en code 64 (CLI) ; un appel programmatique
    // direct est refusé ici en erreur fatale plutôt que de laisser tourner
    // une « simulation » qui écrirait l'historique.
    if cfg.simulation {
        return erreur_fatale(
            "--simulation est refusé avec verifier : la vérification n'écrit rien, la simulation y est sans objet",
        );
    }
    // Algorithme et empreinte attendus : fichier fourni, sinon attribut.
    // Une ligne invalide du fichier --attendu est une erreur fatale
    // (auparavant ignorée silencieusement), comme pour --liste.
    let mut attendus: Attendus = HashMap::new();
    let mut avertissement_attendu: Option<String> = None;
    if let Some(a) = &cfg.attendu {
        match lire_attendu(a) {
            Ok((lus, avertissement)) => {
                attendus = lus;
                avertissement_attendu = avertissement;
            }
            Err(message) => return erreur_fatale(&message),
        }
    }
    let attendus_cles: Vec<PathBuf> = attendus.keys().cloned().collect();
    let etat = Etat::new(cfg.fils.max(1));
    // Fix séparé (post lot 7, commit distinct) : --limite était accepté en
    // mode verifier (aide de main.rs sans restriction de mode, cs_noyau la
    // passe pour tous les modes) mais jamais appliqué — changer_limite
    // n'était appelé que dans executer(). Aligné sur executer(), au même
    // endroit logique (juste après Etat::new).
    etat.changer_limite(cfg.limite);
    if let Some(avertissement) = avertissement_attendu {
        etat.remarque(avertissement);
    }
    let premier = cfg
        .sources
        .first()
        .cloned()
        .or_else(|| attendus_cles.first().cloned())
        .unwrap_or_else(|| PathBuf::from("/"));
    let st = systeme::stockage(&premier);
    let reseau = st.genre != Genre::Local;
    let fils = if st.genre == Genre::Mtp {
        1
    } else {
        cfg.fils.max(1)
    };
    let algo = AtomicU8::new(code_algo(cfg.algo));
    let ctx: &'static Ctx = Box::leak(Box::new(Ctx {
        dest: st,
        reseau,
        strict: true,
        direct: true,
        etat,
        algo,
        destinations: Mutex::new(HashSet::new()),
        sauvegardes: Mutex::new(HashMap::new()),
        prochain_sauvegarde: AtomicU64::new(0),
        simule_empreintes: Mutex::new(HashMap::new()),
        simule_renomes: Mutex::new(HashSet::new()),
        simule_supprimes: Mutex::new(HashSet::new()),
        cfg,
    }));
    etat.emettre(
        Obj::new()
            .s("t", "debut")
            .s("id", &ctx.cfg.id)
            .s("mode", "verifier")
            .b("strict", true)
            .n("fils", fils as u64)
            .fin(),
    );
    let rapporteur = etat.lancer_rapporteur(
        reseau,
        Box::new(move |r| {
            ecrire_historique(ctx, r, &[]);
        }),
    );
    etat.phase("preparation");
    // --- verrous partagés sur chaque chemin racine (lot 4) ------------------
    // Pris AVANT le parcours, sur les racines initiales (sources données et
    // chemins de --attendu, union dédupliquée ; sans argument, ce sont les
    // chemins listés dans --attendu) : un verifier ne lit pas un arbre en
    // cours d'écriture par un copier/deplacer (verrou exclusif), tandis que
    // deux verifier parallèles ne se bloquent pas (verrou partagé). Les
    // gardes vivent jusqu'à la fin de verifier().
    let mut racines: Vec<PathBuf> = Vec::new();
    for p in ctx.cfg.sources.iter().chain(attendus_cles.iter()) {
        let canon = fs::canonicalize(p)
            .unwrap_or_else(|_| std::path::absolute(p).unwrap_or_else(|_| p.clone()));
        if !racines.contains(&canon) {
            racines.push(canon);
        }
    }
    let mut _verrous_racines: Vec<verrou::Verrou> = Vec::new();
    for r in &racines {
        match verrou::acquerir(etat, r, verrou::Genre::Partage) {
            Ok(Acquisition::Acquis(v)) => _verrous_racines.push(v),
            Ok(Acquisition::Annule) => return fin(ctx, "annule", &[], rapporteur),
            Err(message) => etat.remarque(format!(
                "Verrou impossible sur {} ({}) : vérification poursuivie sans coordination interprocessus.",
                r.display(),
                message
            )),
        }
    }
    let mut a_verifier: Vec<(usize, Algo)> = Vec::new();
    let mut pile: Vec<PathBuf> = ctx.cfg.sources.clone();
    if pile.is_empty() {
        // Sans chemin donné : on vérifie les fichiers listés dans --attendu.
        let mut v: Vec<PathBuf> = attendus_cles.clone();
        v.sort();
        v.reverse();
        pile = v;
    }
    while let Some(p) = pile.pop() {
        let Ok(m) = fs::symlink_metadata(&p) else {
            etat.erreur_planification(format!("Introuvable : {}", p.display()));
            continue;
        };
        if m.is_dir() {
            // Comme parcourir() à la copie : un dossier dont le nom matche un
            // motif --exclure n'est pas descendu. Les exclusions automatiques
            // (fichiers temporaires, sauvegardes) restent propres aux fichiers.
            let nom = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if ctx.exclu(&nom) {
                etat.exclus.fetch_add(1, Relaxed);
                continue;
            }
            match fs::read_dir(&p) {
                Ok(r) => {
                    let mut v: Vec<PathBuf> = Vec::new();
                    for entree in r {
                        match entree {
                            Ok(x) => v.push(x.path()),
                            Err(x) => etat.erreur_planification(format!(
                                "Entrée illisible dans {} : {}",
                                p.display(),
                                message_io(&x)
                            )),
                        }
                    }
                    v.sort();
                    v.reverse();
                    pile.extend(v);
                }
                Err(x) => etat.erreur_planification(format!(
                    "Dossier illisible {} : {}",
                    p.display(),
                    message_io(&x)
                )),
            }
            continue;
        }
        if !m.is_file() {
            continue;
        }
        let nom = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if ctx.exclu(&nom) {
            etat.exclus.fetch_add(1, Relaxed);
            continue;
        }
        // Mêmes exclusions automatiques que collecter_miroir(), plus les
        // fichiers d'empreintes écrits dans la destination.
        if nom.starts_with("empreintes-")
            || nom.ends_with(".mimicopy-tmp")
            || nom.ends_with(".cs-tmp")
            || nom.ends_with(".echec-verification")
            || nom.contains(".mimicopy-backup-")
        {
            continue;
        }
        let mut f = Fichier {
            src: p.clone(),
            dst: p.clone(),
            taille: m.len(),
            source: None,
            h_src: None,
            h_dst: None,
            etat: "prevu",
            analyse: false,
            message: String::new(),
        };
        let attendu = attendus.get(&p).cloned().or_else(|| {
            let v = systeme::lire_attribut(&p)?;
            let mut it = v.split(':');
            let al = Algo::depuis(it.next()?)?;
            let h = it.next()?.to_string();
            let taille: u64 = it.next()?.parse().ok()?;
            let mt: i64 = it.next()?.parse().ok()?;
            if taille != m.len() || mt != m.mtime() {
                f.message = "modifié depuis la copie (taille ou date différente)".into();
                f.etat = "modifie";
            }
            Some((al, h))
        });
        match attendu {
            None => {
                // Lot 7 : compté comme une erreur (champ « erreurs » des
                // événements progres, ligne « Erreurs » de l'interface),
                // comme les échecs de travail_verif.
                f.etat = "sans_empreinte";
                etat.erreurs.fetch_add(1, Relaxed);
                let i = etat.ajouter_fichier(f);
                etat.evenement_fichier(i);
            }
            Some(_) if f.etat == "modifie" => {
                // Lot 7 : idem — un fichier modifié depuis la copie n'a pas
                // été vérifié et fait échouer le résultat.
                etat.erreurs.fetch_add(1, Relaxed);
                let i = etat.ajouter_fichier(f);
                etat.evenement_fichier(i);
            }
            Some((al, h)) => {
                f.h_src = Some(h);
                etat.total.fetch_add(m.len(), Relaxed);
                etat.fichiers_total.fetch_add(1, Relaxed);
                let i = etat.ajouter_fichier(f);
                a_verifier.push((i, al));
            }
        }
    }
    etat.plan_fini.store(true, SeqCst);
    // La phase de copie n'existe pas : on la compte comme faite.
    etat.copie_faits.store(etat.total.load(SeqCst), SeqCst);
    etat.phase("verification");
    // Plusieurs algorithmes possibles : on regroupe par algorithme.
    for algo in [Algo::B2, Algo::Sha256] {
        let liste: Vec<usize> = a_verifier
            .iter()
            .filter(|(_, a)| *a == algo)
            .map(|(i, _)| *i)
            .collect();
        if liste.is_empty() {
            continue;
        }
        ctx.algo.store(code_algo(algo), SeqCst);
        lancer_verification(ctx, fils, liste);
        if etat.annule() {
            return fin(ctx, "annule", &[], rapporteur);
        }
    }
    // Un fichier « modifie » ou « sans_empreinte » n'a pas été vérifié : ce
    // n'est pas un « ok ». Les états restent distingués dans les événements,
    // seul le résultat final change.
    let probleme = !indices(ctx, &["corrompu", "illisible", "modifie", "sans_empreinte"])
        .is_empty()
        || etat.erreurs_planification.load(Relaxed) > 0;
    fin(
        ctx,
        if probleme { "erreurs" } else { "ok" },
        &[],
        rapporteur,
    )
}
