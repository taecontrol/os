use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::rand::{SecureRandom, SystemRandom};

pub const MAX_PLAINTEXT_BYTES: usize = 3_993;
pub const RECORD_SIZE: u32 = 4_096;
const SALT_BYTES: usize = 16;
const PUBLIC_KEY_BYTES: usize = 65;
const AUTH_SECRET_BYTES: usize = 16;
const CEK_BYTES: usize = 16;
const NONCE_BYTES: usize = 12;
const IKM_BYTES: usize = 32;
const KEY_INFO_PREFIX: &[u8] = b"WebPush: info\0";
const CEK_INFO: &[u8] = b"Content-Encoding: aes128gcm\0";
const NONCE_INFO: &[u8] = b"Content-Encoding: nonce\0";
const RECORD_DELIMITER: u8 = 0x02;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptoError {
    PayloadTooLarge,
    InvalidPeerKey,
    InvalidAuthSecret,
    RandomFailed,
    KeyDerivationFailed,
    SealFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DerivedKeys {
    pub ikm: [u8; IKM_BYTES],
    pub cek: [u8; CEK_BYTES],
    pub nonce: [u8; NONCE_BYTES],
}

struct FixedLen(usize);

impl KeyType for FixedLen {
    fn len(&self) -> usize {
        self.0
    }
}

pub fn encrypt(ua_public: &[u8], auth_secret: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if plaintext.len() > MAX_PLAINTEXT_BYTES {
        return Err(CryptoError::PayloadTooLarge);
    }
    if ua_public.len() != PUBLIC_KEY_BYTES {
        return Err(CryptoError::InvalidPeerKey);
    }
    if auth_secret.len() != AUTH_SECRET_BYTES {
        return Err(CryptoError::InvalidAuthSecret);
    }

    let rng = SystemRandom::new();
    let ephemeral = EphemeralPrivateKey::generate(&ECDH_P256, &rng).map_err(|_| CryptoError::RandomFailed)?;
    let as_public_bytes = ephemeral
        .compute_public_key()
        .map_err(|_| CryptoError::KeyDerivationFailed)?;
    let as_public = as_public_bytes.as_ref();

    let mut salt = [0u8; SALT_BYTES];
    rng.fill(&mut salt).map_err(|_| CryptoError::RandomFailed)?;

    let ecdh_secret = agree_ephemeral(ephemeral, &UnparsedPublicKey::new(&ECDH_P256, ua_public), |shared| {
        shared.to_vec()
    })
    .map_err(|_| CryptoError::InvalidPeerKey)?;

    let keys = derive_keys(&ecdh_secret, auth_secret, ua_public, as_public, &salt)?;
    seal_record(&keys, &salt, as_public, plaintext)
}

pub fn derive_keys(
    ecdh_secret: &[u8],
    auth_secret: &[u8],
    ua_public: &[u8],
    as_public: &[u8],
    salt: &[u8; SALT_BYTES],
) -> Result<DerivedKeys, CryptoError> {
    if ua_public.len() != PUBLIC_KEY_BYTES || as_public.len() != PUBLIC_KEY_BYTES {
        return Err(CryptoError::InvalidPeerKey);
    }
    if auth_secret.len() != AUTH_SECRET_BYTES {
        return Err(CryptoError::InvalidAuthSecret);
    }

    let prk_key = Salt::new(HKDF_SHA256, auth_secret).extract(ecdh_secret);

    let mut key_info = Vec::with_capacity(KEY_INFO_PREFIX.len() + PUBLIC_KEY_BYTES * 2);
    key_info.extend_from_slice(KEY_INFO_PREFIX);
    key_info.extend_from_slice(ua_public);
    key_info.extend_from_slice(as_public);

    let mut ikm = [0u8; IKM_BYTES];
    let key_info_slices = [key_info.as_slice()];
    prk_key
        .expand(&key_info_slices, FixedLen(IKM_BYTES))
        .map_err(|_| CryptoError::KeyDerivationFailed)?
        .fill(&mut ikm)
        .map_err(|_| CryptoError::KeyDerivationFailed)?;

    let prk = Salt::new(HKDF_SHA256, salt).extract(&ikm);

    let mut cek = [0u8; CEK_BYTES];
    prk.expand(&[CEK_INFO], FixedLen(CEK_BYTES))
        .map_err(|_| CryptoError::KeyDerivationFailed)?
        .fill(&mut cek)
        .map_err(|_| CryptoError::KeyDerivationFailed)?;

    let mut nonce = [0u8; NONCE_BYTES];
    prk.expand(&[NONCE_INFO], FixedLen(NONCE_BYTES))
        .map_err(|_| CryptoError::KeyDerivationFailed)?
        .fill(&mut nonce)
        .map_err(|_| CryptoError::KeyDerivationFailed)?;

    Ok(DerivedKeys { ikm, cek, nonce })
}

pub fn seal_record(
    keys: &DerivedKeys,
    salt: &[u8; SALT_BYTES],
    as_public: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if plaintext.len() > MAX_PLAINTEXT_BYTES {
        return Err(CryptoError::PayloadTooLarge);
    }
    if as_public.len() != PUBLIC_KEY_BYTES {
        return Err(CryptoError::InvalidPeerKey);
    }

    let unbound = UnboundKey::new(&AES_128_GCM, &keys.cek).map_err(|_| CryptoError::SealFailed)?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(keys.nonce);

    let mut ciphertext = Vec::with_capacity(plaintext.len() + 1 + AES_128_GCM.tag_len());
    ciphertext.extend_from_slice(plaintext);
    ciphertext.push(RECORD_DELIMITER);
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut ciphertext)
        .map_err(|_| CryptoError::SealFailed)?;

    let mut record = Vec::with_capacity(SALT_BYTES + 4 + 1 + PUBLIC_KEY_BYTES + ciphertext.len());
    record.extend_from_slice(salt);
    record.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    record.push(PUBLIC_KEY_BYTES as u8);
    record.extend_from_slice(as_public);
    record.extend_from_slice(&ciphertext);

    Ok(record)
}
