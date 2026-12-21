//! État partagé entre les fils d'exécution, événements et commandes.

use crate::json::Obj;
use std::fs;
use std::io::{self, BufRead, Write};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct MetaSource {
    dev: u64,
    ino: u64,
    taille: u64,
    mtime: i64,
    mtime_nsec: i64,
    ctime: i64,
    ctime_nsec: i64,
}

impl MetaSource {
    pub fn depuis(m: &fs::Metadata) -> Self {
        Self {
            dev: m.dev(),
            ino: m.ino(),
            taille: m.len(),
            mtime: m.mtime(),
            mtime_nsec: m.mtime_nsec(),
            ctime: m.ctime(),
            ctime_nsec: m.ctime_nsec(),
        }
    }

    pub fn identique(&self, m: &fs::Metadata) -> bool {
        self.dev == m.dev()
            && self.ino == m.ino()
            && self.taille == m.len()
            && self.mtime == m.mtime()
            && self.mtime_nsec == m.mtime_nsec()
            && self.ctime == m.ctime()
            && self.ctime_nsec == m.ctime_nsec()
    }
}

#[derive(Clone, Debug)]
pub struct Fichier {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub taille: u64,
    pub source: Option<MetaSource>,
    pub h_src: Option<String>,
    pub h_dst: Option<String>,
    pub etat: &'static str,
    pub message: String,
    pub analyse: bool,
}

impl Fichier {
    pub fn json(&self) -> String {
        Obj::new()
            .s("src", &self.src.to_string_lossy())
            .s("dst", &self.dst.to_string_lossy())
            .n("taille", self.taille)
            .opt_s("h_src", &self.h_src)
            .opt_s("h_dst", &self.h_dst)
            .s("etat", self.etat)
            .s("message", &self.message)
            .fin()
    }
}

pub struct Emplacement {
    pub fichier: Mutex<Option<(String, u64)>>,
    pub fait: AtomicU64,
}

pub struct Etat {
    pub annule: AtomicBool,
    pub pause: AtomicBool,
    pub limite: AtomicU64,
    pub copie_faits: AtomicU64,
    pub verif_faits: AtomicU64,
    pub total: AtomicU64,
    pub fichiers_total: AtomicU64,
    pub fichiers_copies: AtomicU64,
    pub fichiers_verifies: AtomicU64,
    pub erreurs: AtomicU64,
    /// Erreurs de planification ou de lecture graves (dossier illisible, lien
    /// symbolique non copié…) : font échouer le code de retour final.
    pub erreurs_planification: AtomicU64,
    pub sautes: AtomicU64,
    pub exclus: AtomicU64,
    pub plan_fini: AtomicBool,
    pub fini: AtomicBool,
    pub attente_depuis: AtomicU64,
    pub phase: Mutex<&'static str>,
    pub emplacements: Vec<Emplacement>,
    limiteur: Mutex<(Instant, u64, u64)>,
    sortie: Mutex<io::Stdout>,
    reponses: Mutex<Receiver<String>>,
    pub fichiers: Mutex<Vec<Fichier>>,
    pub remarques: Mutex<Vec<String>>,
    pub echantillons: Mutex<Vec<(u64, u64)>>,
    pub debut: Instant,
    pub debut_epoch: u64,
}

pub fn maintenant() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Etat {
    /// Crée l'état et lance la lecture des commandes sur l'entrée standard :
    /// pause, reprendre, annuler, limite N, conflit X, miroir oui|non.
    pub fn new(fils: usize) -> &'static Etat {
        let (tx, rx) = channel::<String>();
        let etat: &'static Etat = Box::leak(Box::new(Etat {
            annule: AtomicBool::new(false),
            pause: AtomicBool::new(false),
            limite: AtomicU64::new(0),
            copie_faits: AtomicU64::new(0),
            verif_faits: AtomicU64::new(0),
            total: AtomicU64::new(0),
            fichiers_total: AtomicU64::new(0),
            fichiers_copies: AtomicU64::new(0),
            fichiers_verifies: AtomicU64::new(0),
            erreurs: AtomicU64::new(0),
            erreurs_planification: AtomicU64::new(0),
            sautes: AtomicU64::new(0),
            exclus: AtomicU64::new(0),
            plan_fini: AtomicBool::new(false),
            fini: AtomicBool::new(false),
            attente_depuis: AtomicU64::new(0),
            phase: Mutex::new("preparation"),
            emplacements: (0..fils.max(1))
                .map(|_| Emplacement {
                    fichier: Mutex::new(None),
                    fait: AtomicU64::new(0),
                })
                .collect(),
            limiteur: Mutex::new((Instant::now(), 0, 0)),
            sortie: Mutex::new(io::stdout()),
            reponses: Mutex::new(rx),
            fichiers: Mutex::new(Vec::new()),
            remarques: Mutex::new(Vec::new()),
            echantillons: Mutex::new(Vec::new()),
            debut: Instant::now(),
            debut_epoch: maintenant(),
        }));
        thread::spawn(move || {
            let stdin = io::stdin();
            for ligne in stdin.lock().lines() {
                let Ok(l) = ligne else { break };
                let l = l.trim().to_string();
                let (cmd, arg) = l
                    .split_once(' ')
                    .map(|(a, b)| (a, b.trim()))
                    .unwrap_or((l.as_str(), ""));
                match cmd {
                    "pause" => etat.pause.store(true, SeqCst),
                    "reprendre" => etat.pause.store(false, SeqCst),
                    "annuler" => {
                        etat.annule.store(true, SeqCst);
                        etat.pause.store(false, SeqCst);
                        let _ = tx.send("annuler".into());
                    }
                    "limite" => etat.changer_limite(arg.parse().unwrap_or(0)),
                    "conflit" | "miroir" | "backups" => {
                        // « backups » : réponse à la question des sauvegardes
                        // orphelines (lot 10) — restaurer|supprimer|ignorer.
                        let _ = tx.send(format!("{} {}", cmd, arg));
                    }
                    _ => {}
                }
            }
            let _ = tx.send("eof".into());
        });
        etat
    }

    pub fn emettre(&self, ligne: String) {
        if let Ok(mut s) = self.sortie.lock() {
            let _ = writeln!(s, "{}", ligne);
            let _ = s.flush();
        }
    }

    pub fn remarque(&self, r: String) {
        self.remarques.lock().unwrap().push(r);
    }

    /// Erreur de planification ou de lecture grave : journalisée en remarque
    /// et comptabilisée pour faire échouer le code de retour final, contrairement
    /// aux remarques informatives (fichier spécial ignoré, etc.).
    ///
    /// Lot 7 : incrémente aussi « erreurs » (ligne « Erreurs » de la
    /// progression, champ « erreurs » des événements progres), cohérent avec
    /// le choix de compter comme erreurs ce qui fait échouer le code de
    /// retour. Pas de double comptage avec les échecs de fichier : aucun site
    /// d'appel ne correspond à un fichier de `fichiers` (liens symboliques
    /// suivis dans plan.liens, extras miroir hors des fichiers, échecs de
    /// planification avec return anticipé avant ajouter_fichier) et aucun
    /// échec de fichier n'appelle erreur_planification.
    pub fn erreur_planification(&self, r: String) {
        self.erreurs_planification.fetch_add(1, Relaxed);
        self.erreurs.fetch_add(1, Relaxed);
        self.remarque(r);
    }

    pub fn phase(&self, p: &'static str) {
        *self.phase.lock().unwrap() = p;
    }

    pub fn annule(&self) -> bool {
        self.annule.load(SeqCst)
    }

    /// Bloque tant que la pause est active ; faux si l'opération est annulée.
    pub fn attendre_si_pause(&self) -> bool {
        while self.pause.load(SeqCst) && !self.annule() {
            thread::sleep(Duration::from_millis(100));
        }
        !self.annule()
    }

    pub fn changer_limite(&self, n: u64) {
        self.limite.store(n, SeqCst);
        *self.limiteur.lock().unwrap() = (Instant::now(), 0, n);
    }

    /// Limitation du débit : attend le temps nécessaire après `n` octets.
    pub fn limiter(&self, n: u64) {
        let lim = self.limite.load(Relaxed);
        if lim == 0 {
            return;
        }
        let attente = {
            let mut g = self.limiteur.lock().unwrap();
            if g.2 != lim || g.0.elapsed() > Duration::from_secs(5) {
                *g = (Instant::now(), 0, lim);
            }
            g.1 += n;
            let attendu = Duration::from_secs_f64(g.1 as f64 / lim as f64);
            attendu.checked_sub(g.0.elapsed())
        };
        if let Some(d) = attente {
            thread::sleep(d.min(Duration::from_secs(2)));
        }
    }

    /// Pose une question à l'interface et attend la réponse (préfixe donné).
    pub fn demander(&self, evenement: String, prefixe: &str, defaut: &str) -> String {
        self.emettre(evenement);
        let rx = self.reponses.lock().unwrap();
        loop {
            match rx.recv() {
                Ok(l) if l == "eof" => return defaut.to_string(),
                Ok(l) if l == "annuler" => return "annuler".to_string(),
                Ok(l) => {
                    if let Some(r) = l.strip_prefix(prefixe) {
                        return r.trim().to_string();
                    }
                }
                Err(_) => return defaut.to_string(),
            }
        }
    }

    pub fn ajouter_fichier(&self, f: Fichier) -> usize {
        let mut v = self.fichiers.lock().unwrap();
        v.push(f);
        v.len() - 1
    }

    pub fn evenement_fichier(&self, idx: usize) {
        let j = self.fichiers.lock().unwrap()[idx].json();
        self.emettre(format!("{{\"t\":\"fichier\",\"f\":{}}}", j));
    }

    /// Fil d'exécution qui publie la progression toutes les 250 ms.
    pub fn lancer_rapporteur(
        &'static self,
        reseau: bool,
        sauvegarde: Box<dyn Fn(&'static str) + Send>,
    ) -> thread::JoinHandle<()> {
        thread::spawn(move || {
            let mut precedent = (Instant::now(), 0u64);
            let mut lisse = 0f64;
            let (mut rx0, mut tx0) = systeme_reseau(reseau);
            let mut derniere_seconde = Instant::now();
            let mut derniere_sauvegarde = Instant::now();
            let mut debit_seconde = (Instant::now(), 0u64);
            while !self.fini.load(SeqCst) {
                thread::sleep(Duration::from_millis(250));
                let fait = self.copie_faits.load(Relaxed) + self.verif_faits.load(Relaxed);
                let total = (self.total.load(Relaxed) * 2).max(1);
                let dt = precedent.0.elapsed().as_secs_f64().max(0.001);
                let inst = fait.saturating_sub(precedent.1) as f64 / dt;
                precedent = (Instant::now(), fait);
                lisse = if lisse == 0.0 {
                    inst
                } else {
                    lisse * 0.92 + inst * 0.08
                };
                let ecoule = self.debut.elapsed().as_secs_f64().max(0.001);
                let moyenne = fait as f64 / ecoule;
                let base = if lisse > 1.0 { lisse } else { moyenne };
                let restant = if base > 1.0 && fait > 0 {
                    ((total.saturating_sub(fait)) as f64 / base) as u64
                } else {
                    0
                };
                let phase = *self.phase.lock().unwrap();
                let mut en_cours = Vec::new();
                for e in &self.emplacements {
                    if let Some((nom, taille)) = e.fichier.lock().unwrap().clone() {
                        en_cours.push(
                            Obj::new()
                                .s("nom", &nom)
                                .n("fait", e.fait.load(Relaxed))
                                .n("taille", taille)
                                .fin(),
                        );
                    }
                }
                let attente = match self.attente_depuis.load(Relaxed) {
                    0 => 0,
                    t => maintenant().saturating_sub(t),
                };
                let mut o = Obj::new()
                    .s("t", "progres")
                    .s("phase", phase)
                    .n("fait", fait)
                    .n("total", total)
                    .n("copie_faits", self.copie_faits.load(Relaxed))
                    .n("verif_faits", self.verif_faits.load(Relaxed))
                    .n("octets", self.total.load(Relaxed))
                    .n("fichiers_total", self.fichiers_total.load(Relaxed))
                    .n("fichiers_copies", self.fichiers_copies.load(Relaxed))
                    .n("fichiers_verifies", self.fichiers_verifies.load(Relaxed))
                    .n("erreurs", self.erreurs.load(Relaxed))
                    .b("plan_fini", self.plan_fini.load(Relaxed))
                    .f("debit", inst)
                    .f("debit_lisse", lisse)
                    .f("moyenne", moyenne)
                    .n("restant", restant)
                    .n("ecoule", ecoule as u64)
                    .n("attente", attente)
                    .b("pause", self.pause.load(Relaxed))
                    .n("limite", self.limite.load(Relaxed))
                    .brut("en_cours", &format!("[{}]", en_cours.join(",")));
                if phase == "ecriture" {
                    o = o.n("a_ecrire", crate::systeme::octets_a_ecrire());
                }
                if reseau {
                    let (rx, tx) = crate::systeme::octets_reseau();
                    o = o
                        .f("reseau_rx", rx.saturating_sub(rx0) as f64 / dt)
                        .f("reseau_tx", tx.saturating_sub(tx0) as f64 / dt);
                    rx0 = rx;
                    tx0 = tx;
                }
                self.emettre(o.fin());
                if derniere_seconde.elapsed() >= Duration::from_secs(1) {
                    let d = debit_seconde.0.elapsed().as_secs_f64().max(0.001);
                    let v = (fait.saturating_sub(debit_seconde.1) as f64 / d) as u64;
                    debit_seconde = (Instant::now(), fait);
                    self.echantillons
                        .lock()
                        .unwrap()
                        .push((self.debut.elapsed().as_secs(), v));
                    derniere_seconde = Instant::now();
                }
                if derniere_sauvegarde.elapsed() >= Duration::from_secs(30) {
                    sauvegarde("en_cours");
                    derniere_sauvegarde = Instant::now();
                }
            }
        })
    }
}

fn systeme_reseau(reseau: bool) -> (u64, u64) {
    if reseau {
        crate::systeme::octets_reseau()
    } else {
        (0, 0)
    }
}
