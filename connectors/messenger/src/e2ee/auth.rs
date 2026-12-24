//! What the encrypted link needs from messenger.com's page: the account, the app id, the CAT
//! (crypto auth token, a secret) and the client revision.

use serde_json::Value;

#[derive(Clone, PartialEq)]
pub struct E2eeAuth {
    pub fbid: String,
    pub app_id: String,
    /// Secret: never logged, never in an error text.
    pub cat: String,
    pub cat_expires_s: i64,
    pub revision: u32,
}

impl std::fmt::Debug for E2eeAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("E2eeAuth")
            .field("fbid", &super::h8(&self.fbid))
            .field("app_id", &self.app_id)
            .field("cat", &format_args!("<{} chars>", self.cat.len()))
            .field("cat_expires_s", &self.cat_expires_s)
            .field("revision", &self.revision)
            .finish()
    }
}

impl E2eeAuth {
    /// True when less than a day of the CAT is left.
    pub fn needs_refresh(&self, now_s: i64) -> bool {
        self.cat_expires_s - now_s < 86_400
    }
}

/// The value of `["<name>",[],<value>` in the page's module definitions.
fn define(html: &str, name: &str) -> Option<Value> {
    let marker = format!("[\"{name}\",[],");
    let start = html.find(&marker)? + marker.len();
    serde_json::Deserializer::from_str(&html[start..])
        .into_iter::<Value>()
        .next()?
        .ok()
}

fn val_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Reads the page body only; `None` when anything the link needs is missing.
pub fn from_page(body: &str) -> Option<E2eeAuth> {
    let user = define(body, "CurrentUserInitialData")?;
    let fbid = user
        .get("USER_ID")
        .and_then(val_text)
        .filter(|s| s.parse::<u64>().is_ok_and(|n| n != 0))?;
    let init = define(body, "MessengerWebInitData")?;
    let app_id = init.get("appId").and_then(val_text)?;
    let catv = init.get("cryptoAuthToken")?;
    let cat = catv
        .get("encrypted_serialized_cat")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let cat_expires_s = catv
        .get("expiration_time_in_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let revision = body
        .find("\"__spin_r\":")
        .map(|at| {
            body[at + 11..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|d| d.parse().ok())
        .unwrap_or(0);
    Some(E2eeAuth {
        fbid,
        app_id,
        cat,
        cat_expires_s,
        revision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<script>require([["CurrentUserInitialData",[],{"USER_ID":"100","NAME":"x"},1],["MessengerWebInitData",[],{"appId":772021112871879,"cryptoAuthToken":{"encrypted_serialized_cat":"SECRETCAT","expiration_time_in_seconds":1700086400}},2]]);{"__spin_r":123,"x":1}</script>"#;

    #[test]
    fn page_gives_fbid_app_cat_expiry_and_revision() {
        let a = from_page(PAGE).unwrap();
        assert_eq!(a.fbid, "100");
        assert_eq!(a.app_id, "772021112871879");
        assert_eq!(a.cat, "SECRETCAT");
        assert_eq!(a.cat_expires_s, 1_700_086_400);
        assert_eq!(a.revision, 123);
        assert!(!format!("{a:?}").contains("SECRETCAT"));
        assert!(format!("{a:?}").contains("9 chars"));
        assert!(from_page(&PAGE.replace("encrypted_serialized_cat", "other")).is_none());
        assert!(from_page(&PAGE.replace("CurrentUserInitialData", "Other")).is_none());
        assert!(from_page("<html></html>").is_none());
    }

    #[test]
    fn refresh_when_less_than_a_day_is_left() {
        let a = from_page(PAGE).unwrap();
        assert!(!a.needs_refresh(1_700_000_000 - 1));
        assert!(a.needs_refresh(1_700_000_001));
    }
}
