//! Tests de contrat de l'enrôlement (ADR-069 v2, ADR-071) — vecteurs communs hub/CLI.

#![allow(clippy::unwrap_used)] // fichier de test uniquement

use ori_protocol::error::ErrorCode;
use ori_protocol::ids::MachineId;
use ori_protocol::pairing::{
    CONFIRMATION_KEY_INFO, CredentialKind, EncryptedPayload, EnrollFinishPayload,
    EnrollFinishRequest, EnrollFinishResponse, EnrollStartRequest, EnrollStartResponse,
    EnrollmentCode, KeyConfirmation, MachineName, PAKE_CONTEXT, PAYLOAD_KEY_INFO, PairingBlob,
    PairingBlobRejection, PairingHost, PakeMessage, UNIFORM_ENROLLMENT_ERROR,
};
use ori_protocol::tool::Risk;
use uuid::Uuid;

const BLOB: &str = "ori://pair?host=ori.home.arpa:8443&code=AB23EFGH&ca=sha256:\
                    0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn blob() -> PairingBlob {
    PairingBlob::parse(BLOB).unwrap()
}

fn pake_message() -> PakeMessage {
    PakeMessage::from_bytes(&[0x42; 32]).unwrap()
}

fn confirmation() -> KeyConfirmation {
    KeyConfirmation::from_bytes(&[0x24; 32]).unwrap()
}

#[test]
fn a_canonical_blob_round_trips() {
    assert_eq!(blob().to_string(), BLOB);
}

#[test]
fn a_blob_exposes_its_parts() {
    let blob = blob();
    assert_eq!(blob.host().as_str(), "ori.home.arpa:8443");
    assert_eq!(blob.code().as_str(), "AB23EFGH");
    assert_eq!(blob.ca_fingerprint()[0], 0x01);
    assert_eq!(blob.ca_fingerprint()[31], 0xef);
}

#[test]
fn blob_parameters_may_come_in_any_order() {
    let reordered = "ori://pair?code=AB23EFGH&ca=sha256:\
        0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
        &host=ori.home.arpa:8443";
    assert_eq!(PairingBlob::parse(reordered).unwrap(), blob());
}

#[test]
fn a_wrong_scheme_is_rejected() {
    assert_eq!(
        PairingBlob::parse("https://pair?host=h&code=AB23EFGH&ca=sha256:00"),
        Err(PairingBlobRejection::Scheme)
    );
}

#[test]
fn unknown_or_duplicate_parameters_are_rejected() {
    for raw in [
        "ori://pair?host=h&code=AB23EFGH&ca=sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef&extra=1",
        "ori://pair?host=a&host=b&code=AB23EFGH&ca=sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "ori://pair?host=h&code=AB23EFGH",
    ] {
        assert_eq!(
            PairingBlob::parse(raw),
            Err(PairingBlobRejection::Parameters),
            "{raw}"
        );
    }
}

#[test]
fn percent_encoding_is_rejected() {
    let encoded = BLOB.replace("ori.home.arpa", "ori%2Ehome.arpa");
    assert_eq!(
        PairingBlob::parse(&encoded),
        Err(PairingBlobRejection::PercentEncoding)
    );
}

#[test]
fn a_host_with_space_or_slash_is_rejected() {
    assert!(PairingHost::parse("evil host").is_none());
    assert!(PairingHost::parse("evil/path").is_none());
    assert!(PairingHost::parse("").is_none());
    assert!(PairingHost::parse("[::1]:8443").is_some());
}

#[test]
fn the_code_alphabet_excludes_ambiguous_characters() {
    assert!(EnrollmentCode::parse("AB23EFGH").is_some());
    assert!(EnrollmentCode::parse("ab23efgh").is_none()); // forme stricte : majuscules
    assert!(EnrollmentCode::parse("AB23EFG").is_none());
    for ambiguous in ["I", "L", "O"] {
        let code = format!("AB23EFG{ambiguous}");
        assert!(EnrollmentCode::parse(&code).is_none(), "{code}");
    }
    assert!(EnrollmentCode::parse("AB23EFG0").is_none());
    assert!(EnrollmentCode::parse("AB23EFG1").is_none());
}

#[test]
fn a_lowercase_code_in_a_blob_is_rejected() {
    let lower = BLOB.replace("AB23EFGH", "ab23efgh");
    assert_eq!(PairingBlob::parse(&lower), Err(PairingBlobRejection::Code));
}

#[test]
fn a_bad_ca_fingerprint_is_rejected() {
    let uppercase_hex = BLOB.replace(
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF",
    );
    assert_eq!(
        PairingBlob::parse(&uppercase_hex),
        Err(PairingBlobRejection::CaFingerprint)
    );
    let short = BLOB.replace(
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "0123456789abcdef",
    );
    assert_eq!(
        PairingBlob::parse(&short),
        Err(PairingBlobRejection::CaFingerprint)
    );
}

#[test]
fn hex_bytes_enforce_their_bounds_and_charset() {
    assert!(PakeMessage::parse(&"ab".repeat(32)).is_ok());
    assert!(PakeMessage::parse(&"ab".repeat(31)).is_err()); // trop court
    assert!(PakeMessage::parse(&"ab".repeat(65)).is_err()); // au-delà de la borne
    assert!(PakeMessage::parse(&"AB".repeat(32)).is_err()); // majuscules interdites
    assert!(PakeMessage::parse("zz").is_err());
    let roundtrip = PakeMessage::from_bytes(&[0x5au8; 33]).unwrap();
    assert_eq!(roundtrip.to_bytes(), vec![0x5au8; 33]);
}

#[test]
fn the_credential_kind_uses_its_wire_name() {
    assert_eq!(
        serde_json::to_string(&CredentialKind::OriM1).unwrap(),
        r#""ori_m1""#
    );
}

#[test]
fn a_start_request_round_trips_and_rejects_unknown_fields() {
    let request = EnrollStartRequest {
        pake_message: pake_message(),
        supported_credential_kinds: vec![CredentialKind::OriM1],
        machine_name: MachineName::parse("PC du bureau").unwrap(),
    };
    let json = serde_json::to_string(&request).unwrap();
    assert!(json.contains("supported_credential_kinds"));
    assert_eq!(
        serde_json::from_str::<EnrollStartRequest>(&json).unwrap(),
        request
    );
    let tampered = json.replace('}', ",\"is_admin\":true}");
    assert!(serde_json::from_str::<EnrollStartRequest>(&tampered).is_err());
}

#[test]
fn both_passes_round_trip() {
    let start = EnrollStartResponse {
        pake_message: pake_message(),
    };
    let json = serde_json::to_string(&start).unwrap();
    assert_eq!(
        serde_json::from_str::<EnrollStartResponse>(&json).unwrap(),
        start
    );

    let finish = EnrollFinishRequest {
        confirmation: confirmation(),
    };
    let json = serde_json::to_string(&finish).unwrap();
    assert_eq!(
        serde_json::from_str::<EnrollFinishRequest>(&json).unwrap(),
        finish
    );

    let response = EnrollFinishResponse {
        confirmation: confirmation(),
        encrypted_payload: EncryptedPayload::from_bytes(&[0x11; 64]).unwrap(),
    };
    let json = serde_json::to_string(&response).unwrap();
    assert_eq!(
        serde_json::from_str::<EnrollFinishResponse>(&json).unwrap(),
        response
    );
}

#[test]
fn the_finish_payload_carries_the_full_attestation() {
    let payload = EnrollFinishPayload {
        credential: "ori_m1_secret".to_owned(),
        credential_kind: CredentialKind::OriM1,
        machine_id: MachineId::from_uuid(Uuid::from_u128(7)),
        ca_certificate_pem: "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n"
            .to_owned(),
        risk_ceiling: Risk::WriteReversible,
    };
    let json = serde_json::to_string(&payload).unwrap();
    assert!(json.contains(r#""risk_ceiling":"write_reversible""#));
    assert_eq!(
        serde_json::from_str::<EnrollFinishPayload>(&json).unwrap(),
        payload
    );
}

#[test]
fn machine_names_reject_control_characters() {
    assert!(MachineName::parse("PC du bureau").is_ok());
    assert!(MachineName::parse("PC\u{1b}[2J").is_err()); // échappement ANSI
    assert!(MachineName::parse("").is_err());
    assert!(MachineName::parse(&"x".repeat(65)).is_err());
}

#[test]
fn the_uniform_error_code_is_valid_in_the_auth_domain() {
    assert!(ErrorCode::parse(UNIFORM_ENROLLMENT_ERROR).is_ok());
}

#[test]
fn domain_separation_constants_are_distinct() {
    assert_ne!(PAKE_CONTEXT, CONFIRMATION_KEY_INFO);
    assert_ne!(CONFIRMATION_KEY_INFO, PAYLOAD_KEY_INFO);
}

#[test]
fn an_unknown_credential_kind_is_tolerated_in_negotiation() {
    // Un client du futur offre ori_m2 avec repli ori_m1 : la requête doit
    // se désérialiser pour que le hub choisisse le repli — sinon la
    // négociation d'ADR-071 est lettre morte.
    let json = r#"{"pake_message":""#.to_owned()
        + &"ab".repeat(32)
        + r#"","supported_credential_kinds":["ori_m2","ori_m1"],"machine_name":"PC"}"#;
    let request: EnrollStartRequest = serde_json::from_str(&json).unwrap();
    assert_eq!(
        request.supported_credential_kinds,
        vec![CredentialKind::Unknown, CredentialKind::OriM1]
    );
}

#[test]
fn debug_output_never_shows_the_credential() {
    let payload = EnrollFinishPayload {
        credential: "valeur specimen ne pas divulguer".to_owned(),
        credential_kind: CredentialKind::OriM1,
        machine_id: MachineId::from_uuid(Uuid::from_u128(7)),
        ca_certificate_pem: "pem".to_owned(),
        risk_ceiling: Risk::Read,
    };
    let debug = format!("{payload:?}");
    assert!(
        !debug.contains("valeur specimen ne pas divulguer"),
        "{debug}"
    );
    assert!(debug.contains("redacted"));
}

#[test]
fn debug_output_never_shows_the_enrollment_code() {
    let blob = blob();
    let debug = format!("{blob:?}");
    assert!(!debug.contains("AB23EFGH"), "{debug}");
    let code = EnrollmentCode::parse("AB23EFGH").unwrap();
    assert!(!format!("{code:?}").contains("AB23EFGH"));
}
