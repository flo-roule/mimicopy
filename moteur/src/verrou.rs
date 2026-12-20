//! Verrou interprocessus par destination, via flock(2) — aucune dépendance.
//!
//! Un fichier de verrou par chemin canonique, dans
//! `XDG_RUNTIME_DIR/mimicopy/verrous/` (repli : `/tmp/mimicopy-<uid>/verrous/`),
//! nommé par le hash du chemin (`DefaultHasher` de std, à clés fixes : suffit
//! pour un nom de fichier, sans usage cryptographique). `copier`/`deplacer`
//! prennent le verrou en exclusif, `verifier` en partagé sur chaque chemin
//! racine. Le descripteur reste ouvert tant que la valeur `Verrou` vit, et
//! flock(2) libère de toute façon le verrou à la mort du processus : pas de
//! verrou obsolète après un arrêt brutal.
//!
//! Limites assumées (documentées dans le README et le plan du lot 4) : le
//! verrou ne coordonne que les processus de la même machine, et les
//! chevauchements parent/enfant ne sont pas détectés (le hash porte sur le
//! chemin canonique exact).

use crate::etat::{maintenant, Etat};
use crate::json::Obj;
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File, OpenOptions};
use std::hash::Hasher;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
    fn getuid() -> u32;
}

// Bits de flock(2) sous Linux (valeurs de l'ABI, stables) : pas de libc ici.
const LOCK_SH: i32 = 1;
const LOCK_EX: i32 = 2;
const LOCK_NB: i32 = 4;

/// Sommeil entre deux tentatives d'acquisition (200–500 ms recommandés) :
/// assez court pour réagir vite à une libération ou à une annulation, assez
/// long pour ne pas faire d'attente active.
const SOMMEIL: Duration = Duration::from_millis(300);
/// Réémission de l'événement d'attente : une annonce au départ puis
/// périodiquement, pour ne pas noyer l'interface sous les lignes.
const PERIODE_ANNONCE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    Partage,
    Exclusif,
}

/// Verrou tenu sur un chemin. Tant que cette valeur vit, le descripteur
/// reste ouvert et le verrou flock(2) tient ; à sa disparition (fin de
/// l'opération ou mort du processus) le noyau libère le verrou.
pub struct Verrou {
    // Jamais lu : c'est la durée de vie du File qui tient le verrou.
    #[allow(dead_code)]
    fichier: File,
}

pub enum Acquisition {
    Acquis(Verrou),
    /// Annulation demandée pendant l'attente du verrou (code de retour 2).
    Annule,
}

fn uid() -> u32 {
    // getuid(2) ne peut pas échouer et n'a aucun effet de bord : seul appel
    // unsafe de ce module avec flock, justifié par l'absence de libc.
    unsafe { getuid() }
}

/// Dossier des fichiers de verrou. Repli `/tmp/mimicopy-<uid>/verrous/` quand
/// `XDG_RUNTIME_DIR` est absent. Garde-fou : un dossier de base préexistant
/// qui est un lien symbolique, n'est pas un dossier ou n'appartient pas à
/// l'utilisateur est refusé (piège classique des fichiers dans /tmp).
/// Garde-fou d'un dossier de verrous : pas un lien symbolique, bien un
/// dossier, appartenant à l'utilisateur courant. Appliqué AVANT create_dir_all
/// (chemin préexistant) ET APRÈS (contre-revue du lot 4 : create_dir_all suit
/// les liens — un autre utilisateur peut planter un lien entre le contrôle et
/// la création, ou avant le premier usage sur /tmp). `doit_exister` distingue
/// les deux appels : après création, un chemin absent est une erreur.
fn verifier_dossier(chemin: &Path, doit_exister: bool) -> io::Result<()> {
    match fs::symlink_metadata(chemin) {
        Ok(m) => {
            if m.file_type().is_symlink() || !m.is_dir() || m.uid() != uid() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "{} n'est pas un dossier sûr de l'utilisateur",
                        chemin.display()
                    ),
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound && !doit_exister => Ok(()),
        Err(e) => Err(e),
    }
}

fn dossier() -> io::Result<PathBuf> {
    let base = match std::env::var("XDG_RUNTIME_DIR") {
        Ok(d) if !d.is_empty() => PathBuf::from(d).join("mimicopy"),
        _ => PathBuf::from(format!("/tmp/mimicopy-{}", uid())),
    };
    verifier_dossier(&base, false)?;
    let dossier = base.join("verrous");
    fs::create_dir_all(&dossier)?;
    // Revérification après création : create_dir_all a pu traverser un lien
    // planté entre le contrôle et la création (TOCTOU) ou avant le premier
    // usage. En cas de violation, même politique d'erreur qu'aujourd'hui :
    // Err → remarque + poursuite sans coordination (fail-open arbitré).
    verifier_dossier(&base, true)?;
    verifier_dossier(&dossier, true)?;
    // Le dossier ne contient que des verrous de l'utilisateur.
    let _ = fs::set_permissions(&dossier, fs::Permissions::from_mode(0o700));
    Ok(dossier)
}

/// Hash stable du chemin canonique (DefaultHasher::new a des clés fixes,
/// contrairement à RandomState) : deux processus tombent sur le même nom de
/// fichier pour le même chemin.
fn cle(chemin: &Path) -> u64 {
    let mut h = DefaultHasher::new();
    h.write(chemin.as_os_str().as_bytes());
    h.finish()
}

/// Tentative non bloquante. `Ok(true)` = verrou acquis, `Ok(false)` = tenu
/// par un autre processus (EWOULDBLOCK), `Err` = vraie erreur système.
fn essayer(fichier: &File, genre: Genre) -> io::Result<bool> {
    let operation = match genre {
        Genre::Partage => LOCK_SH,
        Genre::Exclusif => LOCK_EX,
    } | LOCK_NB;
    // unsafe justifié : flock(2) sur un descripteur valide ouvert par nous,
    // l'appel ne retient aucun pointeur et ne peut pas échouer mémoire.
    if unsafe { flock(fichier.as_raw_fd(), operation) } == 0 {
        return Ok(true);
    }
    let e = io::Error::last_os_error();
    // EWOULDBLOCK = EAGAIN = 11 : valeur Linux (le projet cible Ubuntu /
    // Nautilus) ; le verrou est tenu par un autre processus.
    if e.raw_os_error() == Some(11) {
        Ok(false)
    } else {
        Err(e)
    }
}

/// Acquiert le verrou sur `chemin` (chemin canonique, à la charge de
/// l'appelant), en attendant si un autre processus le tient.
///
/// Émet `attente_verrou` (avec le chemin et l'instant de début) au début de
/// l'attente puis toutes les ~5 s, et `verrou_pris` une fois le verrou obtenu
/// après une attente — l'attente est ainsi visible dans l'interface sans
/// flot de lignes. Surveille `etat.annule()` pendant l'attente.
///
/// `Err` signale une impossibilité de poser le verrou (dossier inutilisable,
/// erreur flock inattendue) : l'appelant journalise une remarque et poursuit
/// sans coordination, plutôt que de faire échouer l'opération. `Annule`
/// signale une annulation pendant l'attente.
pub fn acquerir(etat: &Etat, chemin: &Path, genre: Genre) -> Result<Acquisition, String> {
    if etat.annule() {
        return Ok(Acquisition::Annule);
    }
    let dossier = dossier().map_err(|e| format!("dossier de verrous inutilisable : {}", e))?;
    let fichier = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false) // jamais de contenu utile : ne pas toucher à un fichier peut-être verrouillé par un autre
        .open(dossier.join(format!("{:016x}.verrou", cle(chemin))))
        .map_err(|e| format!("fichier de verrou inaccessible : {}", e))?;
    // Tentative immédiate : pas d'événement si le verrou est libre.
    if essayer(&fichier, genre).map_err(|e| format!("flock : {}", e))? {
        return Ok(Acquisition::Acquis(Verrou { fichier }));
    }
    // Attente visible : une annonce au départ, puis périodiquement. L'instant
    // de début est capturé UNE fois : l'interface calcule la durée écoulée à
    // partir de lui (le recalculer à chaque ré-annonce donnerait une durée en
    // dents de scie).
    let debut = maintenant();
    let annonce = |etat: &Etat| {
        etat.emettre(
            Obj::new()
                .s("t", "attente_verrou")
                .s("chemin", &chemin.to_string_lossy())
                .n("debut", debut)
                .fin(),
        );
    };
    annonce(etat);
    let mut derniere_annonce = Instant::now();
    loop {
        thread::sleep(SOMMEIL);
        if etat.annule() {
            return Ok(Acquisition::Annule);
        }
        match essayer(&fichier, genre) {
            Ok(true) => {
                etat.emettre(
                    Obj::new()
                        .s("t", "verrou_pris")
                        .s("chemin", &chemin.to_string_lossy())
                        .fin(),
                );
                return Ok(Acquisition::Acquis(Verrou { fichier }));
            }
            Ok(false) => {
                if derniere_annonce.elapsed() >= PERIODE_ANNONCE {
                    annonce(etat);
                    derniere_annonce = Instant::now();
                }
            }
            Err(e) => return Err(format!("flock : {}", e)),
        }
    }
}
