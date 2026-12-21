//! Suggestions from the Finder / File Explorer selection: when the launcher opens
//! over a file manager with an archive selected, the Archives extension's
//! commands for it are shown first.
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tezbar_ui_model::launcher::{Action, Row};

pub(super) const ARCHIVES: &str = "com.tezbar.native.archives";
/// Ids of suggested rows; they are never cached as the home list.
pub(super) const ROW_PREFIX: &str = "context:archives:";
/// The extension's command rows are found with this launcher query.
pub(super) const COMMAND_QUERY: &str = "Archive";

fn command<'a>(rows: &'a [Row], name: &str) -> Option<&'a Row> {
    rows.iter().find(|row| {
        matches!(&row.action, Action::RunExtensionCommand { extension_id, command_name, .. }
            if extension_id == ARCHIVES && command_name == name)
    })
}

/// Whether the launcher knows the extension's Browse Archive command.
pub(super) fn installed(commands: &[Row]) -> bool {
    command(commands, "browse-archive").is_some()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn suggested(base: &Row, kind: &str, title: String, arguments: Value) -> Row {
    let mut row = base.clone();
    row.id = format!("{ROW_PREFIX}{kind}");
    row.title = title;
    row.subtitle = format!(
        "Archives · selected in {}",
        if cfg!(target_os = "macos") { "Finder" } else { "File Explorer" }
    );
    row.ephemeral = true;
    if let Action::RunExtensionCommand { extra, .. } = &mut row.action {
        extra.insert("argumentValues".into(), arguments);
    }
    row
}

/// The id usage is recorded under: a suggested row counts as its extension command.
pub(super) fn usage_id(row: &Row) -> String {
    match &row.action {
        Action::RunExtensionCommand { extension_id, command_name, .. } if row.id.starts_with(ROW_PREFIX) => {
            format!("extcmd:{extension_id}:{command_name}")
        }
        _ => row.id.clone(),
    }
}

/// Rows to put first, built from the installed extension's own command rows
/// (`commands`, a launcher search result). Empty when it is not installed.
pub(super) fn archive_rows(commands: &[Row], archives: &[PathBuf]) -> Vec<Row> {
    let Some(browse) = command(commands, "browse-archive") else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    match archives {
        [] => return rows,
        [one] => {
            let name = file_name(one);
            rows.push(suggested(
                browse,
                "browse",
                format!("Browse “{name}”"),
                json!({"path": one.to_string_lossy()}),
            ));
            if let Some(extract) = command(commands, "extract-selection") {
                rows.push(suggested(extract, "extract", format!("Extract “{name}” Here"), json!({})));
            }
        }
        many => {
            rows.push(suggested(
                browse,
                "browse",
                format!("Browse {} Selected Archives", many.len()),
                json!({}),
            ));
            if let Some(extract) = command(commands, "extract-selection") {
                rows.push(suggested(
                    extract,
                    "extract",
                    format!("Extract {} Selected Archives", many.len()),
                    json!({}),
                ));
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn command_row(name: &str) -> Row {
        let mut row = Row::command(name, name);
        row.action = Action::RunExtensionCommand {
            extension_id: ARCHIVES.into(),
            command_name: name.into(),
            extra: HashMap::new(),
        };
        row
    }

    #[test]
    fn one_selected_archive_suggests_browse_with_its_path_then_extract() {
        let commands = [command_row("extract-selection"), command_row("browse-archive")];
        let rows = archive_rows(&commands, &[PathBuf::from("/tmp/photos.zip")]);
        assert_eq!(
            rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            ["Browse “photos.zip”", "Extract “photos.zip” Here"]
        );
        assert!(rows.iter().all(|r| r.ephemeral && r.id.starts_with(ROW_PREFIX)));
        let Action::RunExtensionCommand { extra, command_name, .. } = &rows[0].action else {
            panic!("extension command")
        };
        assert_eq!(command_name, "browse-archive");
        assert_eq!(usage_id(&rows[0]), format!("extcmd:{ARCHIVES}:browse-archive"));
        assert_eq!(usage_id(&commands[0]), commands[0].id);
        assert_eq!(extra["argumentValues"]["path"], "/tmp/photos.zip");
    }

    #[test]
    fn nothing_is_suggested_without_the_extension_or_a_selection() {
        assert!(!installed(&[Row::command("browse-archive", "Browse Archive")]));
        assert!(installed(&[command_row("browse-archive")]));
        assert!(archive_rows(&[], &[PathBuf::from("a.rar")]).is_empty());
        assert!(archive_rows(&[command_row("browse-archive")], &[]).is_empty());
        let many = archive_rows(&[command_row("browse-archive")], &[PathBuf::from("a.rar"), PathBuf::from("b.7z")]);
        assert_eq!(many[0].title, "Browse 2 Selected Archives");
        assert_eq!(many.len(), 1);
    }
}
