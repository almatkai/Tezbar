use crate::{ai::Secrets, common::CoreResult};
use serde_json::{json, Value};
use std::path::Path;

const SLOT: &str = "desktop-client";
pub(super) const EXTENSIONS: &[&str] = &[
    "com.tezbar.native.google-calendar",
    "com.tezbar.native.gmail",
    "com.tezbar.native.google-workspace",
    "com.tezbar.native.google-meet",
    "com.tezbar.native.google-tasks",
];

const CLIENT_ID_ENV: &str = "TEZBAR_SHARED_GOOGLE_OAUTH_CLIENT_ID";
const CLIENT_SECRET_ENV: &str = "TEZBAR_SHARED_GOOGLE_OAUTH_CLIENT_SECRET";

pub(crate) struct GoogleOAuth(Secrets);

impl GoogleOAuth {
    pub(crate) fn new(config: &Path) -> Self {
        Self(Secrets::with_namespace(
            config,
            "google-oauth",
            "com.tezbar.app.google-oauth",
        ))
    }

    pub(super) fn configure_worker(
        &self,
        id: &str,
        command: &mut tokio::process::Command,
    ) -> Result<(), String> {
        if !EXTENSIONS.contains(&id) {
            return Ok(());
        }
        let credentials = self.credentials()?;
        if let (Some(id), Some(secret)) = (
            credentials["clientId"].as_str(),
            credentials["clientSecret"].as_str(),
        ) {
            command
                .env(CLIENT_ID_ENV, id)
                .env(CLIENT_SECRET_ENV, secret);
        }
        Ok(())
    }

    pub(super) fn credentials(&self) -> CoreResult {
        let mut values = self.0.values(SLOT)?;
        match values.remove(SLOT) {
            Some(value) => serde_json::from_str(&value)
                .map_err(|_| "Saved Google OAuth credentials are invalid".into()),
            None => Ok(Value::Null),
        }
    }

    pub(super) fn status(&self) -> CoreResult {
        let credentials = self.credentials()?;
        Ok(json!({"clientId": credentials["clientId"], "configured": !credentials.is_null()}))
    }

    pub(super) fn save(&self, values: &Value) -> CoreResult {
        if values == &json!({"clear":true}) {
            self.0.put(SLOT, SLOT, None)?;
            return Ok(json!({"configured":false,"clientId":null}));
        }
        let client_id = values["clientId"].as_str().unwrap_or_default().trim();
        let secret = values["clientSecret"].as_str().unwrap_or_default().trim();
        let name = client_id
            .strip_suffix(".apps.googleusercontent.com")
            .unwrap_or_default();
        if name.is_empty()
            || client_id.len() > 256
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err("Enter a valid Google Desktop OAuth client ID".into());
        }
        if secret.is_empty()
            || secret.len() > 256
            || secret.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("Enter the matching Google Desktop OAuth client secret".into());
        }
        let credential = json!({"clientId":client_id,"clientSecret":secret}).to_string();
        self.0.put(SLOT, SLOT, Some(&credential))?;
        Ok(json!({"configured":true,"clientId":client_id}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_write_only_for_the_secret_and_clear_discards_the_client() {
        let profile = tempfile::tempdir().unwrap();
        let store = GoogleOAuth::new(profile.path());
        assert_eq!(store.credentials().unwrap(), Value::Null);
        let client = json!({"clientId":"123-fixture.apps.googleusercontent.com","clientSecret":"fixture-secret"});
        assert!(store.save(&client).unwrap()["clientSecret"].is_null());
        assert_eq!(store.credentials().unwrap(), client);
        assert_eq!(
            store.status().unwrap(),
            json!({"clientId":client["clientId"],"configured":true})
        );
        assert!(store.save(&json!({"clientId":"invalid"})).is_err());
        assert_eq!(store.credentials().unwrap(), client);
        let ciphertext =
            std::fs::read_to_string(profile.path().join("google-oauth-secrets.bin")).unwrap();
        assert!(!ciphertext.contains("fixture-secret"));
        assert!(!ciphertext.contains("123-fixture"));
        store.save(&json!({"clear":true})).unwrap();
        assert_eq!(store.credentials().unwrap(), Value::Null);
    }

    #[test]
    fn only_the_supported_google_workers_receive_credentials() {
        let profile = tempfile::tempdir().unwrap();
        let store = GoogleOAuth::new(profile.path());
        store.save(&json!({"clientId":"123-fixture.apps.googleusercontent.com","clientSecret":"fixture-secret"})).unwrap();
        for (id, expected) in [
            ("com.tezbar.native.google-calendar", true),
            ("com.tezbar.native.google-tasks", true),
            ("com.tezbar.native.google-maps-search", false),
            ("com.example.fake-google-calendar", false),
        ] {
            let mut command = tokio::process::Command::new("fixture");
            store.configure_worker(id, &mut command).unwrap();
            let actual = command.as_std().get_envs().any(|(name, value)| {
                name == CLIENT_SECRET_ENV && value.is_some_and(|v| v == "fixture-secret")
            });
            assert_eq!(actual, expected);
        }
    }
}
