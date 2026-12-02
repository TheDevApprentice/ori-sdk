//! Rôle serveur (B) du handshake d'enrôlement — la machine d'état cryptographique
//! que le hub joue. Ne porte **aucune** orchestration (tickets, domaine, audit) :
//! celle-ci est privée et câblée par l'adaptateur du hub, qui délègue ici la crypto.
//!
//! Une seule session à la fois : `begin` la réinitialise — le déni de service
//! voisin est le corollaire déjà accepté et audité d'ADR-069 v2 §2. Anti-oracle
//! intégral : un message client invalide reçoit une réponse de forme identique
//! (33 octets) ; l'échec n'apparaît qu'à la confirmation, uniforme, et la clé de
//! longueur inattendue voue la session au rejet plutôt que de l'affaiblir.

use std::sync::Mutex;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::Zeroizing;

use crate::{CLIENT_ID, HUB_ID, KEY_BYTES, NONCE_BYTES, SEAL_AAD, constant_time_eq, mac};

/// Échec interne du rôle serveur — génération d'aléa ou verrou indisponible.
/// L'appelant rejettera l'enrôlement de façon uniforme quelle que soit la cause.
#[derive(Debug, thiserror::Error)]
pub enum HubEnrollmentError {
    /// Une ressource interne (aléa, verrou) est indisponible.
    #[error("l'enrôlement est momentanément indisponible")]
    Unavailable,
}

/// Issue d'une confirmation client — rejet uniforme ou succès avec la
/// confirmation du hub à renvoyer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirmation {
    /// Confirmation client incorrecte, absente ou session vouée au rejet —
    /// indistinguable sans créer d'oracle.
    Rejected,
    /// Confirmation client correcte : la preuve du hub à renvoyer au client —
    /// c'est elle qui authentifie le hub à ses yeux.
    Confirmed {
        /// Confirmation du hub, 32 octets, à transmettre telle quelle.
        server_confirmation: Vec<u8>,
    },
}

/// Machine d'état du rôle serveur : inactif, confirmation attendue, ou session
/// confirmée prête à sceller la charge finale.
pub struct HubEnrollment {
    session: Mutex<Session>,
}

#[derive(Debug, Default)]
enum Session {
    #[default]
    Idle,
    /// SPAKE2 achevé, confirmation du client attendue. `None` quand le message
    /// client était invalide : la passe rend une forme identique, mais la
    /// confirmation échouera comme toute autre — anti-oracle (ADR-069 v2 §4).
    Pending(Option<Pending>),
    /// Confirmation acceptée : la clé de session sert à sceller la charge finale.
    Confirmed(Zeroizing<[u8; KEY_BYTES]>),
}

#[derive(Debug)]
struct Pending {
    session_key: Zeroizing<[u8; KEY_BYTES]>,
    expected_client: [u8; KEY_BYTES],
    server_confirmation: [u8; KEY_BYTES],
}

impl HubEnrollment {
    /// Machine sans session en cours.
    pub fn new() -> Self {
        Self {
            session: Mutex::new(Session::Idle),
        }
    }

    /// Première passe : le code d'enrôlement en clair (il ne quitte jamais la
    /// machine — la confirmation PAKE vérifiée *est* la preuve de connaissance)
    /// et le message public du client. Rend le message public du hub, toujours
    /// de forme Ed25519 (33 octets), même si le message client est invalide.
    pub fn begin(
        &self,
        secret: &[u8],
        client_message: &[u8],
    ) -> Result<Vec<u8>, HubEnrollmentError> {
        let (state, server_message) = Spake2::<Ed25519Group>::start_b(
            &Password::new(secret),
            &Identity::new(CLIENT_ID),
            &Identity::new(HUB_ID),
        );
        // Une clé SPAKE2 Ed25519 fait toujours 32 octets ; toute surprise rend la
        // session vouée au rejet uniforme plutôt qu'à une clé affaiblie.
        let pending = state.finish(client_message).ok().and_then(|key| {
            let key: [u8; KEY_BYTES] = key.try_into().ok()?;
            let transcript = [
                ori_protocol::pairing::PAKE_CONTEXT,
                client_message,
                &server_message,
            ]
            .concat();
            let confirm_key = mac(
                &key,
                &[ori_protocol::pairing::CONFIRMATION_KEY_INFO, &transcript],
            )?;
            let session_key = mac(
                &key,
                &[ori_protocol::pairing::PAYLOAD_KEY_INFO, &transcript],
            )?;
            Some(Pending {
                session_key: Zeroizing::new(session_key),
                expected_client: mac(&confirm_key, &[b"client"])?,
                server_confirmation: mac(&confirm_key, &[b"server"])?,
            })
        });
        let mut session = self
            .session
            .lock()
            .map_err(|_| HubEnrollmentError::Unavailable)?;
        *session = Session::Pending(pending);
        Ok(server_message)
    }

    /// Seconde passe : vérifie la confirmation du client **en temps constant**.
    /// Une confirmation fausse tue la session — le client repartira de la
    /// première passe, et le domaine aura compté la tentative.
    pub fn confirm(&self, client_confirmation: &[u8]) -> Result<Confirmation, HubEnrollmentError> {
        let mut session = self
            .session
            .lock()
            .map_err(|_| HubEnrollmentError::Unavailable)?;
        let Session::Pending(Some(pending)) = &*session else {
            return Ok(Confirmation::Rejected);
        };
        if !constant_time_eq(&pending.expected_client, client_confirmation) {
            *session = Session::Idle;
            return Ok(Confirmation::Rejected);
        }
        let server_confirmation = pending.server_confirmation.to_vec();
        let key = Zeroizing::new(*pending.session_key);
        *session = Session::Confirmed(key);
        Ok(Confirmation::Confirmed {
            server_confirmation,
        })
    }

    /// Scelle la charge finale (credential, CA) en XChaCha20-Poly1305 sous la clé
    /// de session — nonce aléatoire, `nonce || chiffré`, données associées de
    /// domaine. Impossible hors session confirmée.
    pub fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, HubEnrollmentError> {
        let session = self
            .session
            .lock()
            .map_err(|_| HubEnrollmentError::Unavailable)?;
        let Session::Confirmed(key) = &*session else {
            return Err(HubEnrollmentError::Unavailable);
        };
        let cipher = XChaCha20Poly1305::new(&(**key).into());
        let mut nonce = [0_u8; NONCE_BYTES];
        getrandom::fill(&mut nonce).map_err(|_| HubEnrollmentError::Unavailable)?;
        let sealed = cipher
            .encrypt(
                &XNonce::try_from(&nonce[..]).map_err(|_| HubEnrollmentError::Unavailable)?,
                Payload {
                    msg: plaintext,
                    aad: SEAL_AAD,
                },
            )
            .map_err(|_| HubEnrollmentError::Unavailable)?;
        Ok([nonce.as_slice(), &sealed].concat())
    }
}

impl Default for HubEnrollment {
    fn default() -> Self {
        Self::new()
    }
}
