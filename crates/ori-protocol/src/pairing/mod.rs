//! Enrôlement des machines (ADR-069 v2, ADR-071) : blob d'appairage, messages des
//! deux passes PAKE, constantes de séparation de domaine et erreur uniforme.
//!
//! Le code court ne circule **jamais** dans ces messages : il n'entre que dans la
//! dérivation SPAKE2, côté adaptateur crypto. Les bornes de taille ci-dessous sont
//! des garde-fous anti-abus du protocole ; l'adaptateur crypto épingle les tailles
//! exactes de la suite retenue à la frontière, sans changer ces types.

mod blob;
mod bytes;
mod messages;

pub use blob::{EnrollmentCode, PairingBlob, PairingBlobRejection, PairingHost};
pub use bytes::{BytesRejection, EncryptedPayload, KeyConfirmation, PakeMessage};
pub use messages::{
    CredentialKind, EnrollFinishPayload, EnrollFinishRequest, EnrollFinishResponse,
    EnrollStartRequest, EnrollStartResponse, MachineName, MachineNameRejection,
};

/// Contexte de transcript SPAKE2 — séparation de domaine entre l'enrôlement et
/// tout autre usage futur d'un PAKE dans le protocole.
pub const PAKE_CONTEXT: &[u8] = b"ori/enroll/v1/pake";

/// Info de dérivation de la clé de confirmation de passe (HMAC).
pub const CONFIRMATION_KEY_INFO: &[u8] = b"ori/enroll/v1/key-confirmation";

/// Info de dérivation de la clé AEAD chiffrant la charge de fin d'enrôlement.
pub const PAYLOAD_KEY_INFO: &[u8] = b"ori/enroll/v1/payload";

/// Code de l'erreur uniforme d'enrôlement (ADR-069 v2 §4) : la même réponse pour
/// « code inconnu », « expiré », « consommé » et « confirmation fausse » — aucun
/// oracle ne distingue les cas, et le PAKE factice à secret jetable produit la
/// même forme de réponse quand aucun code n'est actif.
pub const UNIFORM_ENROLLMENT_ERROR: &str = "auth.enrollment_failed";
