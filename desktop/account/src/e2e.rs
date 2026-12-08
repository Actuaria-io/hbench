//! The sign-in against a real Keycloak whose `market` realm holds `studio-essentials` as hpg-infra-cloud defines it
//! (tests/keycloak/realm-market.json), with a scripted browser (tests/keycloak/browser.py) and a stand-in whoami.
//! Ignored by default; `sh tests/keycloak/run.sh` starts Keycloak and runs it.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use crate::{Error, Server, dpop, token};

/// The audience the realm's mapper puts in the client's access tokens (the registry's token endpoint).
const TOKEN_SERVICE: &str = "https://registry.actuaria.io/token";

fn claims(jwt: &str) -> Value {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(jwt.split('.').nth(1).unwrap()).unwrap()).unwrap()
}

/// A whoami that answers the personal context to an access token of the app's client, and 401 otherwise.
fn fake_whoami() -> String {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://127.0.0.1:{}/whoami", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut auth = None;
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                if let Some(v) = line.strip_prefix("authorization: ").or(line.strip_prefix("Authorization: ")) {
                    auth = v.trim().strip_prefix("Bearer ").map(str::to_owned);
                }
                line.clear();
            }
            let ok = auth.is_some_and(|t| {
                let c = claims(&t);
                let aud = c["aud"].as_array().cloned().unwrap_or_else(|| vec![c["aud"].clone()]);
                c["azp"] == crate::CLIENT_ID && aud.iter().any(|a| a == TOKEN_SERVICE) && c["typ"] == "Bearer"
            });
            let (status, body) = if ok {
                (
                    "200 OK",
                    json!({"person": "person_0a", "current": {"kind": "personal", "label": "Personal", "org": "personal"}, "contexts": []}),
                )
            } else {
                ("401 Unauthorized", json!({"error": "UNAUTHORIZED"}))
            };
            let body = body.to_string();
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

#[test]
#[ignore = "needs Keycloak: sh tests/keycloak/run.sh"]
fn signs_in_refreshes_and_signs_out_against_keycloak() {
    let issuer = std::env::var("ACCOUNT_E2E_ISSUER").expect("ACCOUNT_E2E_ISSUER");
    let browser = std::env::var("ACCOUNT_E2E_BROWSER").expect("ACCOUNT_E2E_BROWSER");
    let server = Server { issuer, whoami: fake_whoami() };

    // The authorization request asks for exactly what the client allows; Keycloak refuses any other scope.
    let s = crate::sign_in(
        &server,
        |url| {
            assert!(url.contains("scope=openid+offline_access&"), "{url}");
            std::process::Command::new("python3").arg(&browser).arg(url).spawn().map(drop).map_err(|e| e.to_string())
        },
        || false,
        Duration::from_secs(60),
    )
    .expect("sign-in");
    assert!(!s.sub.is_empty());
    assert_eq!(s.context.as_deref(), Some("Personal"), "whoami took the access token");
    assert!(!format!("{s:?}").contains(&s.refresh_token), "Debug hides the token");

    // The refresh token is an offline token bound to the session's key.
    let key = dpop::Key::from_pem(&s.dpop_key).unwrap();
    let rt = claims(&s.refresh_token);
    assert_eq!(rt["typ"], "Offline", "{rt}");
    assert_eq!(rt["cnf"]["jkt"], key.thumbprint(), "{rt}");

    // Without a proof, or with another key, Keycloak refuses the refresh, and spends nothing.
    let form = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([("grant_type", "refresh_token"), ("client_id", crate::CLIENT_ID), ("refresh_token", &s.refresh_token)])
        .finish();
    let bare = reqwest::blocking::Client::new()
        .post(server.token_endpoint())
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form)
        .send()
        .unwrap();
    assert_eq!(bare.status().as_u16(), 400);
    let why = bare.text().unwrap();
    assert!(why.contains("invalid_dpop_proof"), "{why}");
    let other = dpop::Key::generate().unwrap();
    assert_eq!(token::refresh(&server, &other, &s.refresh_token).unwrap_err(), Error::InvalidGrant);

    // At launch: a refresh with the key rotates the token, keeps the binding and the context.
    let next = crate::resume(&server, &s).expect("resume");
    assert_ne!(next.refresh_token, s.refresh_token, "rotated");
    assert_eq!(claims(&next.refresh_token)["cnf"]["jkt"], key.thumbprint());
    assert_eq!((next.sub.as_str(), next.context.as_deref()), (s.sub.as_str(), Some("Personal")));
    // The spent token is refused (the realm's refreshTokenMaxReuse 0).
    assert_eq!(crate::resume(&server, &s).unwrap_err(), Error::InvalidGrant);

    // A session whose key is gone is over, and its token isn't sent.
    let keyless = crate::Session { dpop_key: String::new(), ..next.clone() };
    assert_eq!(crate::resume(&server, &keyless).unwrap_err(), Error::InvalidGrant);

    // Sign out revokes the token at Keycloak.
    crate::sign_out(&server, &next).expect("sign-out");
    assert_eq!(crate::resume(&server, &next).unwrap_err(), Error::InvalidGrant);
}
