//! One sign-in attempt: its PKCE pair, `state` and `nonce`, and the authorization URL the browser opens.
//!
//! Signing in and creating an account are one flow: the same request, client, redirect and token exchange. Only the
//! first page Keycloak shows differs ([`Intent`]), as on the account site and the Marketplace (actuaria-registry
//! `account/oidc.py`, `INTENTS`).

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

/// Where the person starts on Keycloak's side. Whichever it is, they can still reach the others from there, and the
/// app gets back the same code for the same kind of session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Intent {
    /// Keycloak's sign-in page: a password, a passkey, Google, GitHub, and its link to the registration form.
    #[default]
    SignIn,
    /// Straight to Google (`kc_idp_hint=google`). A first sign-in with Google makes the account, while the realm's
    /// registration gate is open (eval-infra `tofu/keycloak/flows.tf`).
    Google,
    /// Straight to GitHub (`kc_idp_hint=github`, eval-infra#333), as Google: a first sign-in makes the account while
    /// the registration gate is open.
    GitHub,
    /// Keycloak's registration form (`prompt=create`, Keycloak 26). Google, if chosen there, gets the realm's own
    /// `select_account` prompt, never `create` (eval-infra `tofu/keycloak/idp.tf`).
    Create,
}

impl Intent {
    /// The page's word for it: `signin`, `google`, `github` or `create` (`/__actuaria/account?do=..`).
    pub fn from_action(what: &str) -> Option<Intent> {
        match what {
            "signin" => Some(Intent::SignIn),
            "google" => Some(Intent::Google),
            "github" => Some(Intent::GitHub),
            "create" => Some(Intent::Create),
            _ => None,
        }
    }
}

pub struct Request {
    pub state: String,
    pub nonce: String,
    pub pkce: Pkce,
    pub redirect_uri: String,
    pub intent: Intent,
}

impl Request {
    pub fn new(redirect_uri: String, intent: Intent) -> Result<Request, String> {
        Ok(Request { state: random(16)?, nonce: random(16)?, pkce: Pkce::new()?, redirect_uri, intent })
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
        match self.intent {
            Intent::SignIn => {}
            Intent::Google => {
                u.query_pairs_mut().append_pair("kc_idp_hint", "google");
            }
            Intent::GitHub => {
                u.query_pairs_mut().append_pair("kc_idp_hint", "github");
            }
            Intent::Create => {
                u.query_pairs_mut().append_pair("prompt", "create");
            }
        }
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
        let a = Request::new("http://127.0.0.1:5000/callback".into(), Intent::SignIn).unwrap();
        let b = Request::new("http://127.0.0.1:5000/callback".into(), Intent::SignIn).unwrap();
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
        assert!(!q.contains_key("prompt") && !q.contains_key("kc_idp_hint"), "a plain sign-in starts on Keycloak's page");
    }

    #[test]
    fn the_intent_picks_the_first_page_and_nothing_else() {
        let query = |intent| {
            let r = Request::new("http://127.0.0.1:5000/callback".into(), intent).unwrap();
            r.authorize_url(&Server::actuaria()).query_pairs().into_owned().collect::<std::collections::HashMap<_, _>>()
        };
        let plain = query(Intent::SignIn);
        let google = query(Intent::Google);
        let github = query(Intent::GitHub);
        let create = query(Intent::Create);
        assert_eq!(github.get("kc_idp_hint").map(String::as_str), Some("github"));
        assert!(!github.contains_key("prompt"));
        assert_eq!(google.get("kc_idp_hint").map(String::as_str), Some("google"));
        assert!(!google.contains_key("prompt"));
        assert_eq!(create.get("prompt").map(String::as_str), Some("create"));
        assert!(!create.contains_key("kc_idp_hint"));
        // The rest of the request is the same flow: client, scope, redirect, PKCE.
        for q in [&google, &github, &create] {
            for k in ["response_type", "client_id", "redirect_uri", "scope", "code_challenge_method"] {
                assert_eq!(q[k], plain[k], "{k}");
            }
            assert_eq!(q.len(), plain.len() + 1);
        }
    }

    #[test]
    fn the_page_names_an_intent_by_a_fixed_word() {
        assert_eq!(Intent::from_action("signin"), Some(Intent::SignIn));
        assert_eq!(Intent::from_action("google"), Some(Intent::Google));
        assert_eq!(Intent::from_action("github"), Some(Intent::GitHub));
        assert_eq!(Intent::from_action("create"), Some(Intent::Create));
        for other in ["", "Create", "GitHub", "register", "signout", "create&prompt=none"] {
            assert_eq!(Intent::from_action(other), None, "{other}");
        }
    }
}
