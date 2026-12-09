//! The ID token's claims: who signed in (`sub`). The client is given the `basic` scope only, so the token carries no
//! email address or name; what the app shows comes from whoami (`whoami.rs`).
//!
//! The signature is not checked. The app gets the ID token straight from the token endpoint, over TLS to
//! auth.actuaria.io (no redirects, see `token::post`), which OpenID Connect Core (3.1.3.7, step 6) accepts in place of
//! the signature. The claims are still checked: the issuer, the audience, the expiry and, on sign-in, the nonce.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;

use crate::Error;

/// Leeway for clocks that are a little off.
const SKEW_SECS: u64 = 120;
/// Keycloak's `sub` is a UUID; anything far longer is not one of its tokens.
const MAX_SUB: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub sub: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    exp: u64,
    sub: String,
    azp: Option<String>,
    nonce: Option<String>,
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Check `id_token`'s claims against the realm's `issuer` (and its nonce, when one is expected) and say who it is for.
pub fn identity(id_token: &str, issuer: &str, nonce: Option<&str>, now: u64) -> Result<Identity, Error> {
    let bad = |why: &str| Error::Invalid(format!("the ID token {why}"));
    let mut parts = id_token.split('.');
    let (Some(_), Some(payload), Some(_), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(bad("is malformed"));
    };
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).map_err(|_| bad("is malformed"))?;
    let c: Claims = serde_json::from_slice(&bytes).map_err(|_| bad("is missing claims"))?;
    if c.iss != issuer {
        return Err(bad("is from another issuer"));
    }
    let for_us = match &c.aud {
        Audience::One(a) => a == crate::CLIENT_ID,
        Audience::Many(v) => v.iter().any(|a| a == crate::CLIENT_ID),
    };
    if !for_us || c.azp.as_deref().is_some_and(|a| a != crate::CLIENT_ID) {
        return Err(bad("is for another app"));
    }
    if c.exp + SKEW_SECS < now {
        return Err(bad("has expired (is the computer's clock right?)"));
    }
    if let Some(n) = nonce
        && c.nonce.as_deref() != Some(n)
    {
        return Err(bad("doesn't belong to this sign-in"));
    }
    if c.sub.is_empty() || c.sub.len() > MAX_SUB || c.sub.chars().any(|ch| ch.is_control()) {
        return Err(bad("names no one"));
    }
    Ok(Identity { sub: c.sub })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn token(claims: serde_json::Value) -> String {
        let enc = |v: &serde_json::Value| URL_SAFE_NO_PAD.encode(serde_json::to_vec(v).unwrap());
        format!("{}.{}.sig", enc(&json!({"alg":"RS256","typ":"JWT"})), enc(&claims))
    }

    fn good() -> serde_json::Value {
        json!({"iss": crate::ISSUER, "aud": crate::CLIENT_ID, "azp": crate::CLIENT_ID, "exp": 2_000, "sub": "u-1",
               "nonce": "n1"})
    }

    fn with(k: &str, v: serde_json::Value) -> String {
        let mut c = good();
        c[k] = v;
        token(c)
    }

    #[test]
    fn reads_who_signed_in() {
        let who = identity(&token(good()), crate::ISSUER, Some("n1"), 1_000).unwrap();
        assert_eq!(who, Identity { sub: "u-1".into() });
        // On refresh there is no nonce to check.
        assert!(identity(&token(good()), crate::ISSUER, None, 1_000).is_ok());
        assert!(identity(&with("aud", json!(["account", crate::CLIENT_ID])), crate::ISSUER, Some("n1"), 1_000).is_ok());
        // The client's tokens carry no email address (the `basic` scope): none is needed.
        assert!(identity(&with("email", json!("ada@example.com")), crate::ISSUER, None, 1_000).is_ok());
    }

    #[test]
    fn refuses_tokens_that_dont_hold_up() {
        for (t, nonce, now) in [
            (with("iss", json!("https://auth.actuaria.io/realms/other")), Some("n1"), 1_000),
            (with("aud", json!("account")), Some("n1"), 1_000),
            (with("aud", json!(["account"])), Some("n1"), 1_000),
            (with("azp", json!("account")), Some("n1"), 1_000),
            (token(good()), Some("n2"), 1_000),
            (with("nonce", serde_json::Value::Null), Some("n1"), 1_000),
            (token(good()), Some("n1"), 2_000 + SKEW_SECS + 1),
            (with("sub", json!("")), Some("n1"), 1_000),
            (with("sub", json!("x".repeat(MAX_SUB + 1))), Some("n1"), 1_000),
            ("a.b".to_string(), None, 1_000),
            ("a.b.c.d".to_string(), None, 1_000),
            ("a.!!!.c".to_string(), None, 1_000),
        ] {
            assert!(matches!(identity(&t, crate::ISSUER, nonce, now), Err(Error::Invalid(_))), "{t}");
        }
    }
}
