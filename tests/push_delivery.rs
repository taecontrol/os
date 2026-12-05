use app::gate::{Claims, EntryId};
use app::inbox::Status;
use app::models::Outcome;
use app::notifications::{Arguments, DETAILS_MAX_CHARS, Draft, InputProblem, MESSAGE_MAX_CHARS};
use app::push::crypto::{self, MAX_PLAINTEXT_BYTES};
use app::push::transport::{Endpoint, Outgoing};
use app::push::{self, Message};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::time::Timestamp;
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED, ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};

fn decode_b64(encoded: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(encoded).expect("valid base64url")
}

#[test]
fn rfc_8291_appendix_a_vector_matches_derived_keys_and_ciphertext() {
    let ecdh_secret = decode_b64("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
    let auth_secret = decode_b64("BTBZMqHH6r4Tts7J_aSIgg");
    let ua_public =
        decode_b64("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4");
    let as_public =
        decode_b64("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8");
    let salt: [u8; 16] = decode_b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().expect("16-byte salt");
    let plaintext = b"When I grow up, I want to be a watermelon";

    let keys = crypto::derive_keys(&ecdh_secret, &auth_secret, &ua_public, &as_public, &salt).expect("derive");

    assert_eq!(
        URL_SAFE_NO_PAD.encode(keys.ikm),
        "S4lYMb_L0FxCeq0WhDx813KgSYqU26kOyzWUdsXYyrg"
    );
    assert_eq!(URL_SAFE_NO_PAD.encode(keys.cek), "oIhVW04MRdy2XN9CiKLxTg");
    assert_eq!(URL_SAFE_NO_PAD.encode(keys.nonce), "4h_95klXJ5E_qnoN");

    let record = crypto::seal_record(&keys, &salt, &as_public, plaintext).expect("seal");
    let mut expected = decode_b64(
        "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
    );
    expected.extend_from_slice(&decode_b64(
        "8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEsbI_0LpXMuGvnzQ",
    ));
    assert_eq!(record, expected);
}

#[test]
fn push_encryption_round_trips_with_ephemeral_browser_key() {
    let rng = SystemRandom::new();
    let ua_private = EphemeralPrivateKey::generate(&ECDH_P256, &rng).expect("ua key");
    let ua_public = ua_private.compute_public_key().expect("ua pub");
    let auth_secret = [7u8; 16];
    let plaintext = br#"{"web_push":8030,"notification":{"title":"Claude Code","body":"Build green","navigate":"https://os.example/inbox/9"}}"#;

    let record = crypto::encrypt(ua_public.as_ref(), &auth_secret, plaintext).expect("encrypt");
    assert!(record.len() <= 4_096);

    let salt: [u8; 16] = record[..16].try_into().expect("salt");
    assert_eq!(u32::from_be_bytes(record[16..20].try_into().unwrap()), 4_096);
    assert_eq!(record[20], 65);
    let as_public = &record[21..86];
    let mut ciphertext = record[86..].to_vec();

    let shared = agree_ephemeral(ua_private, &UnparsedPublicKey::new(&ECDH_P256, as_public), |secret| {
        secret.to_vec()
    })
    .expect("ecdh");
    let keys = crypto::derive_keys(&shared, &auth_secret, ua_public.as_ref(), as_public, &salt).expect("derive");
    let opener = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &keys.cek).expect("cek"));
    let opened = opener
        .open_in_place(Nonce::assume_unique_for_key(keys.nonce), Aad::empty(), &mut ciphertext)
        .expect("decrypt");
    assert_eq!(opened.last().copied(), Some(0x02));
    assert_eq!(&opened[..opened.len() - 1], plaintext);
}

#[test]
fn vapid_jwt_verifies_against_derived_public_key() {
    let encoded_private = push::new_private_key().expect("generate key");
    let pkcs8 = decode_b64(&encoded_private);
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, &SystemRandom::new()).expect("pair");
    let public_b64 = URL_SAFE_NO_PAD.encode(pair.public_key());

    let now = 1_796_400_000_i64;
    let header = push::vapid::authorization_header(
        &pair,
        &public_b64,
        "https://web.push.apple.com",
        "https://os.example",
        now,
    )
    .expect("vapid");

    let rest = header.strip_prefix("vapid t=").expect("prefix");
    let (jwt, key) = rest.split_once(", k=").expect("parts");
    assert_eq!(key, public_b64);

    let segments: Vec<&str> = jwt.split('.').collect();
    assert_eq!(segments.len(), 3);
    let signing_input = format!("{}.{}", segments[0], segments[1]);
    let signature = decode_b64(segments[2]);
    ring::signature::UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, pair.public_key().as_ref())
        .verify(signing_input.as_bytes(), &signature)
        .expect("valid es256 signature");

    let claims: serde_json::Value = serde_json::from_slice(&decode_b64(segments[1])).expect("claims json");
    assert_eq!(claims["aud"], "https://web.push.apple.com");
    assert_eq!(claims["sub"], "https://os.example");
    assert_eq!(claims["exp"], now + 3_600);
}

#[test]
fn declarative_payload_and_redaction_enforce_bounds_and_secrecy() {
    let message = Message {
        title: &"A".repeat(64),
        body: &"🔥".repeat(200),
        navigate: "https://os.example/inbox/99999999",
    };
    let payload = push::build_declarative_payload(&message).expect("payload fits");
    assert!(payload.len() <= MAX_PLAINTEXT_BYTES);
    let json: serde_json::Value = serde_json::from_slice(&payload).expect("json");
    assert_eq!(json["web_push"], 8030);
    assert_eq!(json["notification"]["navigate"], "https://os.example/inbox/99999999");
    assert!(json["notification"].get("lang").is_none());

    let secret_path = "super-secret-apple-capability-token-987654321";
    let outgoing = Outgoing {
        subscription_id: 42,
        endpoint: Endpoint::new(format!("https://web.push.apple.com/{secret_path}")),
        authorization: "vapid t=secret.jwt.sig, k=secretpub".to_owned(),
        body: vec![1, 2, 3],
    };
    let debug = format!("{outgoing:?}");
    assert!(!debug.contains(secret_path));
    assert!(!debug.contains("secret.jwt.sig"));
    assert!(debug.contains("Endpoint(..)"));
}

#[test]
fn draft_and_claims_enforce_limits_and_sanitization() {
    let ok_args = Arguments {
        message: "🔥".repeat(MESSAGE_MAX_CHARS),
        details: Some("   ".to_owned()),
        purpose: Some("  Tell\t\nyou\u{202E} about deploy  ".to_owned()),
        session: Some("x".repeat(128)),
    };
    let draft = Draft::parse(&ok_args).expect("valid");
    assert_eq!(draft.message.chars().count(), MESSAGE_MAX_CHARS);
    assert_eq!(draft.details, None);

    let claims = Claims::from_client(ok_args.purpose.as_deref(), Some(&"x".repeat(200)));
    assert_eq!(claims.purpose(), Some("Tell you about deploy"));
    assert_eq!(claims.session().map(|s| s.chars().count()), Some(128));

    let trailing_space = Arguments {
        message: format!("{} ", "a".repeat(MESSAGE_MAX_CHARS)),
        details: None,
        purpose: None,
        session: None,
    };
    assert_eq!(
        Draft::parse(&trailing_space),
        Err(InputProblem::MessageTooLong(MESSAGE_MAX_CHARS + 1))
    );

    let blank_details_too_long = Arguments {
        message: "ok".to_owned(),
        details: Some(" ".repeat(DETAILS_MAX_CHARS + 1)),
        purpose: None,
        session: None,
    };
    assert_eq!(
        Draft::parse(&blank_details_too_long),
        Err(InputProblem::DetailsTooLong(DETAILS_MAX_CHARS + 1))
    );

    let session_too_long = Arguments {
        message: "ok".to_owned(),
        details: None,
        purpose: None,
        session: Some("x".repeat(129)),
    };
    assert_eq!(Draft::parse(&session_too_long), Err(InputProblem::Malformed));

    assert!(serde_json::from_str::<Arguments>(r#"{"message":"ok","details":null}"#).is_err());
    assert!(serde_json::from_str::<Arguments>(r#"{"message":"ok","purpose":null}"#).is_err());
    assert!(serde_json::from_str::<Arguments>(r#"{"message":"ok","session":null}"#).is_err());

    let bidi_message = Arguments {
        message: "hello \u{202E}world".to_owned(),
        details: None,
        purpose: None,
        session: None,
    };
    assert_eq!(
        Draft::parse(&bidi_message),
        Err(InputProblem::MessageForbiddenCharacters)
    );
}

#[test]
fn inbox_status_derives_in_progress_and_interrupted_from_elapsed_time() {
    let start = Timestamp::from_second(1_796_400_000).expect("ts");
    let before = Timestamp::from_second(1_796_400_119).expect("ts");
    let at_threshold = Timestamp::from_second(1_796_400_120).expect("ts");

    assert_eq!(Status::of(None, start, before), Status::InProgress);
    assert_eq!(Status::of(None, start, at_threshold), Status::Interrupted);
    assert_eq!(
        Status::of(Some(Outcome::Succeeded), start, at_threshold),
        Status::Succeeded
    );
    assert_eq!(EntryId(5).0, 5);
}
