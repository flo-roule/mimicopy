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
        Obj { s: String::from("{"), vide: true }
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
