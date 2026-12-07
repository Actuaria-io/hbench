//! The token endpoint (code exchange, refresh) and the revocation endpoint. HTTPS to auth.actuaria.io only, no
//! redirects, answers capped.

use serde::Deserialize;
use std::time::Duration;
use url::Url;

use crate::{Error, oidc};

const MAX_ANSWER: u64 = 64 * 1024;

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

/// Exchange the authorization code (with its PKCE verifier) for tokens.
pub fn exchange(code: &str, verifier: &str, redirect_uri: &str) -> Result<Tokens, Error> {
    tokens(&[
        ("grant_type", "authorization_code"),
        ("client_id", crate::CLIENT_ID),
        ("code", code),
        ("code_verifier", verifier),
        ("redirect_uri", redirect_uri),
    ])
}

pub fn refresh(refresh_token: &str) -> Result<Tokens, Error> {
    tokens(&[("grant_type", "refresh_token"), ("client_id", crate::CLIENT_ID), ("refresh_token", refresh_token)])
}

/// RFC 7009. The server answers 200 for a token it doesn't know too.
pub fn revoke(refresh_token: &str) -> Result<(), Error> {
    let (status, body) = post(
        &oidc::revocation_endpoint(),
        &[("client_id", crate::CLIENT_ID), ("token", refresh_token), ("token_type_hint", "refresh_token")],
    )?;
    if status == 200 { Ok(()) } else { Err(oauth_error(status, &body)) }
}

fn tokens(form: &[(&str, &str)]) -> Result<Tokens, Error> {
    let (status, body) = post(&oidc::token_endpoint(), form)?;
    if status != 200 {
        return Err(oauth_error(status, &body));
    }
    parse_tokens(&body)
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

/// The URL must be HTTPS on the sign-in host, with no port of its own.
pub fn allowed(url: &str) -> Result<Url, Error> {
    let u = Url::parse(url).map_err(|e| Error::Invalid(e.to_string()))?;
    if u.scheme() != "https" || u.host_str() != Some(crate::AUTH_HOST) || u.port().is_some() || !u.username().is_empty() {
        return Err(Error::Invalid(format!("refusing to send credentials to {url}")));
    }
    Ok(u)
}

fn post(url: &str, form: &[(&str, &str)]) -> Result<(u16, Vec<u8>), Error> {
    let u = allowed(url)?;
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
    // TLS through rustls with ring (no aws-lc build), as desktop/install does; a no-op if a provider is installed.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("ActuariaStudioEssentials-account/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| Error::Network(e.to_string()))?;
    let resp = client
        .post(u)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .body(body)
        .send()
        .map_err(|e| Error::Network(without_url(e)))?;
    let status = resp.status().as_u16();
    if resp.content_length().is_some_and(|n| n > MAX_ANSWER) {
        return Err(Error::Invalid("the answer is too large".into()));
    }
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(resp, MAX_ANSWER + 1), &mut buf).map_err(|e| Error::Network(e.to_string()))?;
    if buf.len() as u64 > MAX_ANSWER {
        return Err(Error::Invalid("the answer is too large".into()));
    }
    Ok((status, buf))
}

/// reqwest's errors name the URL; the endpoints carry nothing secret, but keep the message short.
fn without_url(e: reqwest::Error) -> String {
    let e = e.without_url();
    if e.is_timeout() {
        "it took too long to answer".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_credentials_only_to_the_sign_in_host() {
        assert!(allowed(&oidc::token_endpoint()).is_ok());
        assert!(allowed(&oidc::revocation_endpoint()).is_ok());
        for u in [
            "http://auth.actuaria.io/realms/market/protocol/openid-connect/token",
            "https://auth.actuaria.io:8443/realms/market/protocol/openid-connect/token",
            "https://auth.actuaria.io.evil.com/token",
            "https://u@auth.actuaria.io/token",
            "https://market.actuaria.io/token",
        ] {
            assert!(allowed(u).is_err(), "{u}");
        }
    }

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
        assert!(matches!(oauth_error(502, b"Bad gateway"), Error::Network(_)));
        assert!(matches!(oauth_error(404, b"nope"), Error::Invalid(_)));
    }
}
