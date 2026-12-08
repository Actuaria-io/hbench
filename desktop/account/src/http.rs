//! The one way out to the network: HTTPS to the realm's host or whoami's only, no redirects, answers capped.

use std::time::Duration;
use url::Url;

use crate::Error;

const MAX_ANSWER: u64 = 64 * 1024;

pub struct Answer {
    pub status: u16,
    /// The server's `DPoP-Nonce`, when it sent one (RFC 9449, section 8).
    pub dpop_nonce: Option<String>,
    pub body: Vec<u8>,
}

/// `url` must have the origin of `base` (scheme, host and port) and no user in it. Released builds only ever pass
/// the pinned HTTPS hosts as `base`.
pub fn allowed(url: &str, base: &str) -> Result<Url, Error> {
    let refuse = || Error::Invalid(format!("refusing to send credentials to {url}"));
    let u = Url::parse(url).map_err(|_| refuse())?;
    let b = Url::parse(base).map_err(|_| refuse())?;
    if u.origin() != b.origin() || !u.username().is_empty() || u.password().is_some() {
        return Err(refuse());
    }
    Ok(u)
}

fn client() -> Result<reqwest::blocking::Client, Error> {
    // TLS through rustls with ring (no aws-lc build), as desktop/install does; a no-op if a provider is installed.
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::blocking::Client::builder()
        .https_only(!cfg!(test))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("ActuariaStudioEssentials-account/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| Error::Network(e.to_string()))
}

/// POST a form, with a DPoP proof when one is given.
pub fn post_form(url: Url, form: &[(&str, &str)], dpop: Option<&str>) -> Result<Answer, Error> {
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
    let mut req =
        client()?.post(url).header("Content-Type", "application/x-www-form-urlencoded").header("Accept", "application/json").body(body);
    if let Some(p) = dpop {
        req = req.header("DPoP", p);
    }
    send(req)
}

/// GET with a bearer token.
pub fn get_bearer(url: Url, token: &str) -> Result<Answer, Error> {
    send(client()?.get(url).header("Accept", "application/json").bearer_auth(token))
}

fn send(req: reqwest::blocking::RequestBuilder) -> Result<Answer, Error> {
    let resp = req.send().map_err(|e| Error::Network(without_url(e)))?;
    let status = resp.status().as_u16();
    let dpop_nonce = resp.headers().get("DPoP-Nonce").and_then(|v| v.to_str().ok()).map(str::to_owned);
    if resp.content_length().is_some_and(|n| n > MAX_ANSWER) {
        return Err(Error::Invalid("the answer is too large".into()));
    }
    let mut body = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(resp, MAX_ANSWER + 1), &mut body).map_err(|e| Error::Network(e.to_string()))?;
    if body.len() as u64 > MAX_ANSWER {
        return Err(Error::Invalid("the answer is too large".into()));
    }
    Ok(Answer { status, dpop_nonce, body })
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
    use crate::Server;

    #[test]
    fn sends_credentials_only_to_the_pinned_hosts() {
        let s = Server::actuaria();
        assert!(allowed(&s.token_endpoint(), &s.issuer).is_ok());
        assert!(allowed(&s.revocation_endpoint(), &s.issuer).is_ok());
        assert!(allowed(&s.whoami, &s.whoami).is_ok());
        for u in [
            "http://auth.actuaria.io/realms/market/protocol/openid-connect/token",
            "https://auth.actuaria.io:8443/realms/market/protocol/openid-connect/token",
            "https://auth.actuaria.io.evil.com/token",
            "https://u@auth.actuaria.io/token",
            "https://u:p@auth.actuaria.io/token",
            "https://market.actuaria.io/token",
            "https://api.actuaria.io/whoami",
        ] {
            assert!(allowed(u, &s.issuer).is_err(), "{u}");
        }
        assert!(allowed("https://auth.actuaria.io/realms/market/protocol/openid-connect/token", &s.whoami).is_err());
    }
}
