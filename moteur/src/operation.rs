//! Copie, déplacement et revérification.

use crate::empreinte::Algo;
use crate::etat::{maintenant, Etat, Fichier};
use crate::json::{self, Obj};
use crate::systeme::{self, Genre, Stockage};
use std::collections::HashMap;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering::*};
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
    matches!(e.raw_os_error(), Some(5 | 6 | 11 | 19 | 100 | 101 | 103 | 104 | 107 | 110 | 112 | 113 | 116))
        || matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted | io::ErrorKind::NotConnected)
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
        (Some(b'*'), _) => correspond(&motif[1..], nom) || (!nom.is_empty() && correspond(motif, &nom[1..])),
        (Some(b'?'), Some(_)) => correspond(&motif[1..], &nom[1..]),
        (Some(a), Some(b)) if a == b => correspond(&motif[1..], &nom[1..]),
        _ => false,
    }
}

fn temporaire(dst: &Path) -> PathBuf {
    let nom = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dst.with_file_name(format!(".{}.mimicopy-tmp", nom))
}

fn nom_libre(dossier: &Path, nom: &str, est_dossier: bool) -> PathBuf {
    let (base, ext) = match nom.rfind('.') {
        Some(i) if !est_dossier && i > 0 => (&nom[..i], &nom[i..]),
        _ => (nom, ""),
    };
    let mut n = 2;
    loop {
        let p = dossier.join(format!("{} ({}){}", base, n, ext));
        if fs::symlink_metadata(&p).is_err() {
            return p;
        }
        n += 1;
    }
}

impl Ctx {
    fn algo(&self) -> Algo {
        if self.algo.load(Relaxed) == 1 { Algo::Sha256 } else { Algo::B2 }
    }

    fn exclu(&self, nom: &str) -> bool {
        self.cfg.exclusions.iter().any(|m| correspond(m.as_bytes(), nom.as_bytes()))
    }

    /// Réessaie après une coupure réseau ou un téléphone débranché, tant que
    /// le délai maximum n'est pas dépassé.
    fn avec_reprise<T>(&self, chemins: &[&Path], mut f: impl FnMut() -> Result<T, Erreur>) -> Result<T, String> {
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
                        Obj::new().s("t", "attente_reseau").s("erreur", &e.to_string()).s("chemin", &chemins[0].to_string_lossy()).fin(),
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
                        let accessibles = chemins.iter().all(|p| p.parent().map_or(true, |d| fs::metadata(d).is_ok()));
                        if accessibles {
                            break;
                        }
                    }
                    self.etat.attente_depuis.store(0, SeqCst);
                }
            }
        }
    }

    fn lire_dans<W: FnMut(&[u8]) -> Result<(), Erreur>>(&self, entree: &mut File, slot: usize, verif: bool, compte: &mut u64, mut ecrire: W) -> Result<(), Erreur> {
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
            if verif { &e.verif_faits } else { &e.copie_faits }.fetch_add(n as u64, Relaxed);
            e.limiter(n as u64);
        }
    }

    fn occuper(&self, slot: usize, nom: &Path, taille: u64) {
        let n = nom.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        *self.etat.emplacements[slot].fichier.lock().unwrap() = Some((n, taille));
        self.etat.emplacements[slot].fait.store(0, Relaxed);
    }

    fn liberer(&self, slot: usize) {
        *self.etat.emplacements[slot].fichier.lock().unwrap() = None;
    }

    /// Copie un fichier en calculant l'empreinte de la source au passage.
    pub fn copier(&self, slot: usize, src: &Path, dst: &Path, taille: u64) -> Result<String, String> {
        self.occuper(slot, src, taille);
        let r = self.avec_reprise(&[src, dst], || {
            self.etat.emplacements[slot].fait.store(0, Relaxed);
            let mut compte = 0u64;
            let cible = if self.direct { dst.to_path_buf() } else { temporaire(dst) };
            let r = (|| -> Result<String, Erreur> {
                let mut entree = File::open(src)?;
                let meta = entree.metadata()?;
                if self.direct && fs::symlink_metadata(dst).is_ok() {
                    fs::remove_file(dst)?;
                }
                let mut sortie = OpenOptions::new().write(true).create(true).truncate(true).open(&cible)?;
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
                    fs::rename(&cible, dst)?;
                }
                Ok(h.hex())
            })();
            if r.is_err() {
                self.etat.copie_faits.fetch_sub(compte, Relaxed);
                let _ = fs::remove_file(&cible);
            }
            r
        });
        self.liberer(slot);
        r
    }

    /// Relit un fichier et renvoie son empreinte.
    pub fn relire(&self, slot: usize, p: &Path, taille: u64) -> Result<String, String> {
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
            self.etat.emplacements[slot].fait.fetch_add(n as u64, Relaxed);
        }
    }

    /// Un fichier existe déjà (ou un reste de copie interrompue). On compare
    /// pour savoir s'il est identique, interrompu, abîmé ou vraiment différent.
    /// Renvoie None si rien n'est à copier, sinon le résultat de la copie.
    fn analyser(&self, slot: usize, i: usize, src: &Path, dst: &Path, taille: u64) -> Option<Result<String, String>> {
        let e = self.etat;
        let tmp = temporaire(dst);
        let (candidat, est_tmp) = match fs::metadata(dst) {
            Ok(m) if m.is_file() => (dst.to_path_buf(), false),
            _ if fs::metadata(&tmp).map(|m| m.is_file()).unwrap_or(false) => (tmp.clone(), true),
            _ => return Some(self.copier(slot, src, dst, taille)),
        };
        let mc = fs::metadata(&candidat).ok()?;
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

        match resultat {
            // Identique : rien à copier, la comparaison vaut vérification.
            Some((h, _)) if lc == taille => {
                if est_tmp && fs::rename(&tmp, dst).is_err() {
                    return Some(self.copier(slot, src, dst, taille));
                }
                let hex = h.0.hex();
                marquer("verifie", "déjà identique : rien à recopier".into(), Some(hex));
                e.verif_faits.fetch_add(taille, Relaxed);
                e.fichiers_copies.fetch_add(1, Relaxed);
                e.fichiers_verifies.fetch_add(1, Relaxed);
                e.evenement_fichier(i);
                None
            }
            // Copie interrompue : on reprend à la fin du fichier présent.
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
                let _ = fs::remove_file(&tmp);
                Some(self.copier(slot, src, dst, taille))
            }
            // Un autre fichier qui porte le même nom : politique choisie.
            None => {
                let garder = match self.cfg.conflit_different.as_str() {
                    "ecraser" => false,
                    "renommer" => {
                        let nom = dst.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        let nouveau = nom_libre(dst.parent().unwrap_or(Path::new("/")), &nom, false);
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
                    marquer("garde", "fichier différent déjà présent, laissé tel quel".into(), None);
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
    fn reprendre(&self, slot: usize, src: &Path, dst: &Path, partiel: &Path, est_tmp: bool, deja: u64, taille: u64,
                 mut h: crate::empreinte::Empreinte) -> Result<String, String> {
        use std::io::{Seek, SeekFrom};
        self.occuper(slot, src, taille);
        self.etat.emplacements[slot].fait.store(deja, Relaxed);
        let mut compte = 0u64;
        let r = (|| -> Result<String, Erreur> {
            let mut entree = File::open(src)?;
            let meta = entree.metadata()?;
            entree.seek(SeekFrom::Start(deja))?;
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
                fs::rename(partiel, dst)?;
            }
            Ok(h.hex())
        })();
        self.liberer(slot);
        match r {
            Ok(x) => Ok(x),
            Err(Erreur::Annule) => {
                self.etat.copie_faits.fetch_sub(compte + deja, Relaxed);
                Err("annulé".into())
            }
            Err(Erreur::Io(x)) => {
                // La reprise a échoué : on refait une copie complète.
                self.etat.copie_faits.fetch_sub(compte + deja, Relaxed);
                let _ = x;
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
}

fn mtime(p: &Path) -> i64 {
    fs::metadata(p).map(|m| m.mtime()).unwrap_or(0)
}

impl Ctx {
    fn planifier_fichier(&self, src: &Path, dst: &Path, taille: u64, tx: &std::sync::mpsc::Sender<usize>) {
        let e = self.etat;
        let intelligent = self.cfg.conflit == "intelligent";
        let mut analyse = intelligent && fs::metadata(temporaire(dst)).map(|m| m.is_file()).unwrap_or(false);
        if let Ok(md) = fs::symlink_metadata(dst) {
            if let Ok(ms) = fs::metadata(src) {
                if ms.dev() == md.dev() && ms.ino() == md.ino() {
                    e.remarque(format!("Source et destination identiques : {}", src.display()));
                    return;
                }
            }
            if md.is_dir() {
                e.remarque(format!("Un dossier porte déjà ce nom : {}", dst.display()));
                return;
            }
            match self.cfg.conflit.as_str() {
                "ecraser" => {}
                "intelligent" => analyse = md.is_file(),
                "recent" => {
                    // tolérance de 2 s : les clés FAT arrondissent les dates
                    if mtime(src) <= mtime(dst) + 2 {
                        e.sautes.fetch_add(1, Relaxed);
                        return;
                    }
                }
                _ => {
                    e.sautes.fetch_add(1, Relaxed);
                    return;
                }
            }
        }
        let idx = e.ajouter_fichier(Fichier {
            src: src.into(),
            dst: dst.into(),
            taille,
            h_src: None,
            h_dst: None,
            etat: "prevu", analyse,
            message: String::new(),
        });
        e.total.fetch_add(taille, Relaxed);
        e.fichiers_total.fetch_add(1, Relaxed);
        let _ = tx.send(idx);
    }

    fn parcourir(&self, src: &Path, dst: &Path, plan: &mut Plan, tx: &std::sync::mpsc::Sender<usize>) {
        let e = self.etat;
        if e.annule() {
            return;
        }
        if let Err(x) = fs::create_dir_all(dst) {
            e.remarque(format!("Impossible de créer le dossier {} : {}", dst.display(), message_io(&x)));
            return;
        }
        plan.dossiers.push((src.into(), dst.into()));
        let mut entrees: Vec<_> = match fs::read_dir(src) {
            Ok(r) => r.filter_map(|x| x.ok()).collect(),
            Err(x) => {
                e.remarque(format!("Dossier illisible {} : {}", src.display(), message_io(&x)));
                return;
            }
        };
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
                Ok(m) if m.is_file() => self.planifier_fichier(&s, &d, m.len(), tx),
                Ok(m) if m.file_type().is_symlink() => plan.liens.push((s, d)),
                Ok(_) => e.remarque(format!("Fichier spécial ignoré : {}", s.display())),
                Err(x) => e.remarque(format!("Illisible {} : {}", s.display(), message_io(&x))),
            }
        }
    }
}

// ------------------------------------------------------------- historique --

pub fn ecrire_historique(ctx: &Ctx, resultat: &str, supprimes: &[String]) -> PathBuf {
    let e = ctx.etat;
    let cfg = &ctx.cfg;
    let _ = fs::create_dir_all(&cfg.historique);
    let chemin = cfg.historique.join(format!("{}.json", cfg.id));
    let fichiers: Vec<String> = e.fichiers.lock().unwrap().iter().map(|f| f.json()).collect();
    let ech: Vec<String> = e.echantillons.lock().unwrap().iter().map(|(t, v)| format!("[{},{}]", t, v)).collect();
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
            "sans_empreinte" => sans += 1,
            "modifie" => modifies += 1,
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
    let fin = if resultat == "en_cours" { "null".to_string() } else { maintenant().to_string() };
    let doc = Obj::new()
        .n("version", 1)
        .s("id", &cfg.id)
        .s("type", type_op)
        .n("debut", e.debut_epoch)
        .brut("fin", &fin)
        .n("duree", e.debut.elapsed().as_secs())
        .s("dest", &cfg.dest.to_string_lossy())
        .brut("sources", &json::liste_chaines(cfg.sources.iter().map(|p| p.to_string_lossy().into_owned())))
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
        (v[i].src.clone(), v[i].dst.clone(), v[i].taille, v[i].analyse)
    };
    if let Some(parent) = dst.parent() {
        let _ = fs::create_dir_all(parent);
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
                    v[i].etat = if verif_seule { "corrompu" } else { "echec_verif" };
                    v[i].message = "empreinte différente".into();
                    e.erreurs.fetch_add(1, Relaxed);
                }
            }
            Err(m) if m == "annulé" => return,
            Err(m) => {
                v[i].etat = if verif_seule { "illisible" } else { "echec_verif" };
                v[i].message = m;
                e.erreurs.fetch_add(1, Relaxed);
            }
        }
    }
    e.evenement_fichier(i);
}

fn indices(ctx: &Ctx, etats: &[&str]) -> Vec<usize> {
    ctx.etat.fichiers.lock().unwrap().iter().enumerate().filter(|(_, f)| etats.contains(&f.etat)).map(|(i, _)| i).collect()
}

fn lancer_verification(ctx: &'static Ctx, n: usize, liste: Vec<usize>) {
    let (tx, rx) = channel();
    for i in liste {
        let _ = tx.send(i);
    }
    drop(tx);
    pool(ctx, n, rx, travail_verif);
}

fn fin(ctx: &'static Ctx, resultat: &str, supprimes: &[String], rapporteur: thread::JoinHandle<()>) -> i32 {
    let e = ctx.etat;
    e.fini.store(true, SeqCst);
    let _ = rapporteur.join();
    let hist = ecrire_historique(ctx, resultat, supprimes);
    let v = e.fichiers.lock().unwrap();
    let compte = |etats: &[&str]| v.iter().filter(|f| etats.contains(&f.etat)).count() as u64;
    let echecs: Vec<String> = v
        .iter()
        .filter(|f| matches!(f.etat, "echec_copie" | "echec_verif" | "corrompu" | "illisible"))
        .take(200)
        .map(|f| f.json())
        .collect();
    e.emettre(
        Obj::new()
            .s("t", "fin")
            .s("resultat", resultat)
            .n("verifies", compte(&["verifie", "corrige"]))
            .n("corriges", compte(&["corrige"]))
            .n("echecs", compte(&["echec_copie", "echec_verif", "illisible"]))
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
            .brut("remarques", &json::liste_chaines(e.remarques.lock().unwrap().iter()))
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
        _ => return erreur_fatale(&format!("La destination n'est pas un dossier accessible : {}", cfg.dest.display())),
    };
    let mut cfg = cfg;
    cfg.dest = dest.clone();
    let st_dest = systeme::stockage(&dest);
    let genres: Vec<Genre> = cfg.sources.iter().map(|s| systeme::stockage(s).genre).collect();
    let mtp = st_dest.genre == Genre::Mtp || genres.contains(&Genre::Mtp);
    let reseau = st_dest.genre != Genre::Local || genres.iter().any(|g| *g != Genre::Local);
    let fils = if mtp { 1 } else if cfg.fils > 0 { cfg.fils } else if reseau { 4 } else { 2 };
    let strict = cfg.strict || st_dest.amovible || st_dest.genre == Genre::Partage;
    let etat = Etat::new(fils);
    etat.changer_limite(cfg.limite);
    let st_dest_genre = st_dest.genre;
    etat.emettre(
        Obj::new()
            .s("t", "debut")
            .s("id", &cfg.id)
            .s("mode", if cfg.mode == Mode::Deplacer { "deplacer" } else { "copier" })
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
                etat.remarque(format!("Introuvable : {}", s.display()));
                continue;
            };
            let Some(nom) = s.file_name() else { continue };
            let meme_dossier = s.parent().and_then(|p| fs::canonicalize(p).ok()).map_or(false, |p| p == dest);
            let dossier = m.is_dir();
            if meme_dossier && cfg.mode == Mode::Deplacer {
                etat.remarque(format!("Déjà dans la destination : {}", s.display()));
                continue;
            }
            if dossier {
                if let Ok(c) = fs::canonicalize(s) {
                    if dest.starts_with(&c) {
                        etat.remarque(format!("Impossible de copier un dossier dans lui-même : {}", s.display()));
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
            elements.push(Element { src: s.clone(), dst, dossier, lien: m.file_type().is_symlink() });
        }
    }
    let mut annule_question = false;
    if !conflits.is_empty() && cfg.conflit == "demander" {
        let exemples: Vec<String> = conflits
            .iter()
            .take(5)
            .map(|&i| {
                let el = &elements[i];
                let ms = fs::metadata(&el.src).ok();
                let md = fs::metadata(&el.dst).ok();
                Obj::new()
                    .s("nom", &el.dst.file_name().unwrap_or_default().to_string_lossy())
                    .b("dossier", el.dossier)
                    .n("taille_src", ms.as_ref().map_or(0, |m| m.len()))
                    .n("taille_dst", md.as_ref().map_or(0, |m| m.len()))
                    .n("date_src", ms.as_ref().map_or(0, |m| m.mtime().max(0) as u64))
                    .n("date_dst", md.as_ref().map_or(0, |m| m.mtime().max(0) as u64))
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
        }
        cfg.conflit = r;
    }
    if let Some((a, b)) = cfg.conflit.clone().split_once(':') {
        cfg.conflit = a.to_string();
        cfg.conflit_different = b.to_string();
    }
    if !matches!(cfg.conflit_different.as_str(), "ignorer" | "recent" | "ecraser" | "renommer") {
        cfg.conflit_different = "renommer".into();
    }
    if !matches!(cfg.conflit.as_str(), "ignorer" | "recent" | "ecraser" | "renommer" | "intelligent") {
        cfg.conflit = "ignorer".into();
    }
    if cfg.conflit == "renommer" {
        a_renommer.extend(conflits.iter().copied());
    }
    for i in a_renommer {
        let el = &mut elements[i];
        let nom = el.dst.file_name().unwrap_or_default().to_string_lossy().into_owned();
        el.dst = nom_libre(&dest, &nom, el.dossier);
    }

    let algo = AtomicU8::new(code_algo(cfg.algo));
    let ctx: &'static Ctx = Box::leak(Box::new(Ctx {
        direct: st_dest_genre == Genre::Mtp,
        dest: st_dest,
        reseau,
        strict,
        etat,
        algo,
        cfg,
    }));
    let cfg = &ctx.cfg;
    let rapporteur = etat.lancer_rapporteur(reseau, Box::new(move |r| {
        ecrire_historique(ctx, r, &[]);
    }));
    if annule_question {
        return fin(ctx, "annule", &[], rapporteur);
    }

    // --- déplacement sur le même disque : un simple renommage -------------
    if cfg.mode == Mode::Deplacer && ctx.dest.genre == Genre::Local {
        let dev_dest = fs::metadata(&dest).map(|m| m.dev()).ok();
        elements.retain(|el| {
            let meme = fs::symlink_metadata(&el.src).map(|m| m.dev()).ok() == dev_dest;
            if meme && fs::symlink_metadata(&el.dst).is_err() && fs::rename(&el.src, &el.dst).is_ok() {
                let taille = fs::symlink_metadata(&el.dst).map(|m| if m.is_file() { m.len() } else { 0 }).unwrap_or(0);
                let i = etat.ajouter_fichier(Fichier {
                    src: el.src.clone(),
                    dst: el.dst.clone(),
                    taille,
                    h_src: None,
                    h_dst: None,
                    etat: "deplace_direct", analyse: false,
                    message: "même disque : déplacé sans copie".into(),
                });
                etat.evenement_fichier(i);
                return false;
            }
            true
        });
    }

    // --- planification (en parallèle de la copie) -------------------------
    let (tx, rx) = channel::<usize>();
    let liste = cfg.liste.clone();
    let planificateur = thread::spawn(move || {
        let mut plan = Plan { liens: Vec::new(), dossiers: Vec::new() };
        let e = ctx.etat;
        if let Some(l) = liste {
            match fs::read_to_string(&l) {
                Ok(c) => {
                    for ligne in c.lines() {
                        let Some((s, d)) = ligne.split_once('\t') else { continue };
                        let (s, d) = (PathBuf::from(s), PathBuf::from(d));
                        match fs::metadata(&s) {
                            Ok(m) if m.is_file() => {
                                let i = e.ajouter_fichier(Fichier {
                                    src: s,
                                    dst: d,
                                    taille: m.len(),
                                    h_src: None,
                                    h_dst: None,
                                    etat: "prevu", analyse: false,
                                    message: String::new(),
                                });
                                e.total.fetch_add(m.len(), Relaxed);
                                e.fichiers_total.fetch_add(1, Relaxed);
                                let _ = tx.send(i);
                            }
                            _ => e.remarque(format!("Introuvable : {}", s.display())),
                        }
                    }
                }
                Err(x) => e.remarque(format!("Liste illisible : {}", x)),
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
                    ctx.planifier_fichier(&el.src, &el.dst, taille, &tx);
                }
            }
        }
        e.plan_fini.store(true, SeqCst);
        (plan, elements)
    });

    etat.phase("copie");
    pool(ctx, fils, rx, travail_copie);
    let (plan, elements) = planificateur.join().unwrap_or_else(|_| (Plan { liens: vec![], dossiers: vec![] }, vec![]));
    if etat.annule() {
        return fin(ctx, "annule", &[], rapporteur);
    }

    // --- liens symboliques ------------------------------------------------
    let mut liens_faits = Vec::new();
    for (s, d) in &plan.liens {
        if !ctx.dest.posix {
            etat.remarque(format!("Lien symbolique non copié ({} ne les gère pas) : {}", ctx.dest.fstype, s.display()));
            continue;
        }
        if fs::symlink_metadata(d).is_ok() {
            if ctx.cfg.conflit != "ecraser" {
                etat.sautes.fetch_add(1, Relaxed);
                continue;
            }
            let _ = fs::remove_file(d);
        }
        match fs::read_link(s).and_then(|cible| std::os::unix::fs::symlink(cible, d)) {
            Ok(_) => liens_faits.push(s.clone()),
            Err(x) => etat.remarque(format!("Lien non copié {} : {}", s.display(), message_io(&x))),
        }
    }

    // --- écriture sur le disque, vérification -----------------------------
    ctx.synchroniser();
    #[cfg(debug_assertions)]
    if let Ok(nom) = std::env::var("CS_TEST_CORROMPRE") {
        // Test uniquement (version de débogage) : abîme une copie pour
        // vérifier que la vérification et la nouvelle copie fonctionnent.
        for f in etat.fichiers.lock().unwrap().iter() {
            if f.dst.file_name().map_or(false, |n| n.to_string_lossy() == nom) {
                if let Ok(mut d) = fs::read(&f.dst) {
                    if let Some(o) = d.first_mut() {
                        *o ^= 0xff;
                    }
                    let _ = fs::write(&f.dst, d);
                }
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
        let (src, dst, taille) = {
            let v = etat.fichiers.lock().unwrap();
            (v[i].src.clone(), v[i].dst.clone(), v[i].taille)
        };
        let mut reussi = false;
        for _ in 0..ctx.cfg.essais {
            if etat.annule() {
                break;
            }
            let Ok(h) = ctx.copier(0, &src, &dst, taille) else { continue };
            #[cfg(debug_assertions)]
            if std::env::var("CS_TEST_TOUJOURS").is_ok() {
                if let Ok(mut d) = fs::read(&dst) {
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
        if !reussi && fs::symlink_metadata(&dst).is_ok() {
            // La copie fautive ne doit pas passer pour bonne.
            let mut v = etat.fichiers.lock().unwrap();
            if v[i].etat == "echec_verif" {
                if ctx.direct {
                    let _ = fs::remove_file(&dst);
                    v[i].message = format!("{} ; copie fautive supprimée", v[i].message);
                } else {
                    let marque = PathBuf::from(format!("{}.echec-verification", dst.display()));
                    if fs::rename(&dst, &marque).is_ok() {
                        v[i].message = format!("{} ; copie fautive renommée en {}", v[i].message, marque.display());
                    }
                }
            }
        }
        etat.evenement_fichier(i);
    }

    // --- empreintes enregistrées dans les attributs des fichiers -----------
    if !ctx.direct {
        let v = etat.fichiers.lock().unwrap();
        let mut refus = 0;
        let mut essais = 0;
        for f in v.iter().filter(|f| matches!(f.etat, "verifie" | "corrige")) {
            if let (Some(h), Ok(m)) = (&f.h_src, fs::metadata(&f.dst)) {
                essais += 1;
                if !systeme::ecrire_attribut(&f.dst, &format!("{}:{}:{}:{}", ctx.cfg.algo.nom(), h, m.len(), m.mtime())) {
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
        for f in v.iter().filter(|f| matches!(f.etat, "verifie" | "corrige")) {
            let _ = fs::remove_file(&f.src);
        }
        for s in liens_faits {
            let _ = fs::remove_file(s);
        }
        for (s, _) in plan.dossiers.iter().rev() {
            let _ = fs::remove_dir(s); // échoue sans rien faire s'il reste des fichiers
        }
    }

    // --- miroir : ce qui n'existe plus dans la source -----------------------
    let mut supprimes: Vec<String> = Vec::new();
    if ctx.cfg.miroir {
        etat.phase("miroir");
        let mut a_supprimer: Vec<PathBuf> = Vec::new();
        for el in elements.iter().filter(|el| el.dossier) {
            collecter_miroir(ctx, &el.src, &el.dst, &mut a_supprimer);
        }
        if !a_supprimer.is_empty() {
            let reponse = if ctx.cfg.miroir_confirme {
                "oui".to_string()
            } else {
                let liste: Vec<String> = a_supprimer.iter().take(1000).map(|p| p.to_string_lossy().into_owned()).collect();
                let q = Obj::new()
                    .s("t", "question")
                    .s("q", "miroir")
                    .n("n", a_supprimer.len() as u64)
                    .brut("liste", &json::liste_chaines(liste.iter()))
                    .fin();
                etat.demander(q, "miroir", "non")
            };
            if reponse == "oui" {
                for p in &a_supprimer {
                    let r = if fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false) {
                        fs::remove_dir_all(p)
                    } else {
                        fs::remove_file(p)
                    };
                    match r {
                        Ok(_) => supprimes.push(p.to_string_lossy().into_owned()),
                        Err(x) => etat.remarque(format!("Non supprimé (miroir) {} : {}", p.display(), message_io(&x))),
                    }
                }
            } else {
                etat.remarque(format!("Miroir : {} élément(s) en trop laissé(s) dans la destination", a_supprimer.len()));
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
            if fs::write(&p, texte).is_err() {
                etat.remarque("Le fichier d'empreintes n'a pas pu être écrit.".into());
            }
        }
    }

    ctx.synchroniser();
    let erreurs = !indices(ctx, &["echec_copie", "echec_verif"]).is_empty();
    fin(ctx, if erreurs { "erreurs" } else { "ok" }, &supprimes, rapporteur)
}

fn collecter_miroir(ctx: &Ctx, src: &Path, dst: &Path, out: &mut Vec<PathBuf>) {
    let Ok(r) = fs::read_dir(dst) else { return };
    let mut entrees: Vec<_> = r.filter_map(|x| x.ok()).collect();
    entrees.sort_by_key(|x| x.file_name());
    for ent in entrees {
        let nom = ent.file_name();
        let n = nom.to_string_lossy();
        if ctx.exclu(&n) || n.ends_with(".mimicopy-tmp") || n.ends_with(".cs-tmp") || n.ends_with(".echec-verification") {
            continue;
        }
        let (s, d) = (src.join(&nom), ent.path());
        match (fs::symlink_metadata(&s), fs::symlink_metadata(&d)) {
            (Err(_), _) => out.push(d),
            (Ok(ms), Ok(md)) if ms.is_dir() && md.is_dir() => collecter_miroir(ctx, &s, &d, out),
            _ => {}
        }
    }
}

// --------------------------------------------------------- revérification --

fn verifier(cfg: Config) -> i32 {
    // Algorithme et empreinte attendus : fichier fourni, sinon attribut.
    let mut attendus: HashMap<PathBuf, (Algo, String)> = HashMap::new();
    if let Some(a) = &cfg.attendu {
        if let Ok(c) = fs::read_to_string(a) {
            for l in c.lines() {
                let mut p = l.splitn(3, '\t');
                if let (Some(al), Some(h), Some(ch)) = (p.next(), p.next(), p.next()) {
                    if let Some(al) = Algo::depuis(al) {
                        attendus.insert(PathBuf::from(ch), (al, h.to_string()));
                    }
                }
            }
        }
    }
    let attendus_cles: Vec<PathBuf> = attendus.keys().cloned().collect();
    let etat = Etat::new(cfg.fils.max(1));
    let premier = cfg.sources.first().cloned().or_else(|| attendus_cles.first().cloned()).unwrap_or_else(|| PathBuf::from("/"));
    let st = systeme::stockage(&premier);
    let reseau = st.genre != Genre::Local;
    let fils = if st.genre == Genre::Mtp { 1 } else { cfg.fils.max(1) };
    let algo = AtomicU8::new(code_algo(cfg.algo));
    let ctx: &'static Ctx = Box::leak(Box::new(Ctx { dest: st, reseau, strict: true, direct: true, etat, algo, cfg }));
    etat.emettre(Obj::new().s("t", "debut").s("id", &ctx.cfg.id).s("mode", "verifier").b("strict", true).n("fils", fils as u64).fin());
    let rapporteur = etat.lancer_rapporteur(reseau, Box::new(move |r| {
        ecrire_historique(ctx, r, &[]);
    }));
    etat.phase("preparation");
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
            etat.remarque(format!("Introuvable : {}", p.display()));
            continue;
        };
        if m.is_dir() {
            if let Ok(r) = fs::read_dir(&p) {
                let mut v: Vec<PathBuf> = r.filter_map(|x| x.ok()).map(|x| x.path()).collect();
                v.sort();
                v.reverse();
                pile.extend(v);
            }
            continue;
        }
        if !m.is_file() {
            continue;
        }
        let nom = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if nom.starts_with("empreintes-") || nom.ends_with(".mimicopy-tmp") {
            continue;
        }
        let mut f = Fichier { src: p.clone(), dst: p.clone(), taille: m.len(), h_src: None, h_dst: None, etat: "prevu", analyse: false, message: String::new() };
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
                f.etat = "sans_empreinte";
                let i = etat.ajouter_fichier(f);
                etat.evenement_fichier(i);
            }
            Some(_) if f.etat == "modifie" => {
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
        let liste: Vec<usize> = a_verifier.iter().filter(|(_, a)| *a == algo).map(|(i, _)| *i).collect();
        if liste.is_empty() {
            continue;
        }
        ctx.algo.store(code_algo(algo), SeqCst);
        lancer_verification(ctx, fils, liste);
        if etat.annule() {
            return fin(ctx, "annule", &[], rapporteur);
        }
    }
    let probleme = !indices(ctx, &["corrompu", "illisible"]).is_empty();
    fin(ctx, if probleme { "erreurs" } else { "ok" }, &[], rapporteur)
}
