//! Écriture JSON minimale (le moteur n'a besoin que d'en produire).

pub fn chaine(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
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

/// Objet JSON construit champ par champ.
pub struct Obj {
    s: String,
    vide: bool,
}

impl Obj {
    pub fn new() -> Self {
        Obj {
            s: String::from("{"),
            vide: true,
        }
    }
    fn cle(&mut self, k: &str) {
        if !self.vide {
            self.s.push(',');
        }
        self.vide = false;
        self.s.push_str(&chaine(k));
        self.s.push(':');
    }
    pub fn s(mut self, k: &str, v: &str) -> Self {
        self.cle(k);
        self.s.push_str(&chaine(v));
        self
    }
    pub fn n(mut self, k: &str, v: u64) -> Self {
        self.cle(k);
        self.s.push_str(&v.to_string());
        self
    }
    pub fn f(mut self, k: &str, v: f64) -> Self {
        self.cle(k);
        if v.is_finite() {
            self.s.push_str(&format!("{:.3}", v));
        } else {
            self.s.push_str("null");
        }
        self
    }
    pub fn b(mut self, k: &str, v: bool) -> Self {
        self.cle(k);
        self.s.push_str(if v { "true" } else { "false" });
        self
    }
    pub fn brut(mut self, k: &str, v: &str) -> Self {
        self.cle(k);
        self.s.push_str(v);
        self
    }
    pub fn opt_s(self, k: &str, v: &Option<String>) -> Self {
        match v {
            Some(x) => self.s(k, x),
            None => self.brut(k, "null"),
        }
    }
    pub fn fin(mut self) -> String {
        self.s.push('}');
        self.s
    }
}

pub fn liste_chaines<I: IntoIterator<Item = S>, S: AsRef<str>>(it: I) -> String {
    let v: Vec<String> = it.into_iter().map(|x| chaine(x.as_ref())).collect();
    format!("[{}]", v.join(","))
}

// ------------------------------------------------------------- lecture --
//
// Parser minimal pour les fichiers JSON Lines de --liste et --attendu : un
// objet plat par ligne, clés et valeurs chaînes uniquement. Volontairement
// strict, il refuse tout le reste (structure imbriquée, nombre, booléen,
// null, clé dupliquée, échappement invalide) avec un message explicite :
// jamais de panic, jamais de silence.

/// Analyse une ligne JSON Lines : un objet plat dont les clés et les
/// valeurs sont des chaînes. Renvoie les paires (clé, valeur) dans l'ordre
/// du fichier, ou une erreur décrivant précisément ce qui est refusé.
pub fn objet_plat(ligne: &str) -> Result<Vec<(String, String)>, String> {
    let c: Vec<char> = ligne.chars().collect();
    let mut i = 0usize;
    let mut paires: Vec<(String, String)> = Vec::new();
    sauter_espaces(&c, &mut i);
    if !consommer(&c, &mut i, '{') {
        return Err("un objet JSON commençant par « { » est attendu".into());
    }
    sauter_espaces(&c, &mut i);
    if consommer(&c, &mut i, '}') {
        fin_objet(&c, i)?;
        return Ok(paires);
    }
    loop {
        sauter_espaces(&c, &mut i);
        let cle = chaine_lue(&c, &mut i)?;
        sauter_espaces(&c, &mut i);
        if !consommer(&c, &mut i, ':') {
            return Err(format!("« : » attendu après la clé {}", chaine(&cle)));
        }
        sauter_espaces(&c, &mut i);
        // Refus explicite des valeurs qui ne sont pas des chaînes.
        match c.get(i) {
            Some('{') | Some('[') => {
                return Err(
                    "structure imbriquée refusée : seules les valeurs chaînes sont acceptées"
                        .into(),
                )
            }
            Some('"') => {}
            Some(x) if x.is_ascii_digit() || *x == '-' => {
                return Err(
                    "valeur numérique refusée : seules les valeurs chaînes sont acceptées".into(),
                )
            }
            Some('t') | Some('f') => {
                return Err(
                    "valeur booléenne refusée : seules les valeurs chaînes sont acceptées".into(),
                )
            }
            Some('n') => {
                return Err(
                    "valeur null refusée : seules les valeurs chaînes sont acceptées".into(),
                )
            }
            Some(x) => {
                return Err(format!(
                    "caractère inattendu « {} » : une valeur chaîne est attendue",
                    x
                ))
            }
            None => return Err("fin de ligne inattendue : une valeur chaîne est attendue".into()),
        }
        let valeur = chaine_lue(&c, &mut i)?;
        if paires.iter().any(|(k, _)| *k == cle) {
            return Err(format!("clé dupliquée {}", chaine(&cle)));
        }
        paires.push((cle, valeur));
        sauter_espaces(&c, &mut i);
        if consommer(&c, &mut i, '}') {
            break;
        }
        if !consommer(&c, &mut i, ',') {
            return Err("« , » ou « } » attendu après une paire clé-valeur".into());
        }
    }
    fin_objet(&c, i)?;
    Ok(paires)
}

/// Vérifie qu'il ne reste que des espaces après la fin de l'objet.
fn fin_objet(c: &[char], mut i: usize) -> Result<(), String> {
    sauter_espaces(c, &mut i);
    if i != c.len() {
        return Err("contenu inattendu après la fin de l'objet".into());
    }
    Ok(())
}

fn sauter_espaces(c: &[char], i: &mut usize) {
    while matches!(c.get(*i), Some(' ' | '\t' | '\r' | '\n')) {
        *i += 1;
    }
}

fn consommer(c: &[char], i: &mut usize, attendu: char) -> bool {
    if c.get(*i) == Some(&attendu) {
        *i += 1;
        true
    } else {
        false
    }
}

/// Lit une chaîne JSON entre guillemets, échappements standards inclus
/// (« \" \\ \/ \b \f \n \r \t » et \uXXXX, paires de substitution comprises).
fn chaine_lue(c: &[char], i: &mut usize) -> Result<String, String> {
    if !consommer(c, i, '"') {
        return Err("une chaîne entre guillemets est attendue".into());
    }
    let mut s = String::new();
    loop {
        let Some(&x) = c.get(*i) else {
            return Err("chaîne non terminée".into());
        };
        *i += 1;
        match x {
            '"' => return Ok(s),
            '\\' => {
                let Some(&e) = c.get(*i) else {
                    return Err("échappement incomplet en fin de ligne".into());
                };
                *i += 1;
                match e {
                    '"' => s.push('"'),
                    '\\' => s.push('\\'),
                    '/' => s.push('/'),
                    'b' => s.push('\u{8}'),
                    'f' => s.push('\u{c}'),
                    'n' => s.push('\n'),
                    'r' => s.push('\r'),
                    't' => s.push('\t'),
                    'u' => s.push(unicode(c, i)?),
                    x => return Err(format!("échappement invalide « \\{} »", x)),
                }
            }
            x if (x as u32) < 0x20 => {
                return Err(format!(
                "caractère de contrôle brut (0x{:02x}) dans une chaîne : utilisez un échappement",
                x as u32
            ))
            }
            x => s.push(x),
        }
    }
}

/// Décode un échappement \uXXXX, en combinant les paires de substitution
/// (substitut haut suivi d'un substitut bas) en un seul caractère.
fn unicode(c: &[char], i: &mut usize) -> Result<char, String> {
    let haut = quad(c, i)?;
    if (0xD800..0xDC00).contains(&haut) {
        if !consommer(c, i, '\\') || !consommer(c, i, 'u') {
            return Err("substitut haut sans substitut bas (paire \\uXXXX incomplète)".into());
        }
        let bas = quad(c, i)?;
        if !(0xDC00..0xE000).contains(&bas) {
            return Err("substitut bas invalide après un substitut haut".into());
        }
        let cp = 0x10000 + ((haut - 0xD800) << 10) + (bas - 0xDC00);
        char::from_u32(cp).ok_or_else(|| "point de code invalide".to_string())
    } else if (0xDC00..0xE000).contains(&haut) {
        Err("substitut bas sans substitut haut".into())
    } else {
        char::from_u32(haut).ok_or_else(|| format!("point de code invalide \\u{:04x}", haut))
    }
}

/// Lit les 4 chiffres hexadécimaux d'un échappement \uXXXX.
fn quad(c: &[char], i: &mut usize) -> Result<u32, String> {
    let mut v = 0u32;
    for _ in 0..4 {
        let Some(&x) = c.get(*i) else {
            return Err("échappement \\u incomplet (4 chiffres hexadécimaux attendus)".into());
        };
        *i += 1;
        let d = x
            .to_digit(16)
            .ok_or_else(|| format!("chiffre hexadécimal invalide « {} » dans \\uXXXX", x))?;
        v = v * 16 + d;
    }
    Ok(v)
}
