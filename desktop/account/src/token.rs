//! The token endpoint (code exchange, refresh) and the revocation endpoint, each request with a DPoP proof
//! (`dpop.rs`): the realm refuses any of the three without one.

use serde::Deserialize;

use crate::dpop::Key;
use crate::{Error, Server, http};

#[derive(Debug, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub expires_in: Option<u64>,
}

#[derive(Deserialize)]
struct OAuthError {
    error: String,
    error_description: Option<String>,
}

/// Exchange the authorization code (with its PKCE verifier) for tokens; the refresh token comes back bound to `key`.
pub fn exchange(server: &Server, key: &Key, code: &str, verifier: &str, redirect_uri: &str) -> Result<Tokens, Error> {
    tokens(
        server,
        key,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", crate::CLIENT_ID),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect_uri),
        ],
    )
}

/// Refresh with the key the refresh token is bound to. A refresh is never resent once it may have reached the
/// server (a refused DPoP nonce is the one retry, and Keycloak spends nothing on it).
pub fn refresh(server: &Server, key: &Key, refresh_token: &str) -> Result<Tokens, Error> {
    tokens(server, key, &[("grant_type", "refresh_token"), ("client_id", crate::CLIENT_ID), ("refresh_token", refresh_token)])
}

/// RFC 7009. The server answers 200 for a token it doesn't know too. The realm wants a proof by the token's key.
pub fn revoke(server: &Server, key: &Key, refresh_token: &str) -> Result<(), Error> {
    let a = post(
        server,
        &server.revocation_endpoint(),
        key,
        &[("client_id", crate::CLIENT_ID), ("token", refresh_token), ("token_type_hint", "refresh_token")],
    )?;
    if a.status == 200 { Ok(()) } else { Err(oauth_error(a.status, &a.body)) }
}

fn tokens(server: &Server, key: &Key, form: &[(&str, &str)]) -> Result<Tokens, Error> {
    let a = post(server, &server.token_endpoint(), key, form)?;
    if a.status != 200 {
        return Err(oauth_error(a.status, &a.body));
    }
    parse_tokens(&a.body)
}

/// POST with a fresh proof; once more with the server's nonce if it asks for one (`use_dpop_nonce`).
fn post(server: &Server, url: &str, key: &Key, form: &[(&str, &str)]) -> Result<http::Answer, Error> {
    let u = http::allowed(url, &server.issuer)?;
    let a = http::post_form(u.clone(), form, Some(&key.proof("POST", url, None).map_err(Error::Invalid)?))?;
    match (&a.dpop_nonce, wants_nonce(&a)) {
        (Some(n), true) => http::post_form(u, form, Some(&key.proof("POST", url, Some(n)).map_err(Error::Invalid)?)),
        _ => Ok(a),
    }
}

fn wants_nonce(a: &http::Answer) -> bool {
    (a.status == 400 || a.status == 401) && serde_json::from_slice::<OAuthError>(&a.body).is_ok_and(|e| e.error == "use_dpop_nonce")
}

pub fn parse_tokens(body: &[u8]) -> Result<Tokens, Error> {
    let t: Tokens = serde_json::from_slice(body).map_err(|_| Error::Invalid("the token answer isn't valid".into()))?;
    if t.access_token.is_empty() {
        return Err(Error::Invalid("the token answer has no access token".into()));
    }
    Ok(t)
}

/// An error answer: `invalid_grant` means the session is over; anything else is reported.
pub fn oauth_error(status: u16, body: &[u8]) -> Error {
    match serde_json::from_slice::<OAuthError>(body) {
        Ok(e) if e.error == "invalid_grant" => Error::InvalidGrant,
        Ok(e) => {
            let why = e.error_description.filter(|d| !d.trim().is_empty()).unwrap_or(e.error);
            Error::Invalid(format!("{status}: {}", why.chars().filter(|c| !c.is_control()).take(200).collect::<String>()))
        }
        Err(_) if status >= 500 => Error::Network(format!("the server answered {status}")),
        Err(_) => Error::Invalid(format!("the server answered {status}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_answers() {
        let t = parse_tokens(br#"{"access_token":"a","refresh_token":"r","id_token":"i","expires_in":300,"token_type":"Bearer"}"#).unwrap();
        assert_eq!((t.refresh_token.as_deref(), t.id_token.as_deref(), t.expires_in), (Some("r"), Some("i"), Some(300)));
        assert!(parse_tokens(br#"{"access_token":""}"#).is_err());
        assert!(parse_tokens(b"<html>").is_err());

        assert_eq!(oauth_error(400, br#"{"error":"invalid_grant","error_description":"Token is not active"}"#), Error::InvalidGrant);
        assert_eq!(
            oauth_error(401, br#"{"error":"unauthorized_client","error_description":"Invalid client"}"#),
            Error::Invalid("401: Invalid client".into())
        );
        assert_eq!(
            oauth_error(400, br#"{"error":"invalid_dpop_proof","error_description":"DPoP proof is missing"}"#),
            Error::Invalid("400: DPoP proof is missing".into())
        );
        assert!(matches!(oauth_error(502, b"Bad gateway"), Error::Network(_)));
        assert!(matches!(oauth_error(404, b"nope"), Error::Invalid(_)));
    }

    #[test]
    fn retries_only_for_a_nonce() {
        let a = |status, body: &[u8]| http::Answer { status, dpop_nonce: Some("n".into()), body: body.to_vec() };
        assert!(wants_nonce(&a(400, br#"{"error":"use_dpop_nonce"}"#)));
        assert!(wants_nonce(&a(401, br#"{"error":"use_dpop_nonce"}"#)));
        assert!(!wants_nonce(&a(400, br#"{"error":"invalid_grant"}"#)));
        assert!(!wants_nonce(&a(200, br#"{"error":"use_dpop_nonce"}"#)));
    }
}
