//! The market API's whoami (actuaria-registry `market_api.py`): who the access token stands for, as the market
//! knows them. It answers `{"person", "current", "contexts"}`, `current` being the context the token is for (the
//! personal organisation when the token names no organisation, as the app's never does) or `null`.
//!
//! The app shows `current.label` ("Personal", or a company's name). It calls whoami after each sign-in and each
//! check at launch; it also creates the personal organisation on a first sign-in (sign-in-products.md 5.3). A
//! whoami that can't be reached or isn't open yet changes nothing: the sign-in stands, without a label.

use serde::Deserialize;

use crate::{Error, Server, http};

/// The longest label the app keeps (an organisation's name).
const MAX_LABEL: usize = 100;

#[derive(Deserialize)]
struct Answer {
    current: Option<Context>,
}

#[derive(Deserialize)]
struct Context {
    label: Option<String>,
}

/// The label of the context `access_token` stands for: `Ok(None)` when it stands for none.
pub fn current(server: &Server, access_token: &str) -> Result<Option<String>, Error> {
    let a = http::get_bearer(http::allowed(&server.whoami, &server.whoami)?, access_token)?;
    match a.status {
        200 => label(&a.body),
        s if s >= 500 || s == 429 => Err(Error::Network(format!("whoami answered {s}"))),
        s => Err(Error::Invalid(format!("whoami answered {s}"))),
    }
}

pub fn label(body: &[u8]) -> Result<Option<String>, Error> {
    let a: Answer = serde_json::from_slice(body).map_err(|_| Error::Invalid("whoami's answer isn't valid".into()))?;
    Ok(a.current
        .and_then(|c| c.label)
        .map(|l| l.chars().filter(|c| !c.is_control()).take(MAX_LABEL).collect::<String>().trim().to_string())
        .filter(|l| !l.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_current_context() {
        let personal =
            br#"{"person":"person_0a","current":{"slug":"p-0a","kind":"personal","label":"Personal","org":"personal","active":true},
            "contexts":[{"slug":"p-0a","kind":"personal","label":"Personal","org":"personal","active":true}]}"#;
        assert_eq!(label(personal).unwrap().as_deref(), Some("Personal"));
        let none = br#"{"person":"person_0a","current":null,"contexts":[],"next":null}"#;
        assert_eq!(label(none).unwrap(), None);
        assert_eq!(label(br#"{"current":{"label":"Acme\u0000 Ltd\n"}}"#).unwrap().as_deref(), Some("Acme Ltd"));
        assert_eq!(label(format!(r#"{{"current":{{"label":"{}"}}}}"#, "x".repeat(500)).as_bytes()).unwrap().unwrap().len(), MAX_LABEL);
        assert!(label(b"<html>").is_err());
    }
}
