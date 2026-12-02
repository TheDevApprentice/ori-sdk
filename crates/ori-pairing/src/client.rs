//! Rôle client (A) du handshake d'enrôlement — ce qu'une machine cliente joue pour
//! s'appairer au hub. La machine d'état est linéaire et possédée par l'appelant :
//! `start` rend le message de la première passe, `finish` consomme la réponse du
//! hub et rend la confirmation à envoyer, `open` vérifie la confirmation du hub —
//! qui **authentifie le hub** : quiconque ne connaît pas le code ne peut la
//! produire — puis ouvre la charge scellée. La confirmation du hub est vérifiée
//! en temps constant avant tout usage de la clé de session.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::Zeroizing;

use crate::{CLIENT_ID, HUB_ID, KEY_BYTES, NONCE_BYTES, SEAL_AAD, constant_time_eq, mac};

/// Échec de l'enrôlement côté client — les causes ne sont pas distinguables
/// davantage sans créer d'oracle : le hub répond déjà de façon uniforme.
#[derive(Debug, thiserror::Error)]
pub enum EnrollClientError {
    /// Message du hub malformé ou inattendu.
    #[error("la réponse du hub est illisible")]
    ProtocolViolation,
    /// La confirmation du hub ne correspond pas : le hub ne connaît pas le code —
    /// ou un relais actif s'est interposé. Ne jamais utiliser la charge alors.
    #[error("le hub n'a pas prouvé qu'il connaît le code")]
    HubAuthenticationFailed,
    /// La charge scellée est corrompue ou n'a pas été chiffrée sous la clé convenue.
    #[error("la charge utile d'enrôlement est illisible")]
    PayloadCorrupt,
}

/// Première passe : la machine d'état SPAKE2 côté client (rôle A).
pub struct EnrollmentClient {
    state: Spake2<Ed25519Group>,
    client_message: Vec<u8>,
}

/// SPAKE2 achevé : la confirmation client est prête à envoyer, la confirmation
/// du hub et la charge scellée restent à vérifier et ouvrir.
pub struct PendingConfirmation {
    session_key: Zeroizing<[u8; KEY_BYTES]>,
    expected_server: Zeroizing<[u8; KEY_BYTES]>,
    client_confirmation: Vec<u8>,
}

impl EnrollmentClient {
    /// Démarre l'enrôlement avec le code saisi par la personne. Le code est
    /// normalisé (majuscules, sans espaces) — l'alphabet d'émission est
    /// exclusivement majuscule, la saisie minuscule doit fonctionner.
    /// Rend la machine d'état et le message public à poster au hub.
    pub fn start(code: &str) -> (Self, Vec<u8>) {
        let normalized: String = code
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_uppercase();
        let (state, client_message) = Spake2::<Ed25519Group>::start_a(
            &Password::new(normalized.as_bytes()),
            &Identity::new(CLIENT_ID),
            &Identity::new(HUB_ID),
        );
        (
            Self {
                state,
                client_message: client_message.clone(),
            },
            client_message,
        )
    }

    /// Seconde passe : consomme le message public du hub, dérive la clé partagée
    /// puis la confirmation à poster — la transcription lie les deux messages
    /// publics comme côté hub. Un message hub malformé est une violation de
    /// protocole ; un mauvais code ne se révèle qu'à l'échec uniforme du hub.
    pub fn finish(self, server_message: &[u8]) -> Result<PendingConfirmation, EnrollClientError> {
        let key = self
            .state
            .finish(server_message)
            .map_err(|_| EnrollClientError::ProtocolViolation)?;
        let key: [u8; KEY_BYTES] = key
            .try_into()
            .map_err(|_| EnrollClientError::ProtocolViolation)?;
        let transcript = [
            ori_protocol::pairing::PAKE_CONTEXT,
            &self.client_message,
            server_message,
        ]
        .concat();
        let confirm_key = mac(
            &key,
            &[ori_protocol::pairing::CONFIRMATION_KEY_INFO, &transcript],
        )
        .ok_or(EnrollClientError::ProtocolViolation)?;
        let session_key = mac(
            &key,
            &[ori_protocol::pairing::PAYLOAD_KEY_INFO, &transcript],
        )
        .ok_or(EnrollClientError::ProtocolViolation)?;
        let client_confirmation = mac(&confirm_key, &[b"client"])
            .ok_or(EnrollClientError::ProtocolViolation)?
            .to_vec();
        let expected_server =
            mac(&confirm_key, &[b"server"]).ok_or(EnrollClientError::ProtocolViolation)?;
        Ok(PendingConfirmation {
            session_key: Zeroizing::new(session_key),
            expected_server: Zeroizing::new(expected_server),
            client_confirmation,
        })
    }
}

impl PendingConfirmation {
    /// Confirmation à poster au hub dans `enroll/finish`.
    pub fn client_confirmation(&self) -> &[u8] {
        &self.client_confirmation
    }

    /// Vérifie la confirmation du hub **en temps constant** — elle authentifie
    /// le hub, aucune charge n'est ouverte sans elle — puis ouvre la charge
    /// scellée : `nonce(24) || chiffré`, XChaCha20-Poly1305 sous la clé de
    /// session, mêmes données associées de domaine que le scellement.
    pub fn open(
        self,
        server_confirmation: &[u8],
        sealed: &[u8],
    ) -> Result<Vec<u8>, EnrollClientError> {
        if !constant_time_eq(&self.expected_server, server_confirmation) {
            return Err(EnrollClientError::HubAuthenticationFailed);
        }
        if sealed.len() < NONCE_BYTES {
            return Err(EnrollClientError::PayloadCorrupt);
        }
        let (nonce, ciphertext) = sealed.split_at(NONCE_BYTES);
        let cipher = XChaCha20Poly1305::new((&*self.session_key).into());
        cipher
            .decrypt(
                &XNonce::try_from(nonce).map_err(|_| EnrollClientError::PayloadCorrupt)?,
                Payload {
                    msg: ciphertext,
                    aad: SEAL_AAD,
                },
            )
            .map_err(|_| EnrollClientError::PayloadCorrupt)
    }
}
