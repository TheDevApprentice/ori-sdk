//! Interopérabilité des deux rôles de production, jouée dans le dépôt de la spec :
//! client et serveur complets, cryptographie réelle des deux côtés, jamais
//! simulée. C'est ce fichier qui fige la compatibilité filaire — toute divergence
//! de dérivation entre les rôles y casse immédiatement.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // fichier de test uniquement

use ori_pairing::{Confirmation, EnrollClientError, EnrollmentClient, HubEnrollment};

const CODE: &str = "AAAAAAAB";

#[test]
fn client_and_server_complete_a_full_enrollment() {
    let server = HubEnrollment::new();
    let (client, client_message) = EnrollmentClient::start(CODE);
    let server_message = server.begin(CODE.as_bytes(), &client_message).unwrap();
    // 33 octets — la forme Ed25519 documentée.
    assert_eq!(server_message.len(), 33);
    let pending = client.finish(&server_message).unwrap();
    let outcome = server.confirm(pending.client_confirmation()).unwrap();
    let Confirmation::Confirmed {
        server_confirmation,
    } = outcome
    else {
        panic!("le hub doit confirmer")
    };
    assert_eq!(server_confirmation.len(), 32);
    // La charge finale se scelle — nonce(24) || chiffré+étiquette — puis s'ouvre.
    let sealed = server.seal(b"charge utile de test").unwrap();
    assert!(sealed.len() > 24 + 20);
    let opened = pending.open(&server_confirmation, &sealed).unwrap();
    assert_eq!(opened, b"charge utile de test");
}

#[test]
fn a_wrong_code_never_confirms() {
    // Le client tape un autre code que celui du hub — le cœur du PAKE.
    let server = HubEnrollment::new();
    let (client, client_message) = EnrollmentClient::start("ZZZZZZZ2");
    let server_message = server.begin(CODE.as_bytes(), &client_message).unwrap();
    let pending = client.finish(&server_message).unwrap();
    assert_eq!(
        server.confirm(pending.client_confirmation()).unwrap(),
        Confirmation::Rejected
    );
    // Session morte : sceller est impossible.
    assert!(server.seal(b"x").is_err());
}

#[test]
fn a_garbled_client_message_still_gets_a_shaped_answer_then_rejects() {
    // Anti-oracle : même un message client tronqué reçoit une réponse de
    // forme identique ; l'échec n'apparaît qu'à la confirmation.
    let server = HubEnrollment::new();
    let server_message = server.begin(CODE.as_bytes(), &[0xff; 5]).unwrap();
    assert_eq!(server_message.len(), 33);
    assert_eq!(server.confirm(&[0x11; 32]).unwrap(), Confirmation::Rejected);
}

#[test]
fn confirm_without_begin_is_rejected() {
    let server = HubEnrollment::new();
    assert_eq!(server.confirm(&[0x11; 32]).unwrap(), Confirmation::Rejected);
}

#[test]
fn a_tampered_confirmation_is_rejected() {
    let server = HubEnrollment::new();
    let (client, client_message) = EnrollmentClient::start(CODE);
    let server_message = server.begin(CODE.as_bytes(), &client_message).unwrap();
    let pending = client.finish(&server_message).unwrap();
    let mut confirmation = pending.client_confirmation().to_vec();
    confirmation[0] ^= 1;
    assert_eq!(
        server.confirm(&confirmation).unwrap(),
        Confirmation::Rejected
    );
}

#[test]
fn restarting_begin_replaces_the_session() {
    let server = HubEnrollment::new();
    let (first, first_message) = EnrollmentClient::start(CODE);
    drop(first);
    server.begin(CODE.as_bytes(), &first_message).unwrap();
    // Le client recommence — la nouvelle passe prévaut.
    let (second, second_message) = EnrollmentClient::start(CODE);
    let server_message = server.begin(CODE.as_bytes(), &second_message).unwrap();
    let pending = second.finish(&server_message).unwrap();
    assert!(matches!(
        server.confirm(pending.client_confirmation()).unwrap(),
        Confirmation::Confirmed { .. }
    ));
}

#[test]
fn the_client_refuses_a_hub_that_cannot_prove_the_code() {
    // La confirmation du hub authentifie le hub : une forge doit être refusée
    // avant tout déchiffrement de la charge.
    let server = HubEnrollment::new();
    let (client, client_message) = EnrollmentClient::start(CODE);
    let server_message = server.begin(CODE.as_bytes(), &client_message).unwrap();
    let pending = client.finish(&server_message).unwrap();
    let forged = [0_u8; 32];
    let result = pending.open(&forged, b"nonce-et-chiffre-quelconques............");
    assert!(matches!(
        result,
        Err(EnrollClientError::HubAuthenticationFailed)
    ));
}

#[test]
fn the_client_normalizes_a_lowercase_code_with_spaces() {
    // Saisie utilisateur réaliste : minuscules et espaces — l'alphabet est
    // exclusivement majuscule, la saisie doit fonctionner.
    let server = HubEnrollment::new();
    let (client, client_message) = EnrollmentClient::start("aaaa aaab");
    let server_message = server.begin(CODE.as_bytes(), &client_message).unwrap();
    let pending = client.finish(&server_message).unwrap();
    assert!(matches!(
        server.confirm(pending.client_confirmation()).unwrap(),
        Confirmation::Confirmed { .. }
    ));
}

#[test]
fn a_corrupted_payload_is_not_opened() {
    let server = HubEnrollment::new();
    let (client, client_message) = EnrollmentClient::start(CODE);
    let server_message = server.begin(CODE.as_bytes(), &client_message).unwrap();
    let pending = client.finish(&server_message).unwrap();
    let Confirmation::Confirmed {
        server_confirmation,
    } = server.confirm(pending.client_confirmation()).unwrap()
    else {
        panic!("le hub doit confirmer")
    };
    let mut sealed = server.seal(b"charge").unwrap();
    let last = sealed.len() - 1;
    sealed[last] ^= 1;
    assert!(matches!(
        pending.open(&server_confirmation, &sealed),
        Err(EnrollClientError::PayloadCorrupt)
    ));
}
