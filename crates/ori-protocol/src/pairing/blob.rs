//! Blob d'appairage `ori://pair?host=…&code=…&ca=sha256:…` (ADR-069 v2 §1) : copié
//! depuis l'écran du hub, il épingle l'empreinte de la CA **avant** toute poignée
//! de main TLS. Parseur strict — la forme est générée par le hub, aucune saisie
//! humaine n'a à être tolérée : schéma exact, trois paramètres exactement une fois,
//! ni percent-encoding ni paramètre inconnu.

use std::fmt;

/// Alphabet sans ambiguïté visuelle : pas de `I`, `L`, `O`, `0` ni `1`.
const CODE_ALPHABET: &str = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const SCHEME_PREFIX: &str = "ori://pair?";
const CA_PREFIX: &str = "sha256:";
const HEX_LEN: usize = 64;
const HOST_MAX_LEN: usize = 255;

/// Code court d'enrôlement, 8 caractères normalisés. Le code est un secret :
/// il ne circule jamais dans un message — seulement dans la dérivation PAKE.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct EnrollmentCode(String);

impl fmt::Debug for EnrollmentCode {
    /// Le code est un secret PAKE : jamais dans une sortie de diagnostic (AGENTS.md).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EnrollmentCode([redacted])")
    }
}

impl EnrollmentCode {
    /// Longueur exacte, en caractères normalisés.
    pub const LEN: usize = 8;

    /// Parse la forme **stricte** générée par le hub : majuscules de l'alphabet,
    /// exactement [`Self::LEN`] caractères, aucun séparateur.
    pub fn parse(raw: &str) -> Option<Self> {
        let valid = raw.len() == Self::LEN && raw.chars().all(|c| CODE_ALPHABET.contains(c));
        valid.then(|| Self(raw.to_owned()))
    }

    /// Forme normalisée en majuscules.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Adresse du hub dans le blob (`hôte` ou `hôte:port`, IPv6 entre crochets) :
/// caractères bornés, aucun décodage percent-encoding — le charset n'en a pas besoin.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PairingHost(String);

impl PairingHost {
    /// Parse une adresse bornée : ASCII alphanumérique, `-` `.` `:` `[` `]` seulement.
    pub fn parse(raw: &str) -> Option<Self> {
        let allowed =
            |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '[' | ']');
        let valid = !raw.is_empty() && raw.len() <= HOST_MAX_LEN && raw.chars().all(allowed);
        valid.then(|| Self(raw.to_owned()))
    }

    /// Forme textuelle, telle que saisie dans le blob.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Raison du refus d'un blob d'appairage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingBlobRejection {
    /// Préfixe autre que `ori://pair?`.
    Scheme,
    /// Paramètre inconnu, dupliqué ou mal formé (`clé=valeur` attendu).
    Parameters,
    /// Adresse de hub hors charset ou bornes.
    Host,
    /// Code hors alphabet ou longueur exacte.
    Code,
    /// Empreinte autre que `sha256:` + 64 hexadécimaux minuscules.
    CaFingerprint,
    /// Caractère `%` : le percent-encoding est interdit, la forme est canonique.
    PercentEncoding,
}

impl fmt::Display for PairingBlobRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            Self::Scheme => "schéma ori://pair attendu",
            Self::Parameters => "paramètres host, code et ca attendus exactement une fois",
            Self::Host => "adresse de hub invalide",
            Self::Code => "code d'enrôlement invalide",
            Self::CaFingerprint => "empreinte de CA invalide",
            Self::PercentEncoding => "percent-encoding interdit",
        };
        f.write_str(reason)
    }
}

impl std::error::Error for PairingBlobRejection {}

/// Blob d'appairage : adresse du hub, code secret et empreinte SHA-256 de la CA.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingBlob {
    host: PairingHost,
    code: EnrollmentCode,
    ca_fingerprint: [u8; 32],
}

impl PairingBlob {
    /// Construit un blob à partir de parties validées (côté hub, à la génération).
    pub fn new(host: PairingHost, code: EnrollmentCode, ca_fingerprint: [u8; 32]) -> Self {
        Self {
            host,
            code,
            ca_fingerprint,
        }
    }

    /// Parse la forme canonique, strictement.
    pub fn parse(raw: &str) -> Result<Self, PairingBlobRejection> {
        if raw.contains('%') {
            return Err(PairingBlobRejection::PercentEncoding);
        }
        let query = raw
            .strip_prefix(SCHEME_PREFIX)
            .ok_or(PairingBlobRejection::Scheme)?;
        let mut host = None;
        let mut code = None;
        let mut ca = None;
        for pair in query.split('&') {
            let (key, value) = pair
                .split_once('=')
                .ok_or(PairingBlobRejection::Parameters)?;
            let slot = match key {
                "host" => &mut host,
                "code" => &mut code,
                "ca" => &mut ca,
                _ => return Err(PairingBlobRejection::Parameters),
            };
            if slot.replace(value).is_some() {
                return Err(PairingBlobRejection::Parameters);
            }
        }
        let host = PairingHost::parse(host.ok_or(PairingBlobRejection::Parameters)?)
            .ok_or(PairingBlobRejection::Host)?;
        let code = EnrollmentCode::parse(code.ok_or(PairingBlobRejection::Parameters)?)
            .ok_or(PairingBlobRejection::Code)?;
        let ca = parse_ca(ca.ok_or(PairingBlobRejection::Parameters)?)?;
        Ok(Self::new(host, code, ca))
    }

    /// Adresse du hub.
    pub fn host(&self) -> &PairingHost {
        &self.host
    }

    /// Code secret — ne jamais journaliser.
    pub fn code(&self) -> &EnrollmentCode {
        &self.code
    }

    /// Empreinte SHA-256 du certificat de la CA de l'instance.
    pub fn ca_fingerprint(&self) -> &[u8; 32] {
        &self.ca_fingerprint
    }
}

impl fmt::Debug for PairingBlob {
    /// Le code porté par le blob est un secret : jamais dans une sortie de diagnostic.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingBlob")
            .field("host", &self.host)
            .field("code", &"[redacted]")
            .field("ca_fingerprint", &self.ca_fingerprint)
            .finish()
    }
}

impl fmt::Display for PairingBlob {
    /// Forme canonique : paramètres dans l'ordre `host`, `code`, `ca`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{SCHEME_PREFIX}host={}&code={}&ca={CA_PREFIX}{}",
            self.host.as_str(),
            self.code.as_str(),
            hex(self.ca_fingerprint),
        )
    }
}

fn parse_ca(raw: &str) -> Result<[u8; 32], PairingBlobRejection> {
    let hex_digits = raw
        .strip_prefix(CA_PREFIX)
        .ok_or(PairingBlobRejection::CaFingerprint)?;
    let valid = hex_digits.len() == HEX_LEN
        && hex_digits
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !valid {
        return Err(PairingBlobRejection::CaFingerprint);
    }
    let mut out = [0u8; 32];
    for (index, pair) in hex_digits.as_bytes().chunks(2).enumerate() {
        let text = std::str::from_utf8(pair).map_err(|_| PairingBlobRejection::CaFingerprint)?;
        out[index] =
            u8::from_str_radix(text, 16).map_err(|_| PairingBlobRejection::CaFingerprint)?;
    }
    Ok(out)
}

fn hex(bytes: [u8; 32]) -> String {
    let mut out = String::with_capacity(HEX_LEN);
    for byte in bytes {
        out.push(nibble(byte >> 4));
        out.push(nibble(byte & 0x0f));
    }
    out
}

fn nibble(value: u8) -> char {
    match value {
        0..=9 => (b'0' + value) as char,
        _ => (b'a' + value - 10) as char,
    }
}
