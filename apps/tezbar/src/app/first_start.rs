//! Tells the first start of a version from all the others. The app starts out of sight, as it
//! should when the computer comes up. After an update that would look as if it never came back.
use std::path::Path;

const FILE: &str = "last-version";

/// Whether `version` starts here for the first time. Asking counts as that start.
pub(super) fn first_start(data: &Path, version: &str) -> bool {
    let path = data.join(FILE);
    let before = std::fs::read_to_string(&path).unwrap_or_default();
    // Where nothing can be kept the window would come up on every start.
    before.trim() != version && std::fs::write(&path, version).is_ok()
}
/// The app is about to be started anew for the user. Whichever version comes back shows itself,
/// also the old one after an update that failed.
pub(super) fn expect_window(data: &Path) {
    let _ = std::fs::remove_file(data.join(FILE));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_first_start_of_a_version_shows_the_window() {
        let data = tempfile::tempdir().unwrap();
        // Versions before this one left no mark: the update from them counts as well.
        assert!(first_start(data.path(), "1.0.0-beta.1"));
        assert!(!first_start(data.path(), "1.0.0-beta.1"));
        assert!(first_start(data.path(), "1.0.0-beta.2"));
        assert!(!first_start(data.path(), "1.0.0-beta.2"));
        // The update did not work out and the same version is back.
        expect_window(data.path());
        assert!(first_start(data.path(), "1.0.0-beta.2"));
        assert!(!first_start(data.path(), "1.0.0-beta.2"));
    }
    #[test]
    fn a_folder_that_keeps_nothing_does_not_bring_the_window_up_each_time() {
        let data = tempfile::tempdir().unwrap();
        assert!(!first_start(&data.path().join("missing"), "1.0.0"));
        expect_window(&data.path().join("missing"));
    }
}
