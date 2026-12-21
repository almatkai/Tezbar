//! Tezbar's own extension lists: the curated list (`loved`) and the native Rust package
//! references with their pinned release digests (`native`).
//!
//! The lists ship inside the app and are extended at run time by the copy Tezbar
//! publishes at [`REMOTE_URL`] (`scripts/publish-extension-lists.mjs`), so a new
//! extension or a newer pinned release reaches every installed app without an app
//! update. A published copy is accepted only when its minisign signature verifies
//! against the updater public key, the key that already authorizes app updates, and it
//! is newer than the copy in use: the file's host can neither pin an artifact Tezbar did
//! not sign nor roll the lists back.
use super::process_install;
use crate::common::{now_ms, read_json, write_json_atomic, CoreContext};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, RwLock},
    time::Duration,
};

const REMOTE_URL: &str =
    "https://raw.githubusercontent.com/almatkai/Tezbar/main/catalog/extensions.json";
const SCHEMA: u64 = 1;
const CACHE_FILE: &str = "tezbar-extension-lists.json";
const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Opening the Store looks for a newer list at most this often.
pub(super) const STORE_MAX_AGE_MS: u64 = 5 * 60 * 1000;
/// The background check looks at most this often. Unchanged lists cost one 304.
pub(super) const BACKGROUND_MAX_AGE_MS: u64 = 60 * 60 * 1000;

pub(super) struct Lists {
    /// Milliseconds since the epoch at publication; 0 for the copy built into the app.
    issued_at: u64,
    pub loved: Vec<Value>,
    pub native: Vec<Value>,
}

fn bundled() -> Arc<Lists> {
    static BUNDLED: OnceLock<Arc<Lists>> = OnceLock::new();
    BUNDLED
        .get_or_init(|| {
            Arc::new(Lists {
                issued_at: 0,
                loved: serde_json::from_str(include_str!("loved_extensions.json"))
                    .expect("bundled extension catalog"),
                native: serde_json::from_str(include_str!("v2_catalog.json"))
                    .expect("bundled extension catalog"),
            })
        })
        .clone()
}

fn public_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| {
        let policy: Value = serde_json::from_str(include_str!(
            "../../../../packaging/legacy-app-policy.json"
        ))
        .expect("locked app policy");
        policy["plugins"]["updater"]["pubkey"]
            .as_str()
            .expect("locked updater public key")
            .to_owned()
    })
}

fn decode_base64_text(text: &str) -> Result<String, String> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| "Malformed extension list signature".into())
}

/// `signature` is the content of the `.sig` file the updater signer writes.
fn verify(document: &str, signature: &str, key: &str) -> Result<(), String> {
    let key = minisign_verify::PublicKey::decode(&decode_base64_text(key)?)
        .map_err(|_| "Invalid extension list public key")?;
    let signature = minisign_verify::Signature::decode(&decode_base64_text(signature)?)
        .map_err(|_| "Malformed extension list signature")?;
    key.verify(document.as_bytes(), &signature, false)
        .map_err(|_| "Extension list signature does not verify".into())
}

fn parse(document: &str) -> Result<Lists, String> {
    let value: Value =
        serde_json::from_str(document).map_err(|_| "Extension list is not valid JSON")?;
    if value["schema"].as_u64() != Some(SCHEMA) {
        return Err("Unsupported extension list schema".into());
    }
    let issued_at = value["issuedAt"]
        .as_u64()
        .filter(|t| *t > 0)
        .ok_or("Extension list has no publication time")?;
    let list = |name: &str| -> Result<Vec<Value>, String> {
        let items = value[name]
            .as_array()
            .ok_or_else(|| format!("Extension list has no {name} array"))?;
        let mut ids = HashSet::new();
        for item in items {
            let id = item["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or_else(|| format!("A {name} entry has no id"))?;
            if !ids.insert(id) {
                return Err(format!("Duplicate {name} entry {id}"));
            }
        }
        Ok(items.clone())
    };
    Ok(Lists {
        issued_at,
        loved: list("loved")?,
        native: list("native")?,
    })
}

/// The published file: `{"document": "<lists JSON>", "signature": "<minisign>"}`. One
/// file, so a CDN can never serve a document next to another version's signature.
fn open(envelope: &Value, key: &str) -> Result<Lists, String> {
    let document = envelope["document"]
        .as_str()
        .ok_or("Extension list has no document")?;
    let signature = envelope["signature"]
        .as_str()
        .ok_or("Extension list has no signature")?;
    verify(document, signature, key)?;
    parse(document)
}

fn version(manifest: &Value) -> Option<semver::Version> {
    semver::Version::parse(manifest["version"].as_str()?).ok()
}

/// Published entries win, with two exceptions that keep every app version working: a
/// native package this app cannot run (for example one that needs a newer Tezbar) is
/// skipped, and a newer or runnable release pinned by the app itself is kept. Entries
/// only the app knows stay, so a list published before an app release hides nothing.
fn merge(app: &Lists, published: Lists) -> Lists {
    let known: HashMap<&str, &Value> = app
        .native
        .iter()
        .filter_map(|m| Some((m["id"].as_str()?, m)))
        .collect();
    let mut native: Vec<Value> = published
        .native
        .into_iter()
        .filter(|new| {
            if process_install::validate(new).is_err() {
                return false;
            }
            match new["id"].as_str().and_then(|id| known.get(id)) {
                Some(old) => {
                    version(new) >= version(old)
                        && (process_install::artifact(new).is_ok()
                            || process_install::artifact(old).is_err())
                }
                None => true,
            }
        })
        .collect();
    let mut loved = published.loved;
    for (list, own) in [(&mut native, &app.native), (&mut loved, &app.loved)] {
        let ids: HashSet<String> = list
            .iter()
            .filter_map(|v| v["id"].as_str().map(str::to_owned))
            .collect();
        list.extend(
            own.iter()
                .filter(|v| !v["id"].as_str().is_some_and(|id| ids.contains(id)))
                .cloned(),
        );
    }
    Lists {
        issued_at: published.issued_at,
        loved,
        native,
    }
}

struct Checked {
    etag: Option<String>,
    at: u64,
}

struct Store {
    in_use: RwLock<Option<Arc<Lists>>>,
    cache: OnceLock<PathBuf>,
    checked: Mutex<Checked>,
    busy: tokio::sync::Mutex<()>,
}

impl Store {
    const fn new() -> Self {
        Self {
            in_use: RwLock::new(None),
            cache: OnceLock::new(),
            checked: Mutex::new(Checked { etag: None, at: 0 }),
            busy: tokio::sync::Mutex::const_new(()),
        }
    }

    fn checked(&self) -> std::sync::MutexGuard<'_, Checked> {
        self.checked.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The cached copy keeps the published document and signature and is verified again
    /// on load, rather than trusted because it is on disk.
    fn read_cache(&self, key: &str) -> Option<Lists> {
        let saved = read_json(self.cache.get()?).ok()?;
        let lists = open(&saved, key)
            .map_err(|e| log::warn!("Ignoring cached extension list: {e}"))
            .ok()?;
        self.checked().etag = saved["etag"].as_str().map(str::to_owned);
        Some(merge(&bundled(), lists))
    }

    fn current(&self, key: &str) -> Arc<Lists> {
        if let Some(lists) = self.in_use.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return lists.clone();
        }
        if self.cache.get().is_none() {
            return bundled();
        }
        let mut slot = self.in_use.write().unwrap_or_else(|e| e.into_inner());
        slot.get_or_insert_with(|| self.read_cache(key).map_or_else(bundled, Arc::new))
            .clone()
    }

    /// Download the published lists and use them when they are newer. Returns whether
    /// the lists in use changed.
    async fn refresh(&self, url: &str, key: &str, max_age: u64) -> Result<bool, String> {
        let Ok(_busy) = self.busy.try_lock() else {
            return Ok(false);
        };
        let in_use = self.current(key).issued_at;
        let etag = {
            let mut checked = self.checked();
            if now_ms().saturating_sub(checked.at) < max_age {
                return Ok(false);
            }
            // Counted before the request, so an offline machine does not retry at once.
            checked.at = now_ms();
            checked.etag.clone()
        };
        let Some((mut envelope, etag)) = fetch(url, etag).await? else {
            return Ok(false);
        };
        let lists = open(&envelope, key)?;
        self.checked().etag = etag.clone();
        if lists.issued_at <= in_use {
            return Ok(false);
        }
        let merged = tokio::task::spawn_blocking(move || merge(&bundled(), lists))
            .await
            .map_err(|e| e.to_string())?;
        *self.in_use.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(merged));
        if let Some(path) = self.cache.get().cloned() {
            envelope["etag"] = json!(etag);
            tokio::task::spawn_blocking(move || write_json_atomic(&path, &envelope))
                .await
                .map_err(|e| e.to_string())??;
        }
        Ok(true)
    }
}

/// `None` when the server still has the copy named by `etag`.
async fn fetch(
    url: &str,
    etag: Option<String>,
) -> Result<Option<(Value, Option<String>)>, String> {
    use futures_util::StreamExt;
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default()
    });
    let mut request = client.get(url);
    if let Some(etag) = etag {
        request = request.header("If-None-Match", etag);
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(None);
    }
    let response = response.error_for_status().map_err(|e| e.to_string())?;
    let etag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err("Extension list is too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let envelope =
        serde_json::from_slice(&bytes).map_err(|_| "Extension list is not valid JSON")?;
    Ok(Some((envelope, etag)))
}

static STORE: Store = Store::new();

/// Say where the published copy is cached. Nothing is read until the lists are needed.
pub(super) fn init(ctx: &CoreContext) {
    let _ = STORE.cache.set(ctx.paths.data_dir.join(CACHE_FILE));
}

/// The lists in use: the newest verified published copy merged with the built-in one.
pub(super) fn current() -> Arc<Lists> {
    STORE.current(public_key())
}

/// Look for newer published lists unless that happened within `max_age` ms, and tell
/// open surfaces when they changed. Failures keep the lists in use.
pub(super) async fn sync(ctx: &CoreContext, max_age: u64) -> bool {
    if cfg!(test) {
        // Unit tests stay offline and see only the built-in lists.
        return false;
    }
    let url = std::env::var("TEZBAR_EXTENSION_LISTS_URL").unwrap_or_else(|_| REMOTE_URL.into());
    match STORE.refresh(&url, public_key(), max_age).await {
        Ok(true) => {
            ctx.emit("extensions-catalog-updated", json!({}));
            true
        }
        Ok(false) => false,
        Err(error) => {
            log::warn!("Extension list refresh failed: {error}");
            false
        }
    }
}

/// A value computed from the lists in use, recomputed only when they change.
pub(super) struct Derived<T>(Mutex<Option<(Arc<Lists>, Arc<T>)>>);
impl<T> Derived<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }
    pub fn get(&self, build: impl FnOnce(&Lists) -> T) -> Arc<T> {
        let lists = current();
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((seen, value)) = slot.as_ref() {
            if Arc::ptr_eq(seen, &lists) {
                return value.clone();
            }
        }
        let value = Arc::new(build(&lists));
        *slot = Some((lists, value.clone()));
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // A throwaway key, and SIGNED_DOC signed with it by `tauri signer sign`.
    const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDJFNTQwQzkzMjk4NjU1QjkKUldTNVZZWXBrd3hVTGgxbGFOblVuZkRTTG1oQ1kySFJsMDRhVXNuU3JTb3kvVmNPWkV0bGJnbUYK";
    const SIGNED_DOC: &str = r#"{"schema":1,"issuedAt":5,"loved":[{"id":"raycast.example","name":"Example"}],"native":[{"id":"com.tezbar.native.example","slug":"example"}]}"#;
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTNVZZWXBrd3hVTHZoTFFzNTYxbzJJQjFvM3ErY1hYSlNqNzIwYjFheERqZ1B1WjkzUkc5UXlsVHZwcXUyd0wzc0VtbDZ5N21KOUlzT2RaZ1RxbHpoRGVsRnBOdHpZWWdzPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3ODYyNzQ3CWZpbGU6ZG9jLmpzb24KSUZVWEgxOEpEYlhhbFV6c1ZJWEJzNHlYZFVDckFCUzBZK0poOGNDcVppMVg0R05INjZIZFdXUTFINnJEeUxjWFZJd2ZCSHJKSTlCbVF0dlhQcTB1QkE9PQo=";

    fn native(slug: &str, version: &str, pinned: bool) -> Value {
        let mut m = json!({"schemaVersion":3,"runtime":"rust","execution":"process","protocolVersion":1,
            "id":format!("com.tezbar.native.{slug}"),"slug":slug,"name":slug,"version":version,
            "capabilities":[],"commands":[{"name":"run","runtime":"rust"}],"artifacts":{}});
        if pinned {
            m["artifacts"][process_install::target()] = json!({"sha256":"0".repeat(64),
                "executable":"bin/run","executableSha256":"1".repeat(64)});
        }
        m
    }
    fn lists(issued_at: u64, loved: Vec<Value>, native: Vec<Value>) -> Lists {
        Lists {
            issued_at,
            loved,
            native,
        }
    }
    fn versions(lists: &Lists) -> HashMap<&str, &str> {
        lists
            .native
            .iter()
            .map(|m| (m["slug"].as_str().unwrap(), m["version"].as_str().unwrap()))
            .collect()
    }

    #[test]
    fn parse_rejects_malformed_lists() {
        assert!(parse(SIGNED_DOC).is_ok());
        for bad in [
            json!({"schema": 2, "issuedAt": 5, "loved": [], "native": []}),
            json!({"schema": 1, "loved": [], "native": []}),
            json!({"schema": 1, "issuedAt": 5, "native": []}),
            json!({"schema": 1, "issuedAt": 5, "loved": [{}], "native": []}),
            json!({"schema": 1, "issuedAt": 5, "loved": [{"id":"a"},{"id":"a"}], "native": []}),
        ] {
            assert!(parse(&bad.to_string()).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_correctly_signed_lists_are_accepted() {
        let envelope = |document: &str, signature: &str| json!({"document":document,"signature":signature});
        let lists = open(&envelope(SIGNED_DOC, SIGNATURE), TEST_KEY).unwrap();
        assert_eq!(lists.issued_at, 5);
        // Same signature, one changed byte.
        let tampered = SIGNED_DOC.replace("\"issuedAt\":5", "\"issuedAt\":6");
        assert!(open(&envelope(&tampered, SIGNATURE), TEST_KEY).is_err());
        // Correctly signed, but not by the updater key the app trusts.
        assert!(open(&envelope(SIGNED_DOC, SIGNATURE), public_key()).is_err());
        assert!(open(&envelope(SIGNED_DOC, ""), TEST_KEY).is_err());
        assert!(open(&json!({"document": SIGNED_DOC}), TEST_KEY).is_err());
    }

    #[test]
    fn published_entries_extend_the_app_without_hiding_or_breaking_anything() {
        let app = lists(
            0,
            vec![json!({"id":"a","name":"Old"}), json!({"id":"only-in-app"})],
            vec![
                native("updated", "1.0.0", true),
                native("ahead", "2.0.0", true),
                native("runnable", "1.0.0", true),
                native("needs-newer-app", "1.0.0", true),
                native("only-in-app", "1.0.0", true),
            ],
        );
        let mut too_new = native("needs-newer-app", "2.0.0", true);
        too_new["minHostVersion"] = json!("99.0.0");
        let mut unknown_too_new = native("future", "1.0.0", true);
        unknown_too_new["minHostVersion"] = json!("99.0.0");
        let mut traversal = native("evil", "1.0.0", true);
        traversal["slug"] = json!("../evil");
        let merged = merge(
            &app,
            lists(
                9,
                vec![json!({"id":"new"}), json!({"id":"a","name":"New"})],
                vec![
                    native("updated", "1.1.0", true),
                    native("ahead", "1.9.0", true),
                    // Newer, but not published for this platform.
                    native("runnable", "1.1.0", false),
                    too_new,
                    unknown_too_new,
                    traversal,
                    native("added", "0.1.0", true),
                ],
            ),
        );
        assert_eq!(merged.issued_at, 9);
        assert_eq!(
            versions(&merged),
            HashMap::from([
                ("updated", "1.1.0"),
                ("ahead", "2.0.0"),
                ("runnable", "1.0.0"),
                ("needs-newer-app", "1.0.0"),
                ("only-in-app", "1.0.0"),
                ("added", "0.1.0"),
            ])
        );
        let loved: Vec<_> = merged.loved.iter().map(|v| v["id"].as_str().unwrap()).collect();
        assert_eq!(loved, ["new", "a", "only-in-app"]);
        assert_eq!(merged.loved[1]["name"], "New");
    }

    /// Serve `body` with an ETag, answering 304 when the client already has it.
    async fn serve(body: String) -> (String, Arc<Mutex<Vec<u16>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/extensions.json", listener.local_addr().unwrap());
        let statuses = Arc::new(Mutex::new(vec![]));
        let seen = statuses.clone();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = vec![0; 4096];
                let n = socket.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..n]).to_lowercase();
                let known = request.contains("if-none-match: \"v1\"");
                seen.lock().unwrap().push(if known { 304 } else { 200 });
                let response = if known {
                    "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".to_owned()
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        (url, statuses)
    }

    #[tokio::test]
    async fn a_published_extension_appears_without_an_app_update_and_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CACHE_FILE);
        let has_example =
            |lists: &Lists| lists.loved.iter().any(|v| v["id"] == "raycast.example");
        let envelope = json!({"document":SIGNED_DOC,"signature":SIGNATURE});
        let (url, statuses) = serve(envelope.to_string()).await;

        let store = Store::new();
        store.cache.set(path.clone()).unwrap();
        assert!(!has_example(&store.current(TEST_KEY)));
        assert_eq!(store.refresh(&url, TEST_KEY, 60_000).await, Ok(true));
        assert!(has_example(&store.current(TEST_KEY)));
        assert!(store.current(TEST_KEY).loved.len() > bundled().loved.len());
        // Within the maximum age nothing is requested; after it, one 304.
        assert_eq!(store.refresh(&url, TEST_KEY, 60_000).await, Ok(false));
        assert_eq!(store.refresh(&url, TEST_KEY, 0).await, Ok(false));
        assert_eq!(*statuses.lock().unwrap(), [200, 304]);

        // Restarted offline: the cached copy is used, and its ETag is remembered.
        let restarted = Store::new();
        restarted.cache.set(path.clone()).unwrap();
        assert!(has_example(&restarted.current(TEST_KEY)));
        assert_eq!(restarted.refresh(&url, TEST_KEY, 0).await, Ok(false));
        assert_eq!(*statuses.lock().unwrap(), [200, 304, 304]);

        // An edited cache file is not trusted.
        let mut edited = envelope.clone();
        edited["document"] = json!(SIGNED_DOC.replace("Example", "Evil"));
        write_json_atomic(&path, &edited).unwrap();
        let tampered = Store::new();
        tampered.cache.set(path).unwrap();
        assert!(!has_example(&tampered.current(TEST_KEY)));

        // Neither is a published file with a wrong signature.
        let (bad_url, _) = serve(edited.to_string()).await;
        let store = Store::new();
        assert!(store.refresh(&bad_url, TEST_KEY, 0).await.is_err());
        assert!(!has_example(&store.current(TEST_KEY)));
    }
}