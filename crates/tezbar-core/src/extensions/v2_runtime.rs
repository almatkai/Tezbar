//! Metadata-only compatibility names. Execution still requires a verified installed package.
use super::own_catalog::Derived;
use std::{collections::HashMap, sync::Arc};

fn aliases() -> Arc<HashMap<String, Option<String>>> {
    static ALIASES: Derived<HashMap<String, Option<String>>> = Derived::new();
    ALIASES.get(|lists| {
        let source = &lists.native;
        let mut aliases = HashMap::new();
        let mut insert = |id: String, slug: &str| {
            aliases
                .entry(id)
                .and_modify(|owner: &mut Option<String>| {
                    if owner.as_deref() != Some(slug) {
                        *owner = None;
                    }
                })
                .or_insert_with(|| Some(slug.to_owned()));
        };
        for manifest in source {
            let Some(slug) = manifest["slug"].as_str() else {
                continue;
            };
            for id in [
                slug.to_owned(),
                canonical_id(slug),
                format!("raycast.{slug}"),
                format!("com.tezbar.{slug}"),
            ] {
                insert(id, slug);
            }
            for id in manifest["replaces"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
            {
                insert(id.to_owned(), slug);
            }
        }
        // Loved identities can differ from their native slug. Keep this mapping
        // outside release manifests so pinned historical ZIP metadata stays exact.
        for row in &lists.loved {
            let Some(owner) = row["nativePort"]["id"].as_str() else {
                continue;
            };
            let Some(manifest) = source.iter().find(|m| m["id"] == owner) else {
                continue;
            };
            if let (Some(id), Some(slug)) = (row["id"].as_str(), manifest["slug"].as_str()) {
                insert(id.to_owned(), slug);
            }
        }
        aliases
    })
}
pub(super) fn slug(id: &str) -> Option<String> {
    aliases().get(id).cloned().flatten()
}
pub(super) fn compatible_ids(slug: &str) -> Vec<String> {
    aliases()
        .iter()
        .filter(|(_, owner)| owner.as_deref() == Some(slug))
        .map(|(id, _)| id.clone())
        .collect()
}
pub(super) fn canonical_id(slug: &str) -> String {
    format!("com.tezbar.native.{slug}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn declared_loved_alias_is_exact_and_preserves_release_identity() {
        assert_eq!(slug("raycast.tezbar-color-picker"), Some("color-picker".into()));
        assert_eq!(slug("com.tezbar.color-picker"), Some("color-picker".into()));
        assert_eq!(slug("raycast.color-picker"), Some("color-picker".into()));
        for bad in [
            "Raycast.tezbar-color-picker",
            "evil.raycast.tezbar-color-picker",
            "raycast.tezbar-color-picker-extra",
            " raycast.tezbar-color-picker",
        ] {
            assert_eq!(slug(bad), None);
        }
        let source = super::super::v2_catalog::source();
        let color = source.iter().find(|m| m["slug"] == "color-picker").unwrap();
        assert_eq!(color["version"], "1.0.3");
        assert_eq!(
            color["artifacts"]["x86_64-pc-windows-msvc"]["sha256"],
            "988c0298941bd39a89ecb7b3a0e860dda943e5fe3c678f0ebd8b81f4c4e386fd"
        );
        // The launcher hint and the window capability ⌘-click relies on.
        assert!(color["commands"].as_array().unwrap().iter().any(|c| c["name"] == "pick-color"
            && c["subtitle"].as_str().is_some_and(|s| s.contains("Color Wheel"))));
        assert!(color["capabilities"].as_array().unwrap().iter().any(|c| c == "window"));
        assert!(!color["replaces"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "raycast.tezbar-color-picker"));
    }
}
