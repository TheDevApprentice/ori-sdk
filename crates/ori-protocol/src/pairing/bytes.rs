//! Chaînes hexadécimales bornées véhiculant les octets opaques du PAKE : le type
//! garantit une hexadécimale minuscule bien formée dans les bornes anti-abus du
//! protocole ; l'adaptateur crypto épingle la taille exacte de la suite retenue
//! (SPAKE2, HMAC, AEAD) quand il décode — jamais l'inverse.

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Raison du refus d'une chaîne d'octets hexadécimaux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BytesRejection {
    /// Vide ou au-delà de la borne anti-abus du protocole.
    Length,
    /// Caractère hors hexadécimale minuscule, ou longueur impaire.
    NotHex,
}

impl std::fmt::Display for BytesRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let reason = match self {
            Self::Length => "longueur hors bornes",
            Self::NotHex => "hexadécimale minuscule attendue",
        };
        f.write_str(reason)
    }
}

impl std::error::Error for BytesRejection {}

macro_rules! hex_bytes {
    ($($(#[$doc:meta])+ $name:ident, $min:expr, $max:expr);+ $(;)?) => {$(
        $(#[$doc])+
        #[derive(Debug, Clone, PartialEq, Eq, Hash, JsonSchema)]
        #[schemars(transparent)]
        pub struct $name(
            #[schemars(
                regex(pattern = r"^([0-9a-f]{2})+$"),
                length(min = $min * 2, max = $max * 2)
            )]
            String,
        );

        impl $name {
            /// Longueur minimale en octets.
            pub const MIN_LEN: usize = $min;
            /// Longueur maximale en octets (borne anti-abus du protocole).
            pub const MAX_LEN: usize = $max;

            /// Parse une hexadécimale minuscule de `min` à `max` octets.
            pub fn parse(raw: &str) -> Result<Self, BytesRejection> {
                if raw.len() < $min * 2 || raw.len() > $max * 2 || raw.len() % 2 != 0 {
                    return Err(BytesRejection::Length);
                }
                if !raw.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                    return Err(BytesRejection::NotHex);
                }
                Ok(Self(raw.to_owned()))
            }

            /// Enveloppe des octets déjà validés, en hexadécimale minuscule.
            pub fn from_bytes(bytes: &[u8]) -> Result<Self, BytesRejection> {
                if bytes.len() < $min || bytes.len() > $max {
                    return Err(BytesRejection::Length);
                }
                let mut hex = String::with_capacity(bytes.len() * 2);
                for byte in bytes {
                    hex.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
                    hex.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
                }
                Ok(Self(hex))
            }

            /// Hexadécimale minuscule, forme filaire.
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Décode les octets ; infaillible sur une valeur construite par `parse`.
            pub fn to_bytes(&self) -> Vec<u8> {
                self.0
                    .as_bytes()
                    .chunks(2)
                    .filter_map(|pair| std::str::from_utf8(pair).ok())
                    .filter_map(|pair| u8::from_str_radix(pair, 16).ok())
                    .collect()
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = String::deserialize(deserializer)?;
                Self::parse(&raw).map_err(serde::de::Error::custom)
            }
        }
    )+};
}

hex_bytes!(
    /// Message public SPAKE2 d'une passe (point compressé du groupe — 32 octets
    /// sur Curve25519, 33 sur P-256 ; la borne laisse la place à la suite retenue).
    PakeMessage, 32, 64;
    /// Confirmation de clé d'une passe (sortie de HMAC — 32 octets en SHA-256).
    KeyConfirmation, 32, 64;
    /// Charge AEAD de fin d'enrôlement, nonce compris selon le cadrage choisi par
    /// l'émetteur ; le document JSON en clair y est petit (credential, CA, identifiants).
    EncryptedPayload, 24, 8192;
);
