use super::*;
use crate::common::{read_json, write_json_atomic, CorePaths};
use std::sync::atomic::AtomicUsize;
fn profile(root: &std::path::Path) -> CoreContext {
    std::fs::create_dir_all(root.join("home")).unwrap();
    CoreContext::headless(CorePaths {
        data_dir: root.join("data"),
        config_dir: root.join("config"),
        resource_dir: root.join("resources"),
        temp_dir: root.join("temp"),
        home_dir: root.join("home"),
    })
}
#[cfg(target_os = "macos")]
#[tokio::test]
async fn opening_launcher_refreshes_installed_applications_before_search() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = CoreContext::new(
        profile(dir.path()).paths,
        Some(Arc::new(crate::host::TestHost {
            desktop: true,
            ..Default::default()
        })),
    );
    let applications = ctx.paths.home_dir.join("Applications");
    std::fs::create_dir_all(&applications).unwrap();
    let core = LauncherCore::new(ctx);
    core.search("").await.unwrap();

    let name = format!(
        "Tezbar Reopened Search {}",
        dir.path().file_name().unwrap().to_string_lossy()
    );
    let app = applications.join(format!("{name}.app"));
    std::fs::create_dir(&app).unwrap();
    // Every launcher show requests the home query, before any subsequent typing.
    core.search("").await.unwrap();
    let rows = core.search(&name).await.unwrap();
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .any(|r| r["action"]["appPath"] == app.to_string_lossy().as_ref()),
        "new app is missing after reopening: {rows}"
    );

    std::fs::remove_dir(&app).unwrap();
    core.search("").await.unwrap();
    let rows = core.search(&name).await.unwrap();
    assert!(
        !rows.as_array()
            .unwrap()
            .iter()
            .any(|r| r["action"]["appPath"] == app.to_string_lossy().as_ref()),
        "removed app remains after reopening: {rows}"
    );
    core.shutdown().await.unwrap();
}
#[cfg(target_os = "macos")]
#[tokio::test]
async fn launchpad_updates_after_application_installation_and_removal() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    let applications = ctx.paths.home_dir.join("Applications");
    std::fs::create_dir_all(&applications).unwrap();
    std::fs::create_dir(applications.join("Tezbar Existing Test.app")).unwrap();
    let core = LauncherCore::new(ctx);
    let initial = core
        .handle("path:complete", &[json!("`")])
        .await
        .unwrap()
        .unwrap();
    assert!(!initial.as_array().unwrap().is_empty());
    let name = format!(
        "Tezbar Newly Installed Search {}",
        dir.path().file_name().unwrap().to_string_lossy()
    );
    let app = applications.join(format!("{name}.app"));
    std::fs::create_dir(&app).unwrap();
    let rows = core
        .handle("path:complete", &[json!(format!("`{name}"))])
        .await
        .unwrap()
        .unwrap();
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .any(|r| r["appPath"] == app.to_string_lossy().as_ref()),
        "installed app is missing from launchpad: {rows}"
    );
    std::fs::remove_dir(&app).unwrap();
    let rows = core
        .handle("path:complete", &[json!(format!("`{name}"))])
        .await
        .unwrap()
        .unwrap();
    assert!(
        rows.as_array().unwrap().is_empty(),
        "removed app remains in launchpad: {rows}"
    );
    core.shutdown().await.unwrap();
}
#[tokio::test]
async fn crowded_index_preserves_application_and_keyboard_layout_parity() {
    let dir = tempfile::tempdir().unwrap();
    let core = LauncherCore::new(profile(dir.path()));
    let cases = [
        ("Google Chrome", vec!["chrome", "сркщьу", "хром"]),
        ("Telegram", vec!["telegram", "еудупкфь", "телеграм"]),
        ("Discord", vec!["discord", "вшысщкв", "дискорд"]),
        ("Docker", vec!["docker", "вщслук", "докер"]),
        ("Safari", vec!["safari", "ыфафкш", "сафари"]),
        ("Xcode", vec!["xcode", "чсщву", "икскод"]),
        (
            "Visual Studio Code",
            vec!["vs code", "мы сщву", "vs сщву", "мы code", "вс код"],
        ),
    ];
    let mut docs: Vec<_> = cases
        .iter()
        .map(|(name, _)| {
            stores::document(
                &format!("app:{name}"),
                "applications",
                name,
                &format!("/Applications/{name}.app"),
                &format!("{name} /Applications/{name}.app"),
                json!({"type":"open-app","appName":name}),
                1,
            )
        })
        .collect();
    for n in 0..2500 {
        docs.push(stores::document(
            &format!("file:{n}"),
            "files",
            "vs code",
            &format!("/projects/{n}/vs/code/settings.json"),
            "vs code settings",
            json!({"type":"open-file","path":format!("/projects/{n}/vs/code/settings.json")}),
            now_ms(),
        ));
    }
    core.inner.db.upsert(docs, vec![]).await.unwrap();
    for (name, queries) in cases {
        for query in queries {
            let rows = core.search(query).await.unwrap();
            assert_eq!(
                rows[0]["id"],
                format!("app:{name}"),
                "query={query}, rows={rows}"
            );
            assert!(
                !rows
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["id"].as_str().unwrap().starts_with("deep-search:")),
                "query={query}"
            );
        }
    }
    let rows = core.search("несуществующее приложение").await.unwrap();
    assert!(rows[0]["id"].as_str().unwrap().starts_with("deep-search:"));
    core.shutdown().await.unwrap();
}
#[tokio::test]
async fn action_dispatch_is_in_process_and_query_learning_is_specific() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    let calls = Arc::new(Mutex::new(vec![]));
    let sink = calls.clone();
    ctx.set_router(Arc::new(move |c, a| {
        let sink = sink.clone();
        Box::pin(async move {
            if c == "core:extensions:launcher-search" {
                return Ok(json!([]));
            }
            sink.lock().unwrap().push((c, a));
            Ok(json!({"ok":true,"message":"Opened"}))
        })
    }))
    .unwrap();
    let core = LauncherCore::new(ctx);
    core.inner
        .db
        .upsert(
            vec![
                stores::document(
                    "app:gemini",
                    "applications",
                    "Gemini",
                    "Gemini app",
                    "gemini",
                    json!({"type":"open-app","appName":"Gemini"}),
                    1,
                ),
                stores::document(
                    "native:library",
                    "native-command",
                    "Open ~/Library",
                    "Reveal the hidden Library folder in Finder",
                    "in",
                    json!({"type":"run-native-command","commandId":"open-library"}),
                    1,
                ),
            ],
            vec![],
        )
        .await
        .unwrap();
    for _ in 0..3 {
        core.dispatch("search:execute",&[json!({"action":{"type":"run-native-command","commandId":"open-library"},"context":{"resultId":"native:library","query":"library","rank":1}})]).await.unwrap();
    }
    assert_eq!(core.search("").await.unwrap()[0]["id"], "native:library");
    assert_eq!(core.search("gemini").await.unwrap()[0]["id"], "app:gemini");
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|(c, _)| c == "core:native:execute"));
    core.dispatch("search:record-usage",&[json!({"action":{"type":"run-native-command","commandId":"open-library"},"context":{"resultId":"native:library","query":"gemini","rank":2}})]).await.unwrap();
    assert_eq!(
        core.search("gemini").await.unwrap()[0]["id"],
        "native:library"
    );
    let no = core
        .dispatch(
            "search:execute",
            &[json!({"type":"run-shell","command":"echo x; rm -rf /"})],
        )
        .await
        .unwrap();
    assert_eq!(no["ok"], false);
    assert_eq!(calls.lock().unwrap().len(), 3);
    assert!(core.handle("unowned", &[]).await.is_none());
    assert!(core
        .dispatch(
            "search:record-usage",
            &[json!({"type":"open-app","appName":"x"})]
        )
        .await
        .is_err());
    core.shutdown().await.unwrap();
}
#[tokio::test]
async fn settings_shortcut_failure_is_atomic_and_toggles_preserve_concurrent_keys() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    ctx.config
        .patch(&json!({"future":{"keep":true},"commandHotkeys":{"cmd":"old"}}))
        .unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let captured = count.clone();
    ctx.set_router(Arc::new(move |c, _| {
        let captured = captured.clone();
        Box::pin(async move {
            match c.as_str() {
                "core:shortcut:update-command" => {
                    captured.fetch_add(1, Ordering::SeqCst);
                    Ok(json!({"ok":false,"error":"In use"}))
                }
                "native-commands:list" | "core:extensions:commands" => Ok(json!([])),
                _ => Err(format!("Unexpected {c}")),
            }
        })
    }))
    .unwrap();
    let core = LauncherCore::new(ctx.clone());
    let result = core
        .dispatch("update-command-hotkey", &[json!("cmd"), json!("new")])
        .await
        .unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(ctx.config.read().unwrap()["commandHotkeys"]["cmd"], "old");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let mut tasks = vec![];
    for n in 0..8 {
        let c = core.clone();
        tasks.push(tokio::spawn(async move {
            c.dispatch(
                "toggle-command-enabled",
                &[json!(format!("cmd-{n}")), json!(false)],
            )
            .await
            .unwrap()
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    let config = ctx.config.read().unwrap();
    assert_eq!(config["disabledCommands"].as_object().unwrap().len(), 8);
    assert_eq!(config["future"]["keep"], true);
    core.dispatch(
        "save-settings",
        &[json!({"commandAliases":{"cmd":"Қазақ"}})],
    )
    .await
    .unwrap();
    assert_eq!(
        core.dispatch("get-settings", &[]).await.unwrap()["commandAliases"]["cmd"],
        "Қазақ"
    );
    core.shutdown().await.unwrap();
}
#[tokio::test]
async fn snippet_search_result_pastes_into_the_previous_app() {
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(crate::host::TestHost {
        allow_interaction: true,
        desktop: true,
        ..Default::default()
    });
    let ctx = CoreContext::new(profile(dir.path()).paths, Some(host));
    let search = ctx.paths.data_dir.join("search");
    std::fs::create_dir_all(&search).unwrap();
    write_json_atomic(&search.join("snippets.json"),&json!({"snippets":[{"id":"snippet:user:ip","trigger":"ip","body":"ipconfig getifaddr en0","createdAt":1}]})).unwrap();
    let calls = Arc::new(Mutex::new(vec![]));
    let sink = calls.clone();
    ctx.set_router(Arc::new(move |c, a| {
        let sink = sink.clone();
        Box::pin(async move {
            sink.lock().unwrap().push((c, a));
            Ok(json!({"ok":true,"message":"Pasted text"}))
        })
    }))
    .unwrap();
    let core = LauncherCore::new(ctx);
    let result = core
        .dispatch(
            "search:execute",
            &[json!({"action":{"type":"copy-text","text":"stale"},"context":{"resultId":"snippet:user:ip","query":"ip","rank":1}})],
        )
        .await
        .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    let calls = calls.lock().unwrap();
    assert!(
        calls.iter().any(|(c, _)| c == "core:platform:paste"),
        "{calls:?}"
    );
    core.shutdown().await.unwrap();
}
#[tokio::test]
async fn local_stores_keep_legacy_ids_and_never_index_clipboard_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    let search = ctx.paths.data_dir.join("search");
    std::fs::create_dir_all(&search).unwrap();
    write_json_atomic(&search.join("clipboard.json"),&json!({"items":[{"id":"text:old","kind":"text","text":"password=private-value-do-not-index","createdAt":1,"pinned":true,"isSecret":true}]})).unwrap();
    write_json_atomic(&search.join("notes.json"),&json!({"notes":[{"text":"<h1>Қазақ</h1><p>**Жазба** &amp; [link](https://example.com)</p>","createdAt":42}],"future":123})).unwrap();
    write_json_atomic(&search.join("snippets.json"),&json!({"snippets":[{"id":"snippet:today","trigger":"today","body":"Today ${date}","createdAt":1},{"id":"snippet:user:old","trigger":"greet","label":"Сәлем","body":"Hello ${year}","scope":"work","createdAt":2}],"future":true})).unwrap();
    let core = LauncherCore::new(ctx.clone());
    core.local_refresh().await.unwrap();
    assert_eq!(core.search("Қазақ").await.unwrap()[0]["id"], "note:42");
    let rows = core.dispatch("search:candidates", &[]).await.unwrap();
    assert!(!rows
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["category"] == "clipboard"));
    let snippets = core.dispatch("snippets:list", &[]).await.unwrap();
    let today = snippets
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "snippet:today")
        .unwrap();
    assert_eq!(today["title"], "Get today's date");
    assert_eq!(today["readonly"], true);
    let no = core
        .dispatch("snippets:delete", &[json!("snippet:today")])
        .await
        .unwrap();
    assert_eq!(no["ok"], false);
    let add = core
        .dispatch(
            "snippets:add",
            &[json!({"label":"Test","trigger":"GREET","body":"body"})],
        )
        .await
        .unwrap();
    assert_eq!(add["ok"], false);
    assert_eq!(
        read_json(&search.join("notes.json")).unwrap()["future"],
        123
    );
    assert_eq!(
        read_json(&search.join("snippets.json")).unwrap()["future"],
        true
    );
    core.shutdown().await.unwrap();
}
#[tokio::test]
async fn file_scan_is_bounded_to_profile_roots_and_skip_directories() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    let root = ctx.paths.home_dir.join("Desktop");
    std::fs::create_dir_all(root.join("node_modules")).unwrap();
    std::fs::write(root.join("good.rs"), "fn main() {}").unwrap();
    std::fs::write(root.join("node_modules/hidden.ts"), "private").unwrap();
    std::fs::write(ctx.paths.home_dir.join("outside.txt"), "outside").unwrap();
    let db = db::Database::new(ctx.paths.data_dir.join("search/index.sqlite3"));
    providers::scan(ctx.clone(), db.clone(), Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    let rows = db
        .call(|c| {
            let rows: i64 = c
                .query_row("SELECT count(*) FROM documents", [], |r| r.get(0))
                .unwrap();
            Ok(json!(rows))
        })
        .await
        .unwrap();
    assert_eq!(rows, 1);
    let rows = db.search("good".into(), false).await.unwrap();
    assert_eq!(rows[0]["category"], "files");
    assert_eq!(
        providers::resolve(&ctx.paths.home_dir, "/Desktop/..."),
        root.join("")
    );
}
#[tokio::test]
async fn file_scan_finds_downloads_and_drops_python_environments() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    let home = &ctx.paths.home_dir;
    let downloads = home.join("Downloads");
    let venv = home.join("Desktop/project/.venv/lib/python3.12/site-packages/pygments/styles");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::create_dir_all(&venv).unwrap();
    std::fs::create_dir_all(home.join("Desktop/project/venv/lib")).unwrap();
    for name in ["zen.macos-universal.dmg", "report.xlsx", "photo.jpeg", "demo.mp4", ".DS_Store"] {
        std::fs::write(downloads.join(name), "x").unwrap();
    }
    std::fs::write(venv.join("zenburn.py"), "x").unwrap();
    std::fs::write(home.join("Desktop/project/venv/lib/zen.py"), "x").unwrap();
    std::fs::write(home.join("Desktop/project/zen_app.py"), "x").unwrap();
    let db = db::Database::new(ctx.paths.data_dir.join("search/index.sqlite3"));
    // An index from an older build still holds a venv file; the rescan drops it.
    db.upsert(vec![providers::file_document_unchecked(&venv.join("zenburn.py"))], vec![])
        .await
        .unwrap();
    providers::scan(ctx.clone(), db.clone(), Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    let paths = db
        .call(|c| {
            let mut stmt = c
                .prepare("SELECT source_path FROM documents WHERE category='files' ORDER BY source_path")
                .unwrap();
            let rows: Vec<String> = stmt
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            Ok(json!(rows))
        })
        .await
        .unwrap();
    let names: Vec<String> = paths
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            std::path::Path::new(p.as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(
        names,
        ["zen_app.py", "demo.mp4", "photo.jpeg", "report.xlsx", "zen.macos-universal.dmg"],
        "{paths}"
    );
    let rows = db.search("zen".into(), false).await.unwrap();
    let titles: Vec<_> = rows.as_array().unwrap().iter().map(|r| &r["title"]).collect();
    assert!(titles.iter().any(|t| *t == "zen.macos-universal.dmg"), "{titles:?}");
    assert!(!titles.iter().any(|t| *t == "zenburn.py"));
}
#[test]
fn extension_descriptor_contract_and_surface_catalog() {
    let docs = providers::extension_documents(
        &[
            json!({"id":"ext-sample-main","extName":"sample","cmdName":"main","title":"Launch Sample","extensionTitle":"Sample Extension","description":"test","keywords":["keyword"],"commandArgumentDefinitions":[{"name":"query","required":true}]}),
        ],
        &json!({"commandAliases":{"extcmd:raycast.sample:main":"alias"}}),
    );
    assert_eq!(docs[0]["id"], "extcmd:raycast.sample:main");
    assert_eq!(
        docs[0]["action"]["commandArgumentDefinitions"][0]["name"],
        "query"
    );
    assert_eq!(docs[0]["subtitle"], "Sample Extension");
    // A command's own manifest subtitle (a usage hint) replaces the package name.
    let docs = providers::extension_documents(
        &[
            json!({"extName":"sample","cmdName":"main","title":"Launch Sample","extensionTitle":"Sample Extension","commandSubtitle":"⌘-click opens it in the wheel"}),
        ],
        &json!({}),
    );
    assert_eq!(docs[0]["subtitle"], "⌘-click opens it in the wheel");
    let docs = providers::extension_documents(
        &[json!({"extName":"sample","cmdName":"main","title":"Launch Sample"})],
        &json!({"disabledCommands":{"extcmd:raycast.sample:main":true}}),
    );
    assert!(docs.is_empty());
    let docs = providers::command_documents(&[]);
    assert!(docs.iter().any(|d| d["id"] == "command:check-for-updates"
        && d["tokens"].as_str().unwrap().contains("обновление")));
}

#[test]
fn real_catalog_offers_surface_routed_commands_and_hides_mac_scripts() {
    // The platform's actual catalog through the real indexer, not fabricated descriptors.
    let catalog = crate::system::native_command_descriptors();
    let catalog = catalog.as_array().unwrap();
    let docs = providers::command_documents(catalog);
    let indexed = |id: &str| docs.iter().any(|d| d["id"] == format!("native:{id}"));
    assert!(indexed("show-system-monitor"), "System Monitor is a native surface everywhere");
    for d in catalog.iter().filter(|d| d["macOnly"] == true) {
        let id = d["id"].as_str().unwrap();
        let routed = crate::native_command_surface(id).is_some();
        assert_eq!(indexed(id), cfg!(target_os = "macos") || routed, "{id}");
    }
}
#[test]
fn mac_only_native_commands_are_indexed_only_on_macos() {
    let docs = providers::command_documents(&[
        json!({"id":"restart-dock","title":"Restart Dock","macOnly":true}),
        json!({"id":"show-disk-usage","title":"Show Disk Usage","macOnly":false}),
    ]);
    let has = |id: &str| docs.iter().any(|d| d["id"] == format!("native:{id}"));
    assert!(has("show-disk-usage"));
    assert_eq!(has("restart-dock"), cfg!(target_os = "macos"));
}

#[tokio::test]
async fn startup_failure_can_retry_and_concurrent_starts_spawn_one_loop() {
    let directory = tempfile::tempdir().unwrap();
    let ctx = profile(directory.path());
    std::fs::create_dir_all(&ctx.paths.config_dir).unwrap();
    std::fs::write(ctx.config.path(), b"{invalid").unwrap();
    ctx.set_router(Arc::new(|c, _| {
        Box::pin(async move {
            match c.as_str() {
                "native-commands:list" | "core:extensions:commands" => Ok(json!([])),
                _ => Err(format!("unexpected {c}")),
            }
        })
    }))
    .unwrap();
    let core = LauncherCore::new(ctx.clone());
    assert!(core.start().await.is_err());
    assert!(!core.inner.started.load(Ordering::Acquire));
    assert!(core.inner.tasks.lock().unwrap().is_empty());
    std::fs::write(ctx.config.path(), b"{\"future\":42}").unwrap();
    let mut tasks = vec![];
    for _ in 0..8 {
        let c = core.clone();
        tasks.push(tokio::spawn(async move { c.start().await }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert!(core.inner.started.load(Ordering::Acquire));
    assert_eq!(core.inner.tasks.lock().unwrap().len(), 1);
    assert_eq!(ctx.config.read().unwrap()["future"], 42);
    core.shutdown().await.unwrap();
    core.shutdown().await.unwrap();
    assert!(core.start().await.is_err());
}
#[tokio::test]
async fn startup_database_failure_can_retry_after_directory_repair() {
    let directory = tempfile::tempdir().unwrap();
    let ctx = profile(directory.path());
    std::fs::write(&ctx.paths.data_dir, b"not a directory").unwrap();
    let core = LauncherCore::new(ctx.clone());
    assert!(core.start().await.is_err());
    assert!(!core.inner.started.load(Ordering::Acquire));
    std::fs::remove_file(&ctx.paths.data_dir).unwrap();
    std::fs::create_dir_all(&ctx.paths.data_dir).unwrap();
    core.start().await.unwrap();
    assert!(core.inner.started.load(Ordering::Acquire));
    core.shutdown().await.unwrap();
}

#[test]
fn path_completion_retains_values_ids_and_open_with_learning() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    let desktop = ctx.paths.home_dir.join("Desktop");
    std::fs::create_dir_all(&desktop).unwrap();
    let apps = json!([{"name":"Visual Studio Code","path":"/Applications/Visual Studio Code.app"},{"name":"TextEdit","path":"/System/Applications/TextEdit.app"}]);
    let apps = apps.as_array().unwrap();
    let docs = providers::app_documents(apps);
    assert_eq!(docs[0]["id"], "app:/Applications/Visual Studio Code.app");
    // A bare backtick is the launchpad: every installed app, not an empty grid.
    let all = providers::complete(&ctx, "`", apps).unwrap();
    assert_eq!(all.as_array().map(Vec::len), Some(2), "{all}");
    let grid = providers::complete(&ctx, "`vsc", apps).unwrap();
    assert_eq!(
        grid[0]["id"],
        "path-installed-app:/Applications/Visual Studio Code.app"
    );
    assert_eq!(grid[0]["value"], "/Applications/Visual Studio Code.app");
    assert_eq!(grid[0]["badge"], "Application");
    write_json_atomic(&ctx.paths.data_dir.join("open-with-usage.json"),&json!({"version":1,"keys":{format!("folder:{}",desktop.display()):{"TextEdit":{"count":5,"lastUsedAt":now_ms()}}},"aliases":{"editor":{"Visual Studio Code":{"count":2,"lastUsedAt":now_ms()}}}})).unwrap();
    let rows = providers::complete(&ctx, "/Desktop editor", apps).unwrap();
    assert_eq!(rows[0]["appName"], "Visual Studio Code");
    assert_eq!(
        rows[0]["id"],
        "path-app:recommended:/Applications/Visual Studio Code.app"
    );
    assert_eq!(rows[0]["value"], "/Desktop Visual Studio Code");
    assert_eq!(rows[0]["applicationAction"], "open-with");
    let rows = providers::complete(&ctx, "/Desktop ", apps).unwrap();
    assert_eq!(rows[0]["appName"], "TextEdit");
    assert_eq!(
        rows[1]["title"],
        if cfg!(windows) {
            "Open in File Explorer"
        } else {
            "Open in Finder"
        }
    );
}
#[test]
fn slash_path_completion_finds_directories_and_prefix_matches() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    let desktop = ctx.paths.home_dir.join("Desktop");
    let downloads = ctx.paths.home_dir.join("Downloads");
    let docs = ctx.paths.home_dir.join("Documents");
    std::fs::create_dir_all(&desktop).unwrap();
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::create_dir_all(&docs).unwrap();

    let root_rows = providers::complete(&ctx, "/", &[]).unwrap();
    let titles: Vec<_> = root_rows.as_array().unwrap().iter().map(|r| r["title"].as_str().unwrap()).collect();
    assert!(titles.contains(&"Desktop"));
    assert!(titles.contains(&"Downloads"));
    assert!(titles.contains(&"Documents"));

    let desk_rows = providers::complete(&ctx, "/Desk", &[]).unwrap();
    assert_eq!(desk_rows[0]["title"], "Desktop");
    assert_eq!(desk_rows[0]["kind"], "directory");
    assert_eq!(desk_rows[0]["value"], "/Desktop/");

    let apps = vec![
        json!({"name": "Cursor", "path": "/Applications/Cursor.app"}),
        json!({"name": "Visual Studio Code", "path": "/Applications/Visual Studio Code.app"}),
    ];
    // Directories open in the platform file manager (default_app).
    let file_manager = if cfg!(windows) { "Open in File Explorer" } else { "Open in Finder" };
    let open_with_rows = providers::complete(&ctx, "/Desktop ", &apps).unwrap();
    let app_titles: Vec<_> = open_with_rows.as_array().unwrap().iter().map(|r| r["title"].as_str().unwrap()).collect();
    assert!(app_titles.contains(&file_manager));
    assert!(app_titles.contains(&"Cursor"));
    assert!(app_titles.contains(&"Visual Studio Code"));

    let open_with_slash_rows = providers::complete(&ctx, "/Desktop/ ", &apps).unwrap();
    let slash_titles: Vec<_> = open_with_slash_rows.as_array().unwrap().iter().map(|r| r["title"].as_str().unwrap()).collect();
    assert!(slash_titles.contains(&file_manager));
    assert!(slash_titles.contains(&"Cursor"));
    assert!(slash_titles.contains(&"Visual Studio Code"));
}
#[test]
fn directory_visits_collapse_siblings_and_prefer_strong_concrete_branch() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let code = home.join("code");
    for child in ["aml", "tezbar", "site"] {
        std::fs::create_dir_all(code.join(child)).unwrap();
    }
    std::fs::create_dir_all(home.join("Documents")).unwrap();
    let visits = json!({code.join("aml").to_string_lossy():{"count":4,"lastVisitedAt":now_ms()},code.join("tezbar").to_string_lossy():{"count":7,"lastVisitedAt":now_ms()},code.join("site").to_string_lossy():{"count":2,"lastVisitedAt":now_ms()},home.join("Documents").to_string_lossy():{"count":5,"lastVisitedAt":now_ms()}});
    let ranked = providers::recommendations(&visits, &home);
    assert_eq!(ranked[0].0, code.to_string_lossy());
    assert_eq!(ranked.len(), 2);
    assert_eq!(text::intent("/command")["type"], "extension-command");
    assert_eq!(text::intent("open folder")["type"], "file");
    assert_eq!(text::intent("please explain?")["type"], "ai");
}
#[tokio::test]
async fn concurrent_usage_updates_and_failed_queries_preserve_statistics() {
    let dir = tempfile::tempdir().unwrap();
    let db = db::Database::new(dir.path().join("index.sqlite3"));
    let mut tasks = vec![];
    for _ in 0..4 {
        let db = db.clone();
        tasks.push(tokio::spawn(async move {
            for _ in 0..12 {
                db.record(
                    "app:test".into(),
                    json!({"query":"  TEST query  ","rank":2}),
                    true,
                )
                .await
                .unwrap();
            }
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    db.record("app:test".into(), json!({"query":"failed","rank":3}), false)
        .await
        .unwrap();
    let stats=db.call(|c|{let(f,s,total):(u64,u64,u64)=c.query_row("SELECT frequency,success_count,total_count FROM action_stats WHERE action_id='app:test'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();let failed:u64=c.query_row("SELECT count(*) FROM query_action_stats WHERE query='failed'",[],|r|r.get(0)).unwrap();let query:u64=c.query_row("SELECT frequency FROM query_action_stats WHERE query='test query'",[],|r|r.get(0)).unwrap();Ok(json!([f,s,total,failed,query]))}).await.unwrap();
    assert_eq!(stats, json!([49, 48, 49, 0, 48]));
    db.shutdown().await.unwrap();
}
#[tokio::test]
async fn storage_breakdown_uses_only_profile_and_skips_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    std::fs::create_dir_all(ctx.paths.data_dir.join("search/clipboard-images")).unwrap();
    std::fs::write(
        ctx.paths.data_dir.join("search/clipboard-images/image.png"),
        vec![0; 123],
    )
    .unwrap();
    std::fs::write(
        ctx.paths.data_dir.join("search/clipboard.json"),
        vec![0; 55],
    )
    .unwrap();
    #[cfg(unix)]
    {
        let external = dir.path().join("external.bin");
        std::fs::write(&external, vec![0; 2000]).unwrap();
        std::os::unix::fs::symlink(
            external,
            ctx.paths.data_dir.join("search/clipboard-images/link.bin"),
        )
        .unwrap();
    }
    let result = storage::breakdown(ctx).await.unwrap();
    assert_eq!(result["totalBytes"], 178);
    assert_eq!(result["items"][0]["bytes"], 123);
}

#[tokio::test]
async fn deep_search_merges_knowledge_metadata_and_content_without_duplicate_paths() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    let count = Arc::new(AtomicUsize::new(0));
    let captured = count.clone();
    ctx.set_router(Arc::new(move|channel,args|{let count=captured.clone();Box::pin(async move{if channel=="core:extensions:launcher-search"{assert_eq!(args[0]["text"],"invoice");return Ok(json!([]));}count.fetch_add(1,Ordering::SeqCst);assert_eq!(args[0],"invoice");match channel.as_str(){"core:knowledge:search-sources"=>{assert_eq!(args[1],16);Ok(json!([{"chunkId":"chunk","sourceId":"source","title":"Invoice","path":"/external/invoice.pdf","text":"Payment details","pageNumber":2,"score":0.9}]))},"core:knowledge:search-metadata"=>Ok(json!([{"path":"/external/invoice.pdf","title":"Invoice","score":1.},{"path":"/external/invoice-index.txt","title":"Invoice index","score":0.8}])),_=>Err(format!("unexpected {channel}"))}})})).unwrap();
    let core = LauncherCore::new(ctx);
    let rows = core.search("invoice").await.unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert!(!rows.as_array().unwrap().is_empty());
    let rows = core.search("!invoice").await.unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 2);
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert!(rows
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["id"] == "knowledge:chunk"));
    assert!(!rows
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["id"] == "file:/external/invoice.pdf"));
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn install_safety_denial_preview_and_audit_are_not_duplicated() {
    for (mode, accepted, dry, installs, records) in [
        ("denied", false, false, 0, 0),
        ("dry", true, true, 0, 0),
        ("allowed", true, false, 1, 1),
        ("failed", true, false, 1, 1),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = profile(dir.path());
        let calls = Arc::new(Mutex::new(Vec::<String>::new()));
        let capture = calls.clone();
        ctx.set_router(Arc::new(move |channel, args| {
            let capture = capture.clone();
            Box::pin(async move {
                capture.lock().unwrap().push(channel.clone());
                match channel.as_str() {
                    "core:safety:authorize" => {
                        assert_eq!(args[0], "extension.install");
                        assert_eq!(args[1]["extensionId"], "raycast.sample");
                        Ok(json!({"accepted":accepted,"dryRun":dry}))
                    }
                    "extension:install" => {
                        if mode == "failed" {
                            Err("install failed".into())
                        } else {
                            Ok(json!({"id":"raycast.sample"}))
                        }
                    }
                    "core:safety:record" => {
                        assert_eq!(args[0], "extension.install");
                        assert_eq!(args[2]["ok"], mode != "failed");
                        Ok(Value::Null)
                    }
                    _ => Err(format!("Unexpected safety route {channel}")),
                }
            })
        }))
        .unwrap();
        let core = LauncherCore::new(ctx);
        let result = core
            .dispatch(
                "search:execute",
                &[json!({"type":"install-extension","extensionId":"raycast.sample"})],
            )
            .await
            .unwrap();
        assert_eq!(result["ok"], accepted && mode != "failed");
        let calls = calls.lock().unwrap().clone();
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.as_str() == "core:safety:authorize")
                .count(),
            1
        );
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.as_str() == "extension:install")
                .count(),
            installs
        );
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.as_str() == "core:safety:record")
                .count(),
            records
        );
        core.shutdown().await.unwrap();
    }
}

#[test]
fn windows_apps_folder_preserves_launch_targets_and_classic_shortcut_priority() {
    let mut apps = vec![json!({"name":"Classic","path":"C:\\Start Menu\\Classic.lnk"})];
    providers::merge_windows_start_apps(&mut apps,r#"[{"Name":"classic","AppID":"duplicate"},{"Name":" Calculator ","AppID":" Microsoft.Calculator!App "},{"Name":"","AppID":"invalid"}]"#).unwrap();
    assert_eq!(apps.len(), 2);
    assert_eq!(apps[0]["path"], "C:\\Start Menu\\Classic.lnk");
    assert_eq!(
        apps[1]["path"],
        "shell:AppsFolder\\Microsoft.Calculator!App"
    );
    assert_eq!(apps[1]["windowsAppId"], "Microsoft.Calculator!App");
    let docs = providers::app_documents(&apps);
    assert_eq!(
        docs[1]["id"],
        "app:shell:AppsFolder\\Microsoft.Calculator!App"
    );
}
#[cfg(target_os = "macos")]
#[tokio::test]
async fn bundle_id_reads_temporary_plist_without_enumerating_installed_apps() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Sample.app");
    std::fs::create_dir_all(app.join("Contents")).unwrap();
    let plist = app.join("Contents/Info.plist");
    std::fs::write(&plist,r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.example.Sample</string></dict></plist>"#).unwrap();
    assert_eq!(
        providers::bundle_id(app.to_str().unwrap()).await,
        "com.example.Sample"
    );
    providers::output(
        "/usr/bin/plutil",
        &["-convert", "binary1", plist.to_str().unwrap()],
        2,
    )
    .await
    .unwrap();
    assert_eq!(
        providers::bundle_id(app.to_str().unwrap()).await,
        "com.example.Sample"
    );
    assert!(
        providers::bundle_id(dir.path().join("Missing.app").to_str().unwrap())
            .await
            .is_null()
    );
}

#[tokio::test]
async fn hotkeys_persist_registered_accelerator_and_rollback_on_write_failure() {
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(crate::host::TestHost { allow_interaction: true, ..Default::default() });
    let ctx = CoreContext::new(profile(dir.path()).paths, Some(host.clone()));
    let old = "extcmd:raycast.emoji:search";
    let other = "extcmd:com.tezbar.emoji:search";
    let target = "extcmd:com.tezbar.native.emoji:search";
    ctx.config.patch(&json!({"commandHotkeys":{old:"Alt+E",other:"Alt+G"},
        "identityMigrationHotkeyBackup:com.tezbar.native.emoji":false,"future":42})).unwrap();
    let core = crate::NativeCore::new(ctx.clone()).unwrap();
    core.platform.initialize_shortcuts().unwrap();
    let update = |id: &str, key: &str| {
        let core = core.clone();
        let args = [json!(id), json!(key)];
        async move { core.launcher.handle("update-command-hotkey", &args).await.unwrap() }
    };
    assert_eq!(update("cmd", "Ctrl+K").await.unwrap()["accelerator"], "Control+K");
    let before = ctx.config.read().unwrap();
    assert_eq!(before["commandHotkeys"]["cmd"], "Control+K");
    assert!(update(target, "Alt+N").await.unwrap_err().contains("invalid hotkey rollback map"));
    let saved = CoreContext::new(ctx.paths.clone(), None).config.read().unwrap();
    assert_eq!(saved, before);
    for (key, owner) in [("Alt+E", Some(old)), ("Alt+G", Some(other)), ("Alt+N", None)] {
        let binding = ctx.host.shortcuts().parse(key).unwrap();
        assert_eq!(core.platform.command_for_shortcut(binding.id()).as_deref(), owner);
    }
    let calls = host.calls.lock().unwrap();
    for key in ["Alt+E", "Alt+G"] {
        let release = calls.iter().position(|c| c == &format!("unregister:{key}")).unwrap();
        assert!(calls[release+1..].contains(&format!("register:{key}")));
    }
    assert!(calls.contains(&"unregister:Alt+N".to_owned()));
}

#[tokio::test]
async fn cancelling_shortcut_ipc_still_persists_the_registered_binding() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = CoreContext::new(profile(dir.path()).paths, Some(Arc::new(crate::host::TestHost { allow_interaction:true, ..Default::default() })));
    let platform = crate::platform::PlatformCore::new(ctx.clone());
    let (started, ready) = tokio::sync::oneshot::channel();
    let (release, released) = tokio::sync::oneshot::channel();
    let handoff = Arc::new(Mutex::new(Some((started, released))));
    ctx.set_router(Arc::new(move |channel, args| {
        assert_eq!(channel, "core:shortcut:update-command");
        let platform = platform.clone();
        let (started, released) = handoff.lock().unwrap().take().unwrap();
        Box::pin(async move {
            started.send(()).unwrap();
            released.await.unwrap();
            platform.handle(&channel, &args).await.unwrap()
        })
    }))
    .unwrap();
    let core = LauncherCore::new(ctx.clone());
    let request_core = core.clone();
    let request = tokio::spawn(async move {
        request_core
            .dispatch(
                "update-command-hotkey",
                &[json!("cmd"), json!("Ctrl+K")],
            )
            .await
    });
    ready.await.unwrap();
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    release.send(()).unwrap();
    // The transaction already holds this lock while the OS registration waits.
    // Its release establishes completion without relying on a sleep or polling.
    let _committed = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        core.inner.shortcuts.lock(),
    )
    .await
    .unwrap();
    assert_eq!(
        ctx.config.read().unwrap()["commandHotkeys"]["cmd"],
        "Control+K"
    );
    core.shutdown().await.unwrap();
}

// port_search_returns_cached_rows_during_slow_or_failed_refresh moved to the
// standalone extension launcher cache tests with its injected system seam.

#[tokio::test]
async fn extension_command_recommendations_are_declarative_and_keep_ids() {
    let dir = tempfile::tempdir().unwrap();
    let core = LauncherCore::new(profile(dir.path()));
    let commands = vec![
        json!({"extensionId":"com.tezbar.native.fixture","cmdName":"first","title":"First","extensionTitle":"Fixture","launcher":{"id":"extcmd:raycast.fixture:first","recommendation":760}}),
        json!({"extensionId":"com.tezbar.native.fixture","cmdName":"second","title":"Second","extensionTitle":"Fixture","launcher":{"recommendation":0}}),
    ];
    let docs = providers::extension_documents(&commands, &json!({}));
    assert_eq!(docs[0]["id"], "extcmd:raycast.fixture:first");
    assert_eq!(
        docs[0]["action"]["extensionId"],
        "com.tezbar.native.fixture"
    );
    core.inner
        .db
        .upsert(docs, vec!["extensions".into()])
        .await
        .unwrap();
    let rows = core.inner.db.search(String::new(), false).await.unwrap();
    let rows = rows.as_array().unwrap();
    let first = rows
        .iter()
        .find(|r| r["id"] == "extcmd:raycast.fixture:first")
        .unwrap();
    let second = rows
        .iter()
        .find(|r| r["id"] == "extcmd:com.tezbar.native.fixture:second")
        .unwrap();
    assert_eq!(
        first["score"].as_f64().unwrap() - second["score"].as_f64().unwrap(),
        760.
    );
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn contribution_command_row_replaces_the_same_indexed_id_by_score() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    ctx.set_router(Arc::new(|channel,_|Box::pin(async move {
        assert_eq!(channel,"core:extensions:launcher-search");
        Ok(json!([{"id":"fixture:lookup","title":"Lookup","subtitle":"Fixture","category":"extensions","score":20000,"action":{"type":"run-extension-command","extensionId":"com.tezbar.native.fixture","commandName":"lookup","title":"Lookup","argumentValues":{}}}]))
    }))).unwrap();
    let core = LauncherCore::new(ctx);
    core.inner.db.upsert(vec![stores::document("fixture:lookup","extensions","Lookup","Fixture","lookup",json!({"type":"run-extension-command","extensionId":"com.tezbar.native.fixture","commandName":"lookup","title":"Lookup"}),1)],vec![]).await.unwrap();
    let rows = core.search("lookup").await.unwrap();
    let matched: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["id"] == "fixture:lookup")
        .collect();
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0]["score"], 20000);
    core.shutdown().await.unwrap();
}
#[tokio::test]
async fn global_search_finds_vault_items_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    std::fs::create_dir_all(&ctx.paths.data_dir).unwrap();
    write_json_atomic(
        &ctx.paths.data_dir.join("vault.enc"),
        &json!({"version":2,"nonce":"00","ciphertext":"opaque","updatedAt":5,
                "index":[{"id":"srv","name":"Основной сервер","kind":"server","updatedAt":5}]}),
    )
    .unwrap();
    let core = LauncherCore::new(ctx.clone());
    core.local_refresh().await.unwrap();
    let rows = core.search("основной сервер").await.unwrap();
    assert_eq!(rows[0]["id"], "vault:srv");
    assert_eq!(rows[0]["category"], "vault");
    assert_eq!(rows[0]["action"]["type"], "open-vault-item");
    core.shutdown().await.unwrap();
}
#[tokio::test]
async fn names_typed_by_ear_in_cyrillic_find_latin_vault_items() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    std::fs::create_dir_all(&ctx.paths.data_dir).unwrap();
    write_json_atomic(
        &ctx.paths.data_dir.join("vault.enc"),
        &json!({"version":2,"nonce":"00","ciphertext":"opaque","updatedAt":5,
                "index":[{"id":"cf","name":"CloudFlare API Key","kind":"api-key","updatedAt":5}]}),
    )
    .unwrap();
    let core = LauncherCore::new(ctx.clone());
    core.local_refresh().await.unwrap();
    let rows = core.search("клауд").await.unwrap();
    assert!(rows.as_array().unwrap().iter().any(|r| r["id"] == "vault:cf"));
    core.shutdown().await.unwrap();
}
#[tokio::test]
async fn latin_query_finds_cyrillic_vault_title_above_path_only_files() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = profile(dir.path());
    std::fs::create_dir_all(&ctx.paths.data_dir).unwrap();
    write_json_atomic(
        &ctx.paths.data_dir.join("vault.enc"),
        &json!({"version":2,"nonce":"00","ciphertext":"opaque","updatedAt":5,
                "index":[{"id":"srv","name":"Сервак Алихан Дроны","kind":"note","updatedAt":5}]}),
    )
    .unwrap();
    let core = LauncherCore::new(ctx.clone());
    core.local_refresh().await.unwrap();
    // Fresh files whose path, not name, holds both query words.
    let now = now_ms();
    let files = (0..40)
        .map(|n| {
            let path = format!("/Users/me/code/Alikhan/idfl-platform/server/data/file-{n}.json");
            stores::document(&format!("file:{n}"), "files", &format!("file-{n}.json"), &path, &path, json!({"type":"open-file","path":path}), now)
        })
        .collect();
    core.inner.db.upsert(files, vec![]).await.unwrap();
    for query in ["alikhan server", "alikhan", "alixan", "server alikhan"] {
        let rows = core.search(query).await.unwrap();
        let position = rows.as_array().unwrap().iter().position(|r| r["id"] == "vault:srv");
        assert_eq!(position, Some(0), "{query}: {:#}", &rows[0]);
    }
    core.shutdown().await.unwrap();
}
