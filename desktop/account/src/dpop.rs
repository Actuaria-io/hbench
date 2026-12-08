//! DPoP (RFC 9449). The `market` realm's client policy for its public clients (`dpop-refresh-token-binding`,
//! Keycloak's dpop-bind-enforcer with `allow-only-refresh-token-binding`) refuses a code redemption, a refresh or a
//! revocation that carries no proof, and binds the refresh token alone to the proof's key (`cnf.jkt`). The access
//! token stays Bearer. So a refresh token copied off the machine is of no use without this key.
//!
//! The app makes a P-256 key at each sign-in and keeps it with the refresh token. Neither the key nor a proof is
//! ever logged or put in an error message.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding};
use serde_json::json;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// A sign-in's proof-of-possession key. Its `Debug` shows the thumbprint only.
pub struct Key(SigningKey);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "dpop::Key({})", self.thumbprint())
    }
}

impl Key {
    /// A new key from the OS's CSPRNG.
    pub fn generate() -> Result<Key, String> {
        loop {
            // The seed is wiped when it drops, whichever way this goes.
            let mut seed = Zeroizing::new([0u8; 32]);
            getrandom::fill(&mut seed[..]).map_err(|e| format!("no randomness: {e}"))?;
            // Zero or a value past the group order is refused; the chance is about 2^-32.
            if let Ok(k) = SigningKey::from_slice(&seed[..]) {
                return Ok(Key(k));
            }
        }
    }

    /// The key as PKCS#8 PEM, to keep with the refresh token. Wiped when it drops.
    pub fn to_pem(&self) -> Result<Zeroizing<String>, String> {
        self.0.to_pkcs8_pem(LineEnding::LF).map(|p| Zeroizing::new(p.to_string())).map_err(|_| "the sign-in key can't be encoded".into())
    }

    /// A key kept by [`Key::to_pem`]; `None` if it isn't a P-256 PKCS#8 key.
    pub fn from_pem(pem: &str) -> Option<Key> {
        SigningKey::from_pkcs8_pem(pem).ok().map(Key)
    }

    /// The public key as a JWK, its members in the order RFC 7638 hashes them.
    pub fn jwk(&self) -> serde_json::Value {
        let point = self.0.verifying_key().to_sec1_point(false);
        let (x, y) = (point.x().expect("an uncompressed point"), point.y().expect("an uncompressed point"));
        json!({"crv": "P-256", "kty": "EC", "x": URL_SAFE_NO_PAD.encode(x), "y": URL_SAFE_NO_PAD.encode(y)})
    }

    /// The JWK SHA-256 thumbprint (RFC 7638), base64url: what Keycloak binds the refresh token to (`cnf.jkt`).
    pub fn thumbprint(&self) -> String {
        let j = self.jwk();
        let canonical = format!(r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#, j["x"].as_str().unwrap(), j["y"].as_str().unwrap());
        URL_SAFE_NO_PAD.encode(Sha256::digest(canonical.as_bytes()))
    }

    /// A proof for one request: `htm` the method, `htu` the URL (its query and fragment are dropped), `nonce` the
    /// server's `DPoP-Nonce` when it asked for one.
    pub fn proof(&self, htm: &str, htu: &str, nonce: Option<&str>) -> Result<String, String> {
        let header = json!({"typ": "dpop+jwt", "alg": "ES256", "jwk": self.jwk()});
        let mut claims = json!({"jti": crate::oidc::random(16)?, "htm": htm, "htu": htu_of(htu), "iat": crate::claims::now()});
        if let Some(n) = nonce {
            claims["nonce"] = json!(n);
        }
        let input = format!("{}.{}", URL_SAFE_NO_PAD.encode(header.to_string()), URL_SAFE_NO_PAD.encode(claims.to_string()));
        let sig: Signature = self.0.sign(input.as_bytes());
        Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes())))
    }
}

/// The `htu` of a URL: no query, no fragment (RFC 9449, section 4.2).
fn htu_of(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::VerifyingKey;
    use p256::ecdsa::signature::Verifier;

    fn part(jwt: &str, i: usize) -> serde_json::Value {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(jwt.split('.').nth(i).unwrap()).unwrap()).unwrap()
    }

    #[test]
    fn a_proof_is_signed_by_the_key_it_names() {
        let k = Key::generate().unwrap();
        let p = k.proof("POST", "https://auth.actuaria.io/realms/market/protocol/openid-connect/token?x=1#y", None).unwrap();
        let (h, c) = (part(&p, 0), part(&p, 1));
        assert_eq!((h["typ"].as_str(), h["alg"].as_str()), (Some("dpop+jwt"), Some("ES256")));
        assert_eq!(h["jwk"], k.jwk());
        assert!(h["jwk"].get("d").is_none(), "the private part never leaves");
        assert_eq!(c["htm"], "POST");
        assert_eq!(c["htu"], "https://auth.actuaria.io/realms/market/protocol/openid-connect/token");
        assert!(c.get("nonce").is_none());
        assert!(c["iat"].as_u64().unwrap() > 1_700_000_000);

        let (input, sig) = p.rsplit_once('.').unwrap();
        let sig = Signature::from_slice(&URL_SAFE_NO_PAD.decode(sig).unwrap()).unwrap();
        VerifyingKey::from(&k.0).verify(input.as_bytes(), &sig).unwrap();

        let q = k.proof("POST", "https://x/", Some("n-1")).unwrap();
        assert_eq!(part(&q, 1)["nonce"], "n-1");
        assert_ne!(part(&q, 1)["jti"], c["jti"], "a fresh jti for each proof");
    }

    #[test]
    fn the_key_survives_its_pem_and_keys_differ() {
        let k = Key::generate().unwrap();
        let back = Key::from_pem(&k.to_pem().unwrap()).unwrap();
        assert_eq!(back.thumbprint(), k.thumbprint());
        assert_ne!(Key::generate().unwrap().thumbprint(), k.thumbprint());
        assert!(Key::from_pem("not a key").is_none());
        assert!(!format!("{k:?}").contains("PRIVATE"));
    }

    #[test]
    fn the_thumbprint_matches_rfc_7638() {
        // RFC 7638 hashes the required members in lexicographic order, no whitespace; checked here by recomputing
        // it from the JWK the proof carries.
        let k = Key::generate().unwrap();
        let j = k.jwk();
        let s = serde_json::to_string(&json!({"crv": j["crv"], "kty": j["kty"], "x": j["x"], "y": j["y"]})).unwrap();
        assert_eq!(k.thumbprint(), URL_SAFE_NO_PAD.encode(Sha256::digest(s.as_bytes())));
    }
}
