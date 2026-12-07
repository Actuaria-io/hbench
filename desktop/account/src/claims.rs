//! The ID token's claims: who signed in.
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
const MAX_EMAIL: usize = 254;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub sub: String,
    pub email: String,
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
    email: Option<String>,
    preferred_username: Option<String>,
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Check `id_token`'s claims (and its nonce, when one is expected) and say who it is for.
pub fn identity(id_token: &str, nonce: Option<&str>, now: u64) -> Result<Identity, Error> {
    let bad = |why: &str| Error::Invalid(format!("the ID token {why}"));
    let mut parts = id_token.split('.');
    let (Some(_), Some(payload), Some(_), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(bad("is malformed"));
    };
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).map_err(|_| bad("is malformed"))?;
    let c: Claims = serde_json::from_slice(&bytes).map_err(|_| bad("is missing claims"))?;
    if c.iss != crate::ISSUER {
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
    if c.sub.is_empty() {
        return Err(bad("names no one"));
    }
    let email = c
        .email
        .or(c.preferred_username)
        .map(|e| e.trim().chars().filter(|ch| !ch.is_control()).collect::<String>())
        .filter(|e| !e.is_empty() && e.len() <= MAX_EMAIL)
        .ok_or_else(|| bad("has no email address"))?;
    Ok(Identity { sub: c.sub, email })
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
               "nonce": "n1", "email": "ada@example.com", "preferred_username": "ada"})
    }

    fn with(k: &str, v: serde_json::Value) -> String {
        let mut c = good();
        c[k] = v;
        token(c)
    }

    #[test]
    fn reads_who_signed_in() {
        let who = identity(&token(good()), Some("n1"), 1_000).unwrap();
        assert_eq!(who, Identity { sub: "u-1".into(), email: "ada@example.com".into() });
        // On refresh there is no nonce to check.
        assert!(identity(&token(good()), None, 1_000).is_ok());
        assert!(identity(&with("aud", json!(["account", crate::CLIENT_ID])), Some("n1"), 1_000).is_ok());
        let mut c = good();
        c.as_object_mut().unwrap().remove("email");
        assert_eq!(identity(&token(c), None, 1_000).unwrap().email, "ada");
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
            (with("email", json!("")), Some("n1"), 1_000),
            ("a.b".to_string(), None, 1_000),
            ("a.b.c.d".to_string(), None, 1_000),
            ("a.!!!.c".to_string(), None, 1_000),
        ] {
            assert!(matches!(identity(&t, nonce, now), Err(Error::Invalid(_))), "{t}");
        }
    }
}
