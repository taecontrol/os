use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::SystemRandom;
use ring::signature::EcdsaKeyPair;
use serde::Serialize;

const JWT_HEADER: &str = r#"{"typ":"JWT","alg":"ES256"}"#;
const TOKEN_LIFETIME_SECONDS: i64 = 3_600;

#[derive(Serialize)]
struct Claims<'a> {
    aud: &'a str,
    exp: i64,
    sub: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VapidError {
    SerializeFailed,
    SignFailed,
}

pub fn authorization_header(
    pair: &EcdsaKeyPair,
    public_key: &str,
    audience: &str,
    subject: &str,
    now_unix: i64,
) -> Result<String, VapidError> {
    let jwt = sign_jwt(pair, audience, subject, now_unix)?;
    Ok(format!("vapid t={jwt}, k={public_key}"))
}

pub fn sign_jwt(pair: &EcdsaKeyPair, audience: &str, subject: &str, now_unix: i64) -> Result<String, VapidError> {
    let header = URL_SAFE_NO_PAD.encode(JWT_HEADER);
    let claims = Claims {
        aud: audience,
        exp: now_unix + TOKEN_LIFETIME_SECONDS,
        sub: subject,
    };
    let payload_json = serde_json::to_vec(&claims).map_err(|_| VapidError::SerializeFailed)?;
    let payload = URL_SAFE_NO_PAD.encode(payload_json);
    let signing_input = format!("{header}.{payload}");

    let signature = pair
        .sign(&SystemRandom::new(), signing_input.as_bytes())
        .map_err(|_| VapidError::SignFailed)?;
    let encoded_signature = URL_SAFE_NO_PAD.encode(signature.as_ref());

    Ok(format!("{signing_input}.{encoded_signature}"))
}
