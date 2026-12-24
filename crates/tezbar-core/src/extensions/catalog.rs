use super::own_catalog::{self, Derived};
use crate::common::{now_ms, read_json, write_json_atomic, CoreContext, CoreResult};
use serde_json::{json, Value};
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

#[derive(Clone)]
pub struct Catalog {
    ctx: CoreContext,
    cache: Arc<tokio::sync::Mutex<Option<(u64, Arc<Vec<Entry>>)>>>,
    fetching: Arc<tokio::sync::Mutex<bool>>,
}

impl Catalog {
    pub fn new(ctx: CoreContext) -> Self {
        Self {
            ctx,
            cache: Arc::new(tokio::sync::Mutex::new(None)),
            fetching: Arc::new(tokio::sync::Mutex::new(false)),
        }
    }

    async fn entries(&self) -> Result<Arc<Vec<Entry>>, String> {
        let mut cache = self.cache.lock().await;
        if let Some((_, entries)) = cache.as_ref() {
            return Ok(entries.clone());
        }

        let path = self.ctx.paths.data_dir.join("extension-catalog.json");
        let read_path = path.clone();
        let disk = tokio::task::spawn_blocking(move || read_json(&read_path).ok())
            .await
            .map_err(|e| e.to_string())?;

        if let Some(value) = disk
            .as_ref()
            .filter(|v| v["version"].as_u64().unwrap_or(0) >= 6)
        {
            let fetched_at = value["fetchedAt"].as_u64().unwrap_or(0);
            let entries = prepare(normalize(&value["entries"]));
            if !entries.is_empty() {
                *cache = Some((fetched_at, entries.clone()));

                // Non-blocking background refresh if catalog is older than 24 hours
                if now_ms().saturating_sub(fetched_at) >= 86_400_000 {
                    let this = self.clone();
                    tokio::spawn(async move {
                        let _ = this.refresh().await;
                    });
                }

                return Ok(entries);
            }
        }

        // Fresh start without disk cache: trigger background download without blocking UI
        let this = self.clone();
        tokio::spawn(async move {
            let _ = this.refresh().await;
        });

        // Return empty entries immediately so curated loved + native extensions render in 0ms
        let fallback = prepare(vec![]);
        Ok(fallback)
    }

    pub async fn refresh(&self) -> Result<Arc<Vec<Entry>>, String> {
        {
            let mut fetching = self.fetching.lock().await;
            if *fetching {
                if let Some((_, entries)) = self.cache.lock().await.as_ref() {
                    return Ok(entries.clone());
                }
                return Ok(prepare(vec![]));
            }
            *fetching = true;
        }

        let result = self.do_refresh().await;
        *self.fetching.lock().await = false;
        if result.is_ok() {
            self.ctx.emit("extensions-catalog-updated", json!({}));
        }
        result
    }

    async fn do_refresh(&self) -> Result<Arc<Vec<Entry>>, String> {
        let base = std::env::var("RAYMES_EXTENSION_API_URL")
            .unwrap_or_else(|_| "https://api.supercmd.sh".into());
        let raw = Self::fetch_catalog(&base).await?;
        let normalized = normalize(&raw);
        if normalized.is_empty() {
            return Err("Empty catalog received".into());
        }

        let path = self.ctx.paths.data_dir.join("extension-catalog.json");
        let saved = json!({
            "version": 6,
            "fetchedAt": now_ms(),
            "entries": normalized,
        });

        tokio::task::spawn_blocking(move || write_json_atomic(&path, &saved))
            .await
            .map_err(|e| e.to_string())??;

        let prepared = prepare(normalized);
        let mut cache = self.cache.lock().await;
        *cache = Some((now_ms(), prepared.clone()));
        Ok(prepared)
    }

    /// When each catalog extension's pre-built bundle last changed (ms), from a fresh
    /// catalog when the network allows and the cached one otherwise.
    pub(super) async fn bundle_times(
        &self,
    ) -> Result<std::collections::HashMap<String, u64>, String> {
        let entries = match self.refresh().await {
            Ok(entries) => entries,
            Err(error) => match self.cache.lock().await.as_ref() {
                Some((_, entries)) if !entries.is_empty() => entries.clone(),
                _ => return Err(error),
            },
        };
        Ok(entries
            .iter()
            .filter_map(|entry| {
                let name = entry.value["name"].as_str()?;
                let at = entry.value["bundleUpdatedAt"].as_str()?;
                let at = chrono::DateTime::parse_from_rfc3339(at).ok()?;
                Some((name.to_owned(), u64::try_from(at.timestamp_millis()).ok()?))
            })
            .collect())
    }

    async fn fetch_catalog(base: &str) -> Result<Value, String> {
        static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
        let client = CLIENT.get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .unwrap_or_default()
        });
        let url = format!("{}/extensions/catalog", base.trim_end_matches('/'));
        client
            .get(&url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?
            .json::<Value>()
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn search(&self, channel: &str, args: &[Value]) -> CoreResult {
        let body = args.first().cloned().unwrap_or(Value::Null);
        let options = if body.is_object() {
            &body
        } else {
            args.get(1).unwrap_or(&Value::Null)
        };
        let query = body
            .as_str()
            .or_else(|| body["query"].as_str())
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let offset = options["offset"].as_u64().unwrap_or(0).min(1_000_000) as usize;
        let limit = options["limit"].as_u64().unwrap_or(25).clamp(1, 1000) as usize;

        let refresh = options["refresh"].as_bool().unwrap_or(false);
        // Newer published Tezbar lists arrive in the background and reload the Store.
        let ctx = self.ctx.clone();
        tokio::spawn(async move {
            let max_age = if refresh { 0 } else { own_catalog::STORE_MAX_AGE_MS };
            own_catalog::sync(&ctx, max_age).await;
        });
        if refresh {
            let this = self.clone();
            tokio::spawn(async move {
                let _ = this.refresh().await;
            });
        }

        // Two groups: "tezbar" (Tezbar's own extensions: native Rust packages and the
        // Tezbar-maintained JavaScript ones in loved_extensions.json) and "raycast" (the
        // community catalog). Without a source both are returned.
        let source = options["source"]
            .as_str()
            .filter(|s| matches!(*s, "tezbar" | "raycast"))
            .map(str::to_owned);
        // The Tezbar tab is available immediately from the lists in use. Keep the
        // existing Windows default for callers that have not selected a source.
        let with_raycast = source.as_deref() != Some("tezbar")
            && (!cfg!(target_os = "windows") || source.as_deref() == Some("raycast"));
        let catalog = if with_raycast {
            self.entries().await.unwrap_or_default()
        } else {
            Arc::default()
        };
        let ctx = self.ctx.clone();
        let entries = tokio::task::spawn_blocking(move || {
            let lists = own_catalog::current();
            let loved = &lists.loved;
            let entries = if !with_raycast {
                loved
                    .iter()
                    .filter(|v| query.is_empty() || v.to_string().to_lowercase().contains(&query))
                    .cloned()
                    .collect()
            } else {
                let mut scored: Vec<_> = catalog
                    .iter()
                    .map(|entry| (entry, entry.keys.score(&entry.value, &query)))
                    .filter(|(_, score)| *score > 0.)
                    .collect();
                scored.sort_by(|(a, sa), (b, sb)| {
                    sb.total_cmp(sa)
                        .then_with(|| {
                            b.value["installCount"]
                                .as_u64()
                                .cmp(&a.value["installCount"].as_u64())
                        })
                        .then_with(|| a.value["title"].as_str().cmp(&b.value["title"].as_str()))
                });
                merge_own(
                    loved.clone(),
                    scored
                        .into_iter()
                        .map(|(entry, _)| manifest(&entry.value))
                        .collect(),
                    &query,
                )
            };
            let mut entries = merge_native(entries, &query, super::v2_catalog::manifests(&ctx));
            tag_sources(&mut entries, loved);
            if let Some(source) = &source {
                entries.retain(|item| item["source"] == source.as_str());
            }
            entries
        })
        .await
        .map_err(|e| e.to_string())?;
        if channel == "extensions:searchStore" {
            return Ok(json!(entries));
        }
        let total = entries.len();
        let items: Vec<_> = entries.into_iter().skip(offset).take(limit).collect();
        Ok(
            json!({"hasMore":offset + items.len() < total,"items":items,"total":total,"offset":offset,"limit":limit}),
        )
    }
}

pub(super) fn source_for_id(id: &str) -> &'static str {
    static OWN_IDS: Derived<std::collections::HashSet<String>> = Derived::new();
    let ids = OWN_IDS.get(|lists| {
        lists
            .loved
            .iter()
            .filter_map(|v| v["id"].as_str().map(str::to_owned))
            .collect()
    });
    if ids.contains(id) || id.starts_with("com.tezbar.native.") {
        "tezbar"
    } else {
        "raycast"
    }
}

/// Tezbar's own extensions are the native packages and the Tezbar-maintained list; every
/// other entry comes from the Raycast community catalog.
fn tag_sources(entries: &mut [Value], loved: &[Value]) {
    let ours: std::collections::HashSet<String> = loved
        .iter()
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect();
    for item in entries {
        let id = item["id"].as_str().unwrap_or("");
        let tezbar = ours.contains(id) || id.starts_with("com.tezbar.native.");
        item["source"] = json!(if tezbar { "tezbar" } else { "raycast" });
    }
}

// Keep curated repositories and command metadata, enriched with live store data.
fn merge_own(loved: Vec<Value>, mut entries: Vec<Value>, query: &str) -> Vec<Value> {
    let live: std::collections::HashMap<String, &Value> = entries
        .iter()
        .filter_map(|item| item["id"].as_str().map(|id| (id.to_owned(), item)))
        .collect();
    let mut own: Vec<Value> = loved
        .into_iter()
        .filter(|item| query.is_empty() || score_native(item, query) > 0.)
        .map(|mut item| {
            if let Some(source) = item["id"].as_str().and_then(|id| live.get(id)) {
                for field in [
                    "downloadCount",
                    "iconUrl",
                    "authorIconUrl",
                    "screenshotUrls",
                ] {
                    if !source[field].is_null() {
                        item[field] = source[field].clone();
                    }
                }
            }
            item
        })
        .collect();
    let ids: std::collections::HashSet<String> = own
        .iter()
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect();
    entries.retain(|item| !ids.contains(item["id"].as_str().unwrap_or("")));
    own.extend(entries);
    own
}

// Merge before pagination; a complete replacement takes precedence, while a
// partial replacement leaves the V1 entry reachable for remaining commands.
fn merge_native(mut entries: Vec<Value>, query: &str, manifests: Vec<Value>) -> Vec<Value> {
    for entry in &mut entries {
        let rule = super::acquisition::for_id(entry["id"].as_str().unwrap_or(""));
        if rule != Ok(super::acquisition::Rule::Remote) {
            entry["acquisition"] = super::acquisition::metadata(rule);
        }
    }
    let mut native: Vec<_> = manifests
        .into_iter()
        .filter(|v| query.is_empty() || score_native(v, &query) > 0.)
        .collect();
    native.sort_by(|a, b| {
        score_native(b, &query)
            .total_cmp(&score_native(a, &query))
            .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
    });
    let replaced: std::collections::HashSet<String> = native
        .iter()
        .filter(|v| v["status"] == "complete")
        .flat_map(|v| {
            let mut ids: Vec<String> = v["replaces"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            if let Some(slug) = v["slug"].as_str() {
                ids.extend(super::v2_runtime::compatible_ids(slug));
            }
            ids
        })
        .collect();
    entries.retain(|v| !replaced.contains(v["id"].as_str().unwrap_or("")));
    let mut native: Vec<Value> = native
        .into_iter()
        .map(super::v2_catalog::store_item)
        .collect();
    native.extend(entries);
    let mut seen = std::collections::HashSet::new();
    native.retain(|item| {
        item["id"]
            .as_str()
            .is_some_and(|id| seen.insert(id.to_owned()))
    });
    native
}

fn score_native(v: &Value, query: &str) -> f64 {
    if query.is_empty() {
        return 1.;
    }
    let mut value = v.clone();
    value["title"] = v["name"].clone();
    score(&value, query)
}

fn normalize(value: &Value) -> Vec<Value> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["name"].as_str().is_some_and(|s| !s.is_empty()))
        .map(|v| {
            let name = v["name"].as_str().unwrap_or("");
            let title = v["title"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(name);
            let description = v["description"].as_str().unwrap_or("");
            let author = v["author"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| v["contributors"][0].as_str())
                .unwrap_or("Raycast Community");
            let icon_url = v["iconUrl"].as_str().or_else(|| v["icon_url"].as_str());
            let icon = v["icon"].as_str();
            let screenshots = v["screenshotUrls"]
                .as_array()
                .or_else(|| v["screenshot_urls"].as_array());
            let install_count = v["installCount"]
                .as_u64()
                .or_else(|| v["install_count"].as_u64())
                .unwrap_or(0);
            let categories = v["categories"].clone();
            let commands = v["commands"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    let cmd_name = c["name"].as_str()?;
                    let cmd_title = c["title"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(cmd_name);
                    let cmd_desc = c["description"].as_str().unwrap_or("");
                    Some(json!({
                        "name": cmd_name,
                        "title": cmd_title,
                        "description": cmd_desc
                    }))
                })
                .collect::<Vec<_>>();

            let mut obj = serde_json::Map::new();
            obj.insert("name".into(), json!(name));
            obj.insert("title".into(), json!(title));
            obj.insert("description".into(), json!(description));
            obj.insert("author".into(), json!(author));
            obj.insert("installCount".into(), json!(install_count));
            obj.insert("categories".into(), categories);
            obj.insert("platforms".into(), v["platforms"].clone());
            obj.insert("commands".into(), json!(commands));
            if let Some(u) = icon_url {
                obj.insert("iconUrl".into(), json!(u));
            }
            if let Some(i) = icon {
                obj.insert("icon".into(), json!(i));
            }
            if let Some(s) = screenshots {
                obj.insert("screenshotUrls".into(), json!(s));
            }
            // Drives extension update checks: installs use this pre-built bundle.
            if let Some(at) = v["bundleUpdatedAt"].as_str() {
                obj.insert("bundleUpdatedAt".into(), json!(at));
            }
            Value::Object(obj)
        })
        .collect()
}

fn manifest(v: &Value) -> Value {
    let name = v["name"].as_str().unwrap_or("");
    let author = v["author"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| v["contributors"][0].as_str())
        .unwrap_or("Raycast Community");
    json!({"id":format!("raycast.{name}"),"name":v["title"].as_str().filter(|s|!s.is_empty()).unwrap_or(name),
        "description":v["description"].as_str().unwrap_or(""),"author":author,"version":"latest",
        "repository":format!("https://github.com/raycast/extensions/tree/main/extensions/{name}"),
        "downloadCount":v["installCount"],"icon":v["icon"],"iconUrl":v["iconUrl"],
        "authorIconUrl":super::registry::avatar(&json!(author)),"screenshotUrls":v["screenshotUrls"],
        "categories":v["categories"],"commands":v["commands"],"owner":author,"platforms":v["platforms"]})
}

fn token_score(value: &str, query: &str, exact: f64, prefix: f64) -> f64 {
    let tokens: Vec<_> = value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|v| !v.is_empty())
        .collect();
    if tokens.contains(&query) {
        exact
    } else if tokens.iter().any(|t| t.starts_with(query)) {
        prefix
    } else {
        0.
    }
}

pub struct Entry {
    pub value: Value,
    pub keys: SearchKeys,
}

fn prepare(values: Vec<Value>) -> Arc<Vec<Entry>> {
    Arc::new(
        values
            .into_iter()
            .map(|value| Entry {
                keys: SearchKeys::new(&value),
                value,
            })
            .collect(),
    )
}

pub struct SearchKeys {
    name: String,
    title: String,
    fields: [String; 6],
}

impl SearchKeys {
    pub fn new(v: &Value) -> Self {
        let name = v["name"].as_str().unwrap_or("").to_lowercase();
        let title = v["title"].as_str().unwrap_or("").to_lowercase();
        Self {
            fields: [
                name.clone(),
                title.clone(),
                v["categories"].to_string().to_lowercase(),
                v["author"].as_str().unwrap_or("").to_lowercase(),
                v["commands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| {
                        format!(
                            "{} {}",
                            c["name"].as_str().unwrap_or(""),
                            c["title"].as_str().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase(),
                v["description"].as_str().unwrap_or("").to_lowercase(),
            ],
            name,
            title,
        }
    }

    pub fn score(&self, v: &Value, query: &str) -> f64 {
        if query.is_empty() {
            return 1.;
        }
        let mut score = 0.;
        if self.name == query || self.title == query {
            score += 10000.;
        }
        if self.name.starts_with(query) || self.title.starts_with(query) {
            score += 9000.;
        }
        for (text, (exact, prefix)) in self.fields.iter().zip([
            (8200., 7200.),
            (8000., 7000.),
            (3000., 2200.),
            (2200., 1600.),
            (1800., 1200.),
            (900., 550.),
        ]) {
            score += token_score(text, query, exact, prefix);
        }
        if query.len() >= 4 {
            if self.name.contains(query) || self.title.contains(query) {
                score += 1400.;
            }
            if self.fields[5].contains(query) {
                score += 350.;
            }
        }
        let installs = v["installCount"].as_f64().unwrap_or(0.);
        if score > 0. && installs > 0. {
            score += (installs.log10() * 80.).min(500.);
        }
        score
    }
}

fn score(v: &Value, query: &str) -> f64 {
    SearchKeys::new(v).score(v, query)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn cached_catalog_shares_entries_and_preserves_channel_pagination() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreContext::headless(crate::common::CorePaths {
            data_dir: dir.path().into(),
            config_dir: dir.path().join("config"),
            resource_dir: dir.path().join("resources"),
            temp_dir: dir.path().join("tmp"),
            home_dir: dir.path().into(),
        });
        let catalog = Catalog::new(ctx);
        let entries = prepare(vec![
            json!({"name":"zzfixture-one","title":"ZZFixture One","installCount":10}),
            json!({"name":"zzfixture-two","title":"ZZFixture Two","installCount":20}),
        ]);
        *catalog.cache.lock().await = Some((now_ms(), entries.clone()));
        assert!(Arc::ptr_eq(&entries, &catalog.entries().await.unwrap()));
        assert!(Arc::ptr_eq(&entries, &catalog.entries().await.unwrap()));
        if !cfg!(target_os = "windows") {
            let all = catalog
                .search("extensions:searchStore", &[json!("zzfixture")])
                .await
                .unwrap();
            let page = catalog
                .search(
                    "extension:search-store",
                    &[json!({"query":"zzfixture","offset":1,"limit":1})],
                )
                .await
                .unwrap();
            assert_eq!(all.as_array().unwrap().len(), 2);
            assert_eq!(all[0]["id"], "raycast.zzfixture-two");
            assert_eq!(page["items"], json!([all[1].clone()]));
            assert_eq!(page["total"], 2);
            assert_eq!(page["hasMore"], false);
        }
        let community = prepare(vec![
            json!({"name":"zzfixture-windows","title":"ZZFixture Windows","platforms":["Windows"]}),
            json!({"name":"zzfixture-mac","title":"ZZFixture Mac","platforms":["macOS"]}),
        ]);
        *catalog.cache.lock().await = Some((now_ms(), community));
        let own = catalog
            .search(
                "extension:search-store",
                &[json!({"source":"tezbar","limit":1000})],
            )
            .await
            .unwrap();
        assert!(own["total"].as_u64().unwrap() > 0);
        assert!(own["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["source"] == "tezbar"));
        // The JavaScript ones follow the native ones, which alone can fill a whole page.
        let total = own["total"].as_u64().unwrap();
        let (mut seen, mut javascript) = (0, false);
        while seen < total {
            let page = catalog
                .search(
                    "extension:search-store",
                    &[json!({"source":"tezbar","offset":seen,"limit":1000})],
                )
                .await
                .unwrap();
            let items = page["items"].as_array().unwrap();
            assert!(!items.is_empty());
            seen += items.len() as u64;
            assert_eq!(page["hasMore"], seen < total);
            javascript |= items.iter().any(|e| e["runtime"] == "javascript");
        }
        assert!(javascript);
        let raycast = catalog
            .search(
                "extension:search-store",
                &[json!({"source":"raycast","query":"zzfixture","limit":1})],
            )
            .await
            .unwrap();
        assert_eq!(raycast["total"], 2);
        assert_eq!(raycast["items"][0]["source"], "raycast");
        assert_eq!(
            SearchKeys::new(&json!({"name":"arc","title":"Arc"})).score(&Value::Null, "arc"),
            35200.
        );
    }
    #[test]
    fn curated_replacements_keep_live_counts_and_artwork() {
        let items = merge_own(
            vec![
                json!({"id":"raycast.example","repository":"https://github.com/tezbar/example","commands":[{"name":"own"}]}),
                json!({"id":"com.tezbar.translate","repository":"https://github.com/tezbar/translate"}),
            ],
            vec![
                json!({"id":"raycast.example","repository":"upstream","downloadCount":42000,"iconUrl":"https://cdn/icon.png","commands":[{"name":"upstream"}]}),
                json!({"id":"raycast.other"}),
            ],
            "",
        );
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["downloadCount"], 42000);
        assert_eq!(items[0]["iconUrl"], "https://cdn/icon.png");
        assert_eq!(items[0]["repository"], "https://github.com/tezbar/example");
        assert_eq!(items[0]["commands"][0]["name"], "own");
        assert_eq!(items[1]["id"], "com.tezbar.translate");
    }
    #[test]
    fn short_queries_do_not_match_unrelated_substrings() {
        assert_eq!(
            score(
                &json!({"name":"search","title":"Search","description":"search"}),
                "arc"
            ),
            0.
        );
        assert!(score(&json!({"name":"arc","title":"Arc"}), "arc") > 10000.);
    }
    #[test]
    fn store_entries_split_into_tezbar_and_raycast() {
        let loved = vec![
            json!({"id":"raycast.forked"}),
            json!({"id":"com.tezbar.translate"}),
        ];
        let mut entries = vec![
            json!({"id":"com.tezbar.native.timers"}),
            json!({"id":"raycast.forked"}),
            json!({"id":"com.tezbar.translate"}),
            json!({"id":"raycast.community"}),
        ];
        tag_sources(&mut entries, &loved);
        let sources: Vec<_> = entries
            .iter()
            .map(|e| e["source"].as_str().unwrap())
            .collect();
        assert_eq!(sources, ["tezbar", "tezbar", "tezbar", "raycast"]);
    }
    #[test]
    fn own_v1_catalog_keeps_declared_ids_and_command_count() {
        let loved: Vec<Value> =
            serde_json::from_str(include_str!("loved_extensions.json")).unwrap();
        assert_eq!(loved.len(), 98);
        assert_eq!(
            loved
                .iter()
                .map(|v| v["commands"].as_array().unwrap().len())
                .sum::<usize>(),
            249
        );
        let ids: std::collections::HashSet<_> =
            loved.iter().filter_map(|v| v["id"].as_str()).collect();
        assert_eq!(ids.len(), loved.len());
        assert!(ids.contains("com.tezbar.google-translate"));
        assert!(ids.contains("com.tezbar.visual-studio-code"));
        assert_eq!(
            loved
                .iter()
                .find(|v| v["id"] == "com.tezbar.google-translate")
                .unwrap()["slug"],
            "translate"
        );
    }
    fn native_fixture(pinned: bool, partial: bool) -> Value {
        let mut m = json!({"schemaVersion":3,"runtime":"rust","execution":"process","protocolVersion":1,
            "id":"com.tezbar.native.synthetic","slug":"synthetic","name":"Synthetic","version":"1.0.0",
            "capabilities":[],"commands":[{"name":"run","runtime":"rust","platforms":["macOS","Windows"]}],
            "replaces":["raycast.synthetic"],"platforms":["macOS","Windows"],"artifacts":{}});
        if pinned {
            m["artifacts"][super::super::process_install::target()] = json!({"sha256":"0".repeat(64),"executable":"bin/synthetic","executableSha256":"1".repeat(64)});
        }
        if partial {
            m["commands"].as_array_mut().unwrap().push(
                json!({"name":"legacy","runtime":"unavailable","platforms":["macOS","Windows"]}),
            );
        }
        m
    }
    #[tokio::test]
    async fn missing_raycast_catalog_reports_unpublished_native_item() {
        let unpinned = native_fixture(false, false);
        let items = merge_native(
            vec![],
            "synthetic",
            vec![super::super::v2_catalog::describe(unpinned.clone())],
        );
        let native = &items[0];
        assert_eq!(native["author"], "Tezbar");
        assert_eq!(native["runtime"], "rust");
        assert_eq!(native["nativeV2"]["schemaVersion"], 3);
        assert_eq!(native["nativeV2"]["commands"][0]["runtime"], "unavailable");
        assert_eq!(native["platforms"], json!(["macOS", "Windows"]));
        let temp = tempfile::tempdir().unwrap();
        let ctx = CoreContext::headless(crate::common::CorePaths {
            data_dir: temp.path().into(),
            config_dir: temp.path().join("config"),
            resource_dir: temp.path().join("resources"),
            temp_dir: temp.path().join("tmp"),
            home_dir: temp.path().into(),
        });
        let result = super::super::process_install::install(&ctx, unpinned, None).await;
        assert!(result.unwrap_err().contains("artifact"));
        assert!(!super::super::v2_catalog::installed(
            &ctx,
            "com.tezbar.native.synthetic"
        ));
    }
    #[test]
    fn synthetic_native_coverage_preserves_legacy_before_pagination() {
        for (pinned, partial, keep_legacy) in [
            (false, false, true),
            (true, false, false),
            (true, true, true),
        ] {
            let entries = merge_native(
                vec![
                    json!({"id":"raycast.synthetic","name":"Synthetic"}),
                    json!({"id":"raycast.synthetic","name":"Duplicate"}),
                ],
                "synthetic",
                vec![super::super::v2_catalog::describe(native_fixture(
                    pinned, partial,
                ))],
            );
            assert_eq!(
                entries
                    .iter()
                    .filter(|v| v["id"] == "com.tezbar.native.synthetic")
                    .count(),
                1
            );
            assert_eq!(
                entries
                    .iter()
                    .filter(|v| v["id"] == "raycast.synthetic")
                    .count(),
                usize::from(keep_legacy)
            );
            assert_eq!(
                entries.iter().take(1).next().unwrap()["id"],
                "com.tezbar.native.synthetic"
            );
            assert_eq!(
                entries.iter().skip(1).take(1).count(),
                usize::from(keep_legacy)
            );
        }
    }
    #[test]
    fn local_only_catalog_preserves_legacy_until_installed() {
        use super::super::{acquisition::Rule, v2_catalog::describe_with_route};
        for installed in [false, true] {
            let native = describe_with_route(
                native_fixture(true, false),
                installed,
                Ok(Rule::LocalImportOnly),
            );
            assert_eq!(
                native["commands"][0]["runtime"],
                if installed { "rust" } else { "unavailable" }
            );
            let entries = merge_native(
                vec![json!({"id":"raycast.synthetic","name":"Synthetic"})],
                "synthetic",
                vec![native],
            );
            assert_eq!(
                entries.iter().any(|v| v["id"] == "raycast.synthetic"),
                !installed
            );
        }
        let invalid = describe_with_route(
            native_fixture(true, false),
            false,
            Err("bad acquisition".into()),
        );
        assert_eq!(invalid["status"], "unavailable");
    }
}
