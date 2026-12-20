//! Accès au système : attributs étendus, cache, synchronisation, montages,
//! réseau. Tout passe par la bibliothèque C standard, sans dépendance.

use std::ffi::CString;
use std::fs;
use std::os::raw::{c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

extern "C" {
    fn setxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_void,
        size: usize,
        flags: c_int,
    ) -> c_int;
    fn getxattr(path: *const c_char, name: *const c_char, value: *mut c_void, size: usize)
        -> isize;
    fn posix_fadvise(fd: c_int, offset: i64, len: i64, advice: c_int) -> c_int;
    fn syncfs(fd: c_int) -> c_int;
}

const POSIX_FADV_DONTNEED: c_int = 4;
pub const ATTRIBUT: &str = "user.mimicopy";
const ANCIEN_ATTRIBUT: &str = "user.copie_securisee"; // version 2.0

fn cchemin(p: &Path) -> Option<CString> {
    CString::new(p.as_os_str().as_bytes()).ok()
}

pub fn ecrire_attribut(p: &Path, valeur: &str) -> bool {
    let (Some(c), Ok(n)) = (cchemin(p), CString::new(ATTRIBUT)) else {
        return false;
    };
    unsafe {
        setxattr(
            c.as_ptr(),
            n.as_ptr(),
            valeur.as_ptr() as *const c_void,
            valeur.len(),
            0,
        ) == 0
    }
}

pub fn lire_attribut(p: &Path) -> Option<String> {
    let c = cchemin(p)?;
    for nom in [ATTRIBUT, ANCIEN_ATTRIBUT] {
        let n = CString::new(nom).ok()?;
        let mut buf = vec![0u8; 512];
        let r = unsafe {
            getxattr(
                c.as_ptr(),
                n.as_ptr(),
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
            )
        };
        if r > 0 {
            buf.truncate(r as usize);
            return String::from_utf8(buf).ok();
        }
    }
    None
}

/// Retire un fichier du cache mémoire pour que la relecture vienne du disque.
pub fn oublier_cache(f: &fs::File) {
    unsafe {
        posix_fadvise(f.as_raw_fd(), 0, 0, POSIX_FADV_DONTNEED);
    }
}

/// Écrit sur le disque toutes les données en attente du système de fichiers
/// qui contient `p`.
pub fn synchroniser(p: &Path) {
    if let Ok(f) = fs::File::open(p) {
        unsafe {
            syncfs(f.as_raw_fd());
        }
    }
}

// ---------------------------------------------------------------- montages --

#[derive(Clone, Debug)]
pub struct Montage {
    pub point: PathBuf,
    pub fstype: String,
    pub source: String,
}

fn desechapper(s: &str) -> String {
    // mountinfo code les espaces et autres caractères en \ooo
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 4 <= b.len() {
            if let Ok(v) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 4]).unwrap_or(""), 8)
            {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn montage_de(p: &Path) -> Option<Montage> {
    let contenu = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let mut meilleur: Option<Montage> = None;
    for ligne in contenu.lines() {
        let champs: Vec<&str> = ligne.split(' ').collect();
        let Some(sep) = champs.iter().position(|c| *c == "-") else {
            continue;
        };
        if champs.len() < 5 || champs.len() < sep + 3 {
            continue;
        }
        let point = PathBuf::from(desechapper(champs[4]));
        if !p.starts_with(&point) {
            continue;
        }
        let plus_long = meilleur
            .as_ref()
            .is_none_or(|m| point.as_os_str().len() >= m.point.as_os_str().len());
        if plus_long {
            meilleur = Some(Montage {
                point,
                fstype: champs[sep + 1].to_string(),
                source: desechapper(champs[sep + 2]),
            });
        }
    }
    meilleur
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Genre {
    Local,
    Partage, // SMB, NFS, SFTP… : le serveur renvoie vraiment les données
    Cloud,   // pCloud, Google Drive, rclone… : souvent une copie locale en cache
    Mtp,     // téléphone, appareil photo
}

impl Genre {
    pub fn nom(self) -> &'static str {
        match self {
            Genre::Local => "local",
            Genre::Partage => "partage",
            Genre::Cloud => "cloud",
            Genre::Mtp => "mtp",
        }
    }
    #[allow(dead_code)]
    pub fn reseau(self) -> bool {
        matches!(self, Genre::Partage | Genre::Cloud)
    }
}

#[derive(Clone, Debug)]
pub struct Stockage {
    pub genre: Genre,
    pub fstype: String,
    pub posix: bool,
    pub amovible: bool,
}

fn gvfs_genre(p: &Path) -> Option<Genre> {
    let s = p.to_string_lossy();
    let i = s.find("/gvfs/")?;
    if !s.starts_with("/run/user/") {
        return None;
    }
    let reste = &s[i + 6..];
    Some(
        if reste.starts_with("mtp:") || reste.starts_with("gphoto2:") {
            Genre::Mtp
        } else if reste.starts_with("google-drive:") || reste.starts_with("onedrive:") {
            Genre::Cloud
        } else {
            Genre::Partage
        },
    )
}

fn amovible(p: &Path, m: &Option<Montage>) -> bool {
    let s = p.to_string_lossy();
    if s.starts_with("/media/") || s.starts_with("/run/media/") {
        return true;
    }
    let Some(m) = m else { return false };
    let Some(nom) = m.source.strip_prefix("/dev/") else {
        return false;
    };
    let base = PathBuf::from("/sys/class/block").join(nom);
    if let Ok(reel) = fs::canonicalize(&base) {
        if reel.to_string_lossy().contains("/usb") {
            return true;
        }
        let disque = if reel.join("partition").exists() {
            reel.parent().map(|x| x.to_path_buf())
        } else {
            Some(reel)
        };
        if let Some(d) = disque {
            if fs::read_to_string(d.join("removable"))
                .map(|v| v.trim() == "1")
                .unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

pub fn stockage(p: &Path) -> Stockage {
    let m = montage_de(p);
    let fstype = m.as_ref().map(|m| m.fstype.clone()).unwrap_or_default();
    let genre = gvfs_genre(p).unwrap_or_else(|| {
        let t = fstype.as_str();
        if t.starts_with("nfs")
            || matches!(
                t,
                "cifs"
                    | "smb3"
                    | "smbfs"
                    | "9p"
                    | "afs"
                    | "ceph"
                    | "glusterfs"
                    | "fuse.sshfs"
                    | "davfs"
                    | "fuse.davfs2"
            )
        {
            Genre::Partage
        } else if t == "fuse" || (t.starts_with("fuse.") && t != "fuse.gvfsd-fuse") {
            Genre::Cloud
        } else {
            Genre::Local
        }
    });
    let non_posix = matches!(
        fstype.as_str(),
        "vfat"
            | "msdos"
            | "exfat"
            | "ntfs"
            | "ntfs3"
            | "fuseblk"
            | "cifs"
            | "smb3"
            | "smbfs"
            | "fuse.gvfsd-fuse"
    );
    let posix = !non_posix && matches!(genre, Genre::Local | Genre::Partage);
    Stockage {
        genre,
        posix,
        amovible: amovible(p, &m),
        fstype,
    }
}

/// Octets reçus et envoyés par les interfaces réseau (hors boucle locale).
pub fn octets_reseau() -> (u64, u64) {
    let Ok(c) = fs::read_to_string("/proc/net/dev") else {
        return (0, 0);
    };
    let (mut rx, mut tx) = (0u64, 0u64);
    for l in c.lines().skip(2) {
        let Some((nom, reste)) = l.split_once(':') else {
            continue;
        };
        if nom.trim() == "lo" {
            continue;
        }
        let v: Vec<u64> = reste
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        if v.len() >= 9 {
            rx += v[0];
            tx += v[8];
        }
    }
    (rx, tx)
}

/// Données en attente d'écriture, tous disques confondus.
pub fn octets_a_ecrire() -> u64 {
    let Ok(c) = fs::read_to_string("/proc/meminfo") else {
        return 0;
    };
    c.lines()
        .filter(|l| l.starts_with("Dirty:") || l.starts_with("Writeback:"))
        .filter_map(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        .sum::<u64>()
        * 1024
}
