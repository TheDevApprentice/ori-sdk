//! Construction cryptographique de l'appairage machine d'ORI (ADR-069 v2) — les
//! deux rôles du handshake, client et serveur. Cette crate **est** l'implémentation
//! de référence de la spécification filaire figée dans `ori-protocol::pairing` :
//! hub et clients Rust la consomment tous — la divergence silencieuse entre deux
//! ré-implémentations est impossible par construction. Les clients non-Rust
//! ré-implémentent depuis la spec, vérifiée contre cette référence.
//!
//! ## Protocole — rappel de la spécification figée
//!
//! SPAKE2 ne rend qu'une clé partagée `K` (32 octets) ; la preuve de connaissance
//! du code se construit dessus en HMAC-SHA256, avec les constantes de domaine du
//! protocole :
//!
//! ```text
//! transcription  = PAKE_CONTEXT || message_client(33o) || message_serveur(33o)
//! cle_confirm    = HMAC(K, CONFIRMATION_KEY_INFO || transcription)
//! cle_session    = HMAC(K, PAYLOAD_KEY_INFO     || transcription)
//! confirm_client = HMAC(cle_confirm, "client")
//! confirm_hub    = HMAC(cle_confirm, "server")
//! ```
//!
//! La transcription lie les confirmations aux deux messages publics : un relais
//! actif ne peut ni recoller ni rejouer. Toutes les comparaisons sont en temps
//! constant. La charge finale est scellée en XChaCha20-Poly1305 — nonce aléatoire,
//! `nonce || chiffré` — sous la clé de session, avec données associées de domaine.
//!
//! ## Décision de crate — figée comme l'exige ADR-069 v2 §2
//!
//! `spake2` 0.4.0 (RustCrypto/PAKEs, MIT/Apache-2.0, variante Ed25519 ~128 bits,
//! un seul aller-retour ; la confirmation de clé est la seconde passe prévue par
//! le protocole). Pas d'audit externe indépendant trouvé — fait connu et accepté :
//! la construction est celle de magic-wormhole, dont le cas d'usage est exactement
//! le nôtre, et l'usage est borné par le plafond machine (ADR-072). ADR-074
//! documente l'évaluation complète et le repli CPace si l'état de l'art l'exige.
//!
//! Dépendances justifiées : `hmac`+`sha2` (primitive filaire du protocole),
//! `chacha20poly1305` (scellement de la charge, format du coffre), `zeroize`
//! (les clés ne vivent que le temps du handshake), `getrandom` (nonce), `thiserror`
//! (erreurs typées — convention du workspace).

pub mod client;
pub mod server;

pub use client::{EnrollClientError, EnrollmentClient, PendingConfirmation};
pub use server::{Confirmation, HubEnrollment, HubEnrollmentError};

use hmac::{Hmac, Mac};
use sha2::Sha256;

/// Données associées du scellement de charge — séparation de domaine.
pub(crate) const SEAL_AAD: &[u8] = b"ori-enroll-finish-v1";
/// Identité SPAKE2 du client — côté A.
pub(crate) const CLIENT_ID: &[u8] = b"ori-cli";
/// Identité SPAKE2 du hub — côté B.
pub(crate) const HUB_ID: &[u8] = b"ori-hub";
/// Taille du nonce XChaCha20, en octets.
pub(crate) const NONCE_BYTES: usize = 24;
/// Taille des clés dérivées et des confirmations, en octets.
pub(crate) const KEY_BYTES: usize = 32;

/// HMAC-SHA256 de `parts` chaînées sous `key` — la primitive filaire du protocole.
/// `None` si la construction échoue — impossible en pratique (HMAC accepte toute
/// longueur de clé), et le chemin de rejet uniforme l'absorbe sans panique.
pub(crate) fn mac(key: &[u8; KEY_BYTES], parts: &[&[u8]]) -> Option<[u8; KEY_BYTES]> {
    let mut hasher = <Hmac<Sha256> as hmac::digest::KeyInit>::new_from_slice(key).ok()?;
    for part in parts {
        hasher.update(part);
    }
    Some(hasher.finalize().into_bytes().into())
}

/// Comparaison en temps constant de deux confirmations — l'oracle de timing
/// révélerait la valeur attendue octet par octet.
pub(crate) fn constant_time_eq(left: &[u8; KEY_BYTES], right: &[u8]) -> bool {
    if right.len() != KEY_BYTES {
        return false;
    }
    let mut diff = 0_u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}
