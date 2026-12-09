//! One sign-in attempt: its PKCE pair, `state` and `nonce`, and the authorization URL the browser opens.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use url::Url;

/// Where the app signs in and asks who is signed in. Released builds use [`Server::actuaria`] only; tests point it
/// at a local Keycloak and a fake whoami.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    /// The realm's issuer: its endpoints, and the `iss` its tokens and redirects must name.
    pub issuer: String,
    /// The market API's whoami (actuaria-registry `market_api.py`).
    pub whoami: String,
}

impl Server {
    pub fn actuaria() -> Server {
        Server { issuer: crate::ISSUER.into(), whoami: crate::WHOAMI_URL.into() }
    }

    pub fn authorization_endpoint(&self) -> String {
        format!("{}/protocol/openid-connect/auth", self.issuer)
    }
    pub fn token_endpoint(&self) -> String {
        format!("{}/protocol/openid-connect/token", self.issuer)
    }
    pub fn revocation_endpoint(&self) -> String {
        format!("{}/protocol/openid-connect/revoke", self.issuer)
    }
}

/// `n` bytes from the OS's CSPRNG, base64url without padding.
pub fn random(n: usize) -> Result<String, String> {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).map_err(|e| format!("no randomness: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// RFC 7636: a 43-character verifier (32 random bytes) and its S256 challenge.
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn new() -> Result<Pkce, String> {
        let verifier = random(32)?;
        Ok(Pkce { challenge: challenge(&verifier), verifier })
    }
}

pub fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub struct Request {
    pub state: String,
    pub nonce: String,
    pub pkce: Pkce,
    pub redirect_uri: String,
}

impl Request {
    pub fn new(redirect_uri: String) -> Result<Request, String> {
        Ok(Request { state: random(16)?, nonce: random(16)?, pkce: Pkce::new()?, redirect_uri })
    }

    pub fn authorize_url(&self, server: &Server) -> Url {
        let mut u = Url::parse(&server.authorization_endpoint()).expect("the issuer is a valid URL");
        u.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", crate::CLIENT_ID)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("scope", crate::SCOPE)
            .append_pair("state", &self.state)
            .append_pair("nonce", &self.nonce)
            .append_pair("code_challenge", &self.pkce.challenge)
            .append_pair("code_challenge_method", "S256");
        u
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_s256_challenge_matches_rfc_7636() {
        // RFC 7636, appendix B.
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn a_request_is_fresh_and_well_formed() {
        let a = Request::new("http://127.0.0.1:5000/callback".into()).unwrap();
        let b = Request::new("http://127.0.0.1:5000/callback".into()).unwrap();
        assert_ne!(a.state, b.state);
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.pkce.verifier, b.pkce.verifier);
        assert_eq!(a.pkce.verifier.len(), 43);
        assert_eq!(a.pkce.challenge, challenge(&a.pkce.verifier));

        let u = a.authorize_url(&Server::actuaria());
        assert_eq!(u.scheme(), "https");
        assert_eq!(u.host_str(), Some(crate::AUTH_HOST));
        assert_eq!(u.path(), "/realms/market/protocol/openid-connect/auth");
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["client_id"], crate::CLIENT_ID);
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:5000/callback");
        assert_eq!(q["scope"], "openid offline_access", "only what the client allows: no email, no bare organization");
        assert_eq!(q["state"], a.state);
        assert_eq!(q["nonce"], a.nonce);
        assert_eq!(q["code_challenge"], a.pkce.challenge);
        assert_eq!(q["code_challenge_method"], "S256");
        assert!(!q.contains_key("code_verifier"));
    }
}
