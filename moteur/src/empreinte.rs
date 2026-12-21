//! Fonctions d'empreinte sans dépendance externe : BLAKE2b-512 (compatible
//! `b2sum`) et SHA-256 (compatible `sha256sum`).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Algo {
    B2,
    Sha256,
}

impl Algo {
    pub fn depuis(nom: &str) -> Option<Algo> {
        match nom {
            "b2" | "blake2" | "blake2b" => Some(Algo::B2),
            "sha256" => Some(Algo::Sha256),
            _ => None,
        }
    }
    pub fn nom(self) -> &'static str {
        match self {
            Algo::B2 => "b2",
            Algo::Sha256 => "sha256",
        }
    }
    pub fn nouveau(self) -> Empreinte {
        match self {
            Algo::B2 => Empreinte::B2(Box::new(Blake2b::new())),
            Algo::Sha256 => Empreinte::Sha256(Box::new(Sha256::new())),
        }
    }
}

#[derive(Clone)]
pub enum Empreinte {
    B2(Box<Blake2b>),
    Sha256(Box<Sha256>),
}

impl Empreinte {
    pub fn maj(&mut self, d: &[u8]) {
        match self {
            Empreinte::B2(h) => h.maj(d),
            Empreinte::Sha256(h) => h.maj(d),
        }
    }
    pub fn hex(self) -> String {
        let octets = match self {
            Empreinte::B2(h) => h.fin().to_vec(),
            Empreinte::Sha256(h) => h.fin().to_vec(),
        };
        let mut s = String::with_capacity(octets.len() * 2);
        for o in octets {
            s.push_str(&format!("{:02x}", o));
        }
        s
    }
}

// ------------------------------------------------------------- BLAKE2b ----

const IV: [u64; 8] = [
    0x6a09e667f3bcc908,
    0xbb67ae8584caa73b,
    0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1,
    0x510e527fade682d1,
    0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b,
    0x5be0cd19137e2179,
];

const SIGMA: [[usize; 16]; 12] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
];

#[derive(Clone)]
pub struct Blake2b {
    h: [u64; 8],
    t: u128,
    tampon: [u8; 128],
    n: usize,
}

#[inline(always)]
fn g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

impl Blake2b {
    pub fn new() -> Self {
        let mut h = IV;
        h[0] ^= 0x0101_0000 ^ 64; // pas de clé, sortie de 64 octets
        Blake2b {
            h,
            t: 0,
            tampon: [0; 128],
            n: 0,
        }
    }

    fn compresser(&mut self, bloc: &[u8; 128], dernier: bool) {
        let mut m = [0u64; 16];
        for (i, mot) in m.iter_mut().enumerate() {
            *mot = u64::from_le_bytes(bloc[i * 8..i * 8 + 8].try_into().unwrap());
        }
        let mut v = [0u64; 16];
        v[..8].copy_from_slice(&self.h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= self.t as u64;
        v[13] ^= (self.t >> 64) as u64;
        if dernier {
            v[14] = !v[14];
        }
        for s in SIGMA.iter() {
            g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            self.h[i] ^= v[i] ^ v[i + 8];
        }
    }

    pub fn maj(&mut self, mut d: &[u8]) {
        while !d.is_empty() {
            // On garde toujours le dernier bloc en réserve (il est traité à part).
            if self.n == 128 {
                self.t += 128;
                let bloc = self.tampon;
                self.compresser(&bloc, false);
                self.n = 0;
            }
            let k = (128 - self.n).min(d.len());
            self.tampon[self.n..self.n + k].copy_from_slice(&d[..k]);
            self.n += k;
            d = &d[k..];
        }
    }

    pub fn fin(mut self) -> [u8; 64] {
        self.t += self.n as u128;
        for o in self.tampon[self.n..].iter_mut() {
            *o = 0;
        }
        let bloc = self.tampon;
        self.compresser(&bloc, true);
        let mut out = [0u8; 64];
        for i in 0..8 {
            out[i * 8..i * 8 + 8].copy_from_slice(&self.h[i].to_le_bytes());
        }
        out
    }
}

// ------------------------------------------------------------- SHA-256 ----

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

#[derive(Clone)]
pub struct Sha256 {
    h: [u32; 8],
    longueur: u64,
    tampon: [u8; 64],
    n: usize,
}

impl Sha256 {
    pub fn new() -> Self {
        Sha256 {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            longueur: 0,
            tampon: [0; 64],
            n: 0,
        }
    }

    fn bloc(&mut self, b: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b_, mut c, mut d, mut e, mut f, mut g_, mut h] = self.h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g_);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b_) ^ (a & c) ^ (b_ & c);
            let t2 = s0.wrapping_add(maj);
            h = g_;
            g_ = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b_;
            b_ = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in self.h.iter_mut().zip([a, b_, c, d, e, f, g_, h]) {
            *x = x.wrapping_add(y);
        }
    }

    pub fn maj(&mut self, mut d: &[u8]) {
        self.longueur += d.len() as u64;
        if self.n > 0 {
            let k = (64 - self.n).min(d.len());
            self.tampon[self.n..self.n + k].copy_from_slice(&d[..k]);
            self.n += k;
            d = &d[k..];
            if self.n == 64 {
                let t = self.tampon;
                self.bloc(&t);
                self.n = 0;
            }
        }
        while d.len() >= 64 {
            let b: [u8; 64] = d[..64].try_into().unwrap();
            self.bloc(&b);
            d = &d[64..];
        }
        if !d.is_empty() {
            self.tampon[..d.len()].copy_from_slice(d);
            self.n = d.len();
        }
    }

    pub fn fin(mut self) -> [u8; 32] {
        let bits = self.longueur.wrapping_mul(8);
        let mut fin = vec![0x80u8];
        while (self.n + fin.len()) % 64 != 56 {
            fin.push(0);
        }
        fin.extend_from_slice(&bits.to_be_bytes());
        let l = self.longueur;
        self.maj(&fin);
        self.longueur = l;
        let mut out = [0u8; 32];
        for i in 0..8 {
            out[i * 4..i * 4 + 4].copy_from_slice(&self.h[i].to_be_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_algo_depuis_b2() {
        assert_eq!(Algo::depuis("b2"), Some(Algo::B2));
        assert_eq!(Algo::depuis("blake2"), Some(Algo::B2));
        assert_eq!(Algo::depuis("blake2b"), Some(Algo::B2));
    }

    #[test]
    fn test_algo_depuis_sha256() {
        assert_eq!(Algo::depuis("sha256"), Some(Algo::Sha256));
    }

    #[test]
    fn test_algo_depuis_inconnu() {
        assert_eq!(Algo::depuis("md5"), None);
        assert_eq!(Algo::depuis(""), None);
    }

    #[test]
    fn test_algo_nom() {
        assert_eq!(Algo::B2.nom(), "b2");
        assert_eq!(Algo::Sha256.nom(), "sha256");
    }

    #[test]
    fn test_blake2b_vide() {
        // Empreinte BLAKE2b-512 d'une chaîne vide (vérifiée avec b2sum)
        let h = Blake2b::new();
        let resultat = h.fin();
        let hex: String = resultat.iter().map(|b| format!("{:02x}", b)).collect();
        assert_eq!(
            hex,
            "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce"
        );
    }

    #[test]
    fn test_blake2b_abc() {
        // Empreinte BLAKE2b-512 de "abc" (vérifiée avec b2sum)
        let mut h = Blake2b::new();
        h.maj(b"abc");
        let resultat = h.fin();
        let hex: String = resultat.iter().map(|b| format!("{:02x}", b)).collect();
        assert_eq!(
            hex,
            "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923"
        );
    }

    #[test]
    fn test_sha256_vide() {
        // Empreinte SHA-256 d'une chaîne vide (bien connue)
        let h = Sha256::new();
        let resultat = h.fin();
        let hex: String = resultat.iter().map(|b| format!("{:02x}", b)).collect();
        assert_eq!(
            hex,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn test_sha256_abc() {
        // Empreinte SHA-256 de "abc" (bien connue)
        let mut h = Sha256::new();
        h.maj(b"abc");
        let resultat = h.fin();
        let hex: String = resultat.iter().map(|b| format!("{:02x}", b)).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn test_sha256_plusieurs_appels_maj() {
        // Tester que plusieurs appels à maj() donnent le même résultat
        let mut h1 = Sha256::new();
        h1.maj(b"a");
        h1.maj(b"b");
        h1.maj(b"c");
        let r1 = h1.fin();

        let mut h2 = Sha256::new();
        h2.maj(b"abc");
        let r2 = h2.fin();

        assert_eq!(r1, r2);
    }

    #[test]
    fn test_blake2b_plusieurs_appels_maj() {
        let mut h1 = Blake2b::new();
        h1.maj(b"a");
        h1.maj(b"b");
        h1.maj(b"c");
        let r1 = h1.fin();

        let mut h2 = Blake2b::new();
        h2.maj(b"abc");
        let r2 = h2.fin();

        assert_eq!(r1, r2);
    }

    #[test]
    fn test_empreinte_enum_b2() {
        let mut e = Algo::B2.nouveau();
        e.maj(b"test");
        let hex = e.hex();
        assert_eq!(hex.len(), 128); // 64 octets = 128 caractères hex
    }

    #[test]
    fn test_empreinte_enum_sha256() {
        let mut e = Algo::Sha256.nouveau();
        e.maj(b"test");
        let hex = e.hex();
        assert_eq!(hex.len(), 64); // 32 octets = 64 caractères hex
    }

    #[test]
    fn test_gros_bloc_blake2b() {
        // Tester avec plus de 128 octets (plusieurs blocs)
        let data = vec![0u8; 1000];
        let mut h1 = Blake2b::new();
        h1.maj(&data);
        let r1 = h1.fin();

        // Même donnée en deux appels
        let mut h2 = Blake2b::new();
        h2.maj(&data[..500]);
        h2.maj(&data[500..]);
        let r2 = h2.fin();

        assert_eq!(r1, r2);
    }

    #[test]
    fn test_gros_bloc_sha256() {
        // Tester avec plus de 64 octets (plusieurs blocs)
        let data = vec![0u8; 1000];
        let mut h1 = Sha256::new();
        h1.maj(&data);
        let r1 = h1.fin();

        // Même donnée en deux appels
        let mut h2 = Sha256::new();
        h2.maj(&data[..500]);
        h2.maj(&data[500..]);
        let r2 = h2.fin();

        assert_eq!(r1, r2);
    }
}
