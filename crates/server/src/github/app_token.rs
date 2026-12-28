//! The App's key and the JWT it signs: what the loop presents to GitHub as the app.

use anyhow::{anyhow, bail, Context, Result};
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs1v15::Signature;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::PrivateKey;
use sha2::Sha256;

/// The stored app with its credentials decrypted for the moment they are used.
/// It never leaves this module's callers: the screen sees `provider`, `app_id`,
/// and `connected`, the runner sees a minted token.
pub struct StoredApp {
    pub app_id: String,
    pub private_key: String,
    /// GitHub's slug for the app, once `GET /app` has named it.
    pub slug: Option<String>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// Ten minutes is GitHub's ceiling for an app JWT; a token minted for a run is
/// used immediately, so being wrong about the clock is the only real risk.
const TOKEN_TTL_SECS: i64 = 600;

/// Parse either PEM form, because the screen accepts what the user copied out of
/// GitHub, and the two forms are one line apart.
pub(super) fn parse_key(private_key: &str) -> Result<PrivateKey> {
    PrivateKey::from_pkcs1_pem(private_key)
        .or_else(|_| PrivateKey::from_pkcs8_pem(private_key))
        .map_err(|error| anyhow!("this is not an RSA private key in PEM form: {error}"))
}

/// Whether the stored key can still produce a signature. Parsing is not enough:
/// the honest answer comes from signing something, which is what a token would
/// have to do anyway.
pub fn can_sign(private_key: &str) -> bool {
    match parse_key(private_key) {
        Ok(key) => sign(SigningKey::new(key), b"hulahoop-connection-probe").is_ok(),
        Err(_) => false,
    }
}

fn sign(signing_key: SigningKey<Sha256>, message: &[u8]) -> Result<Signature> {
    signing_key
        .try_sign(message)
        .map_err(|error| anyhow!("the key could not sign: {error}"))
}

/// The bearer token a role uses to act as the app: a JWT whose `iss` is the app
/// id and whose signature only the app's key can make.
pub fn mint_token(app_id: &str, private_key: &str) -> Result<String> {
    if app_id.trim().is_empty() {
        bail!("a github app needs an app id to identify itself");
    }
    token_at(app_id, private_key, chrono::Utc::now().timestamp())
}

/// The token for the clock reading `now`, kept apart from the clock so a
/// fixed claim set can be compared with a recorded signature.
pub(super) fn token_at(app_id: &str, private_key: &str, now: i64) -> Result<String> {
    let key = parse_key(private_key)?;
    let header = serde_json::json!({ "alg": "RS256", "typ": "JWT" });
    let claims = serde_json::json!({
        "iat": now - 60,
        "exp": now + TOKEN_TTL_SECS,
        "iss": app_id,
    });
    let signing_input = format!(
        "{}.{}",
        base64url(serde_json::to_vec(&header)?.as_slice()),
        base64url(serde_json::to_vec(&claims)?.as_slice())
    );
    let signature = sign(SigningKey::new(key), signing_input.as_bytes())
        .context("minting a github app token")?;
    Ok(format!(
        "{signing_input}.{}",
        base64url(&signature.to_bytes())
    ))
}

/// base64url without padding, which is what a JWT segment is.
pub(super) fn base64url(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(triple >> 18) as usize & 0x3f] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 0x3f] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(triple >> 6) as usize & 0x3f] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[triple as usize & 0x3f] as char);
        }
    }
    out
}
