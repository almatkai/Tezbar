//! In-process alarm audio for native timers: system sounds only, one ringing loop at a time.
//! macOS plays `/System/Library/Sounds` through `afplay`; Windows uses `PlaySound` on
//! `%WINDIR%\Media`. A sound id is a file stem from the fixed list below, never a path.
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Hard stop even if the core never asks: the core's own limit is shorter.
const MAX_RING: Duration = Duration::from_secs(15 * 60);

#[cfg(target_os = "macos")]
const SOUNDS: &[(&str, &str)] = &[
    ("Glass", "Glass"),
    ("Submarine", "Submarine"),
    ("Hero", "Hero"),
    ("Funk", "Funk"),
    ("Ping", "Ping"),
    ("Purr", "Purr"),
    ("Sosumi", "Sosumi"),
    ("Blow", "Blow"),
    ("Bottle", "Bottle"),
    ("Frog", "Frog"),
    ("Morse", "Morse"),
    ("Pop", "Pop"),
    ("Tink", "Tink"),
    ("Basso", "Basso"),
];
#[cfg(target_os = "windows")]
const SOUNDS: &[(&str, &str)] = &[
    ("Alarm01", "Alarm 1"),
    ("Alarm02", "Alarm 2"),
    ("Alarm03", "Alarm 3"),
    ("Alarm04", "Alarm 4"),
    ("Alarm05", "Alarm 5"),
    ("Alarm06", "Alarm 6"),
    ("Alarm07", "Alarm 7"),
    ("Alarm08", "Alarm 8"),
    ("Alarm09", "Alarm 9"),
    ("Alarm10", "Alarm 10"),
    ("Ring01", "Ring 1"),
    ("Ring02", "Ring 2"),
    ("Ring03", "Ring 3"),
    ("Ring04", "Ring 4"),
    ("Ring05", "Ring 5"),
    ("Ring06", "Ring 6"),
    ("Ring07", "Ring 7"),
    ("Ring08", "Ring 8"),
    ("Ring09", "Ring 9"),
    ("Ring10", "Ring 10"),
    ("chimes", "Chimes"),
    ("tada", "Tada"),
];
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const SOUNDS: &[(&str, &str)] = &[];

fn path(id: &str) -> Option<PathBuf> {
    SOUNDS.iter().find(|(known, _)| *known == id)?;
    #[cfg(target_os = "macos")]
    let path = PathBuf::from("/System/Library/Sounds").join(format!("{id}.aiff"));
    #[cfg(target_os = "windows")]
    let path = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()))
        .join("Media")
        .join(format!("{id}.wav"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let path = PathBuf::from(id);
    path.is_file().then_some(path)
}

/// Sounds present on this machine, as `(id, title)`, default first.
pub fn sounds() -> Vec<(&'static str, &'static str)> {
    SOUNDS
        .iter()
        .copied()
        .filter(|(id, _)| path(id).is_some())
        .collect()
}

/// The sound used when none was chosen.
pub fn default_sound() -> Option<&'static str> {
    sounds().first().map(|(id, _)| *id)
}

fn resolve(sound: Option<&str>) -> Result<PathBuf, String> {
    sound
        .and_then(path)
        .or_else(|| default_sound().and_then(path))
        .ok_or_else(|| "No alarm sound is available on this system".to_string())
}

/// Each ring or stop bumps the generation; a player whose generation is stale exits.
static RING: AtomicU64 = AtomicU64::new(0);

/// Loop `sound` until [`stop`], replacing any current ring.
pub fn ring(sound: Option<&str>) -> Result<(), String> {
    let path = resolve(sound)?;
    let generation = RING.fetch_add(1, Ordering::AcqRel) + 1;
    platform::ring(path, generation)
}

/// Play `sound` once. Never interrupts a ringing alarm.
pub fn chime(sound: Option<&str>) -> Result<(), String> {
    let path = resolve(sound)?;
    platform::chime(path)
}

pub fn stop() {
    RING.fetch_add(1, Ordering::AcqRel);
    platform::stop();
}

fn current(generation: u64) -> bool {
    RING.load(Ordering::Acquire) == generation
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    fn play(path: &std::path::Path, alive: &dyn Fn() -> bool) -> bool {
        let Ok(mut child) = Command::new("/usr/bin/afplay")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        loop {
            if !alive() {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
            match child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) => std::thread::sleep(Duration::from_millis(30)),
                Err(_) => return false,
            }
        }
    }

    pub fn ring(path: PathBuf, generation: u64) -> Result<(), String> {
        std::thread::Builder::new()
            .name("tezbar-alarm".into())
            .spawn(move || {
                let deadline = Instant::now() + MAX_RING;
                let alive = || current(generation) && Instant::now() < deadline;
                while alive() {
                    if !play(&path, &alive) {
                        break;
                    }
                    // Short system sounds read as an alarm with a steady beat between them.
                    for _ in 0..8 {
                        if !alive() {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn chime(path: PathBuf) -> Result<(), String> {
        std::thread::Builder::new()
            .name("tezbar-chime".into())
            .spawn(move || {
                play(&path, &|| true);
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn stop() {}
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::AtomicBool;

    const SND_ASYNC: u32 = 0x0001;
    const SND_NODEFAULT: u32 = 0x0002;
    const SND_LOOP: u32 = 0x0008;
    const SND_FILENAME: u32 = 0x0002_0000;
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn PlaySoundW(sound: *const u16, module: *mut core::ffi::c_void, flags: u32) -> i32;
    }
    /// PlaySound has a single channel per process: a chime would cut a ringing alarm.
    static RINGING: AtomicBool = AtomicBool::new(false);

    fn play(path: &std::path::Path, flags: u32) -> Result<(), String> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is a NUL-terminated path that outlives the call; SND_FILENAME
        // with SND_ASYNC copies what it needs before returning.
        if unsafe { PlaySoundW(wide.as_ptr(), std::ptr::null_mut(), flags) } == 0 {
            Err("Windows could not play the alarm sound".into())
        } else {
            Ok(())
        }
    }

    pub fn ring(path: PathBuf, generation: u64) -> Result<(), String> {
        play(&path, SND_FILENAME | SND_ASYNC | SND_NODEFAULT | SND_LOOP)?;
        RINGING.store(true, Ordering::Release);
        std::thread::Builder::new()
            .name("tezbar-alarm-limit".into())
            .spawn(move || {
                std::thread::sleep(MAX_RING);
                if current(generation) {
                    super::stop();
                }
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn chime(path: PathBuf) -> Result<(), String> {
        if RINGING.load(Ordering::Acquire) {
            return Ok(());
        }
        play(&path, SND_FILENAME | SND_ASYNC | SND_NODEFAULT)
    }

    pub fn stop() {
        RINGING.store(false, Ordering::Release);
        // SAFETY: a null sound stops whatever this process is playing.
        unsafe {
            PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;
    pub fn ring(_path: PathBuf, _generation: u64) -> Result<(), String> {
        Err("Alarm sounds are unavailable on this platform".into())
    }
    pub fn chime(_path: PathBuf) -> Result<(), String> {
        Err("Alarm sounds are unavailable on this platform".into())
    }
    pub fn stop() {}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sound_ids_are_a_closed_list_never_paths() {
        assert!(path("../../etc/passwd").is_none());
        assert!(path("").is_none());
        for (id, title) in SOUNDS {
            assert!(!title.is_empty());
            assert!(id.chars().all(|c| c.is_ascii_alphanumeric()));
        }
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn this_system_has_a_default_alarm_sound() {
        let default = default_sound().expect("system sounds");
        assert!(resolve(None).unwrap().ends_with(
            if cfg!(target_os = "macos") {
                format!("{default}.aiff")
            } else {
                format!("{default}.wav")
            }
        ));
        assert_eq!(resolve(Some("missing")).unwrap(), resolve(None).unwrap());
    }
}
