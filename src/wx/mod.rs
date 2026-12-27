//! The accessible interface (`--features wx-ui`), in place of the original one in `ui`:
//! native controls in tabs of plain lists, for browsing and playing with a screen reader.
//! Everything under it (`backend`, `audio`, `stream`, `ytm`…) is the original's, as it is.
//!
//! It shares the original's data folder and sign-in, so only one of the two runs at a time
//! (see `alone`). It reads the original's settings (`app.ron`) and never writes them: its
//! own are in `accessible.json`.

mod about;
#[cfg(target_os = "linux")]
mod gtk;
mod keys;
mod links;
mod lyrics;
mod player;
mod playlists;
mod rows;
mod scrobble;
mod settings;
mod titles;
mod updates;
mod window;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::backend::Backend;

/// The original interface's saved settings, all of them strings.
struct Original(HashMap<String, String>);

impl Original {
    fn load(dir: &Path) -> Self {
        let text = std::fs::read_to_string(dir.join("app.ron")).unwrap_or_default();
        Self(ron::from_str(&text).unwrap_or_default())
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    fn on(&self, key: &str, default: bool) -> bool {
        self.get(key).map_or(default, |v| v == "1")
    }
}

/// This interface's own settings.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Settings {
    volume: Option<f32>,
    announce: bool,
    shuffle: bool,
    repeat: player::Repeat,
    /// The Settings dialog's, once it's been used.
    chosen: Option<settings::Choices>,
    /// When to look for updates by itself again, in Unix seconds.
    updates_after: u64,
    keys: keys::Keys,
}

impl Default for Settings {
    fn default() -> Self {
        Self { volume: None, announce: true, shuffle: false, repeat: player::Repeat::Off, chosen: None, updates_after: 0, keys: keys::Keys::default() }
    }
}

impl Settings {
    fn choices(&self, original: &Original) -> settings::Choices {
        self.chosen.clone().unwrap_or_else(|| settings::Choices::of(original))
    }

    fn file(dir: &Path) -> PathBuf {
        dir.join("accessible.json")
    }

    fn load(dir: &Path) -> Self {
        std::fs::read(Self::file(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self, dir: &Path) {
        let saved = serde_json::to_vec_pretty(self).map_err(std::io::Error::from).and_then(|b| std::fs::write(Self::file(dir), b));
        if let Err(e) = saved {
            log::warn!("settings not saved: {e}");
        }
    }
}

/// Whether this is the only copy running. Two copies refreshing one Google session apart
/// leave one of them with old cookies, which Google takes for stolen ones and signs out
/// (see `deeplink::forward_show`). An earlier copy of this one comes to the front; for the
/// original, which has to be closed first, this says so.
fn alone(language: Option<&str>) -> bool {
    let own_running = own_copy_running();
    // A link this was started with is for the copy that's running.
    if own_running && let Some((_, link)) = crate::deeplink::from_args() {
        crate::deeplink::forward_to_running(&link);
    }
    if !crate::deeplink::forward_show() {
        return true;
    }
    if !own_running {
        crate::i18n::init(language);
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title(format!("{} - {}", crate::tr!("wx-title-other-running"), crate::tr!("wx-app-name")))
            .set_description(crate::tr!("wx-other-running"))
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }
    false
}

/// Whether another copy of this interface is running. The name or file it goes by is held
/// until this process ends.
#[cfg(windows)]
fn own_copy_running() -> bool {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    // SAFETY: a constant name; the handle is left open on purpose, for as long as this runs.
    unsafe { CreateMutexW(None, false, windows::core::w!("Local\\ytm-rs-accessible")).is_ok() && GetLastError() == ERROR_ALREADY_EXISTS }
}

#[cfg(not(windows))]
fn own_copy_running() -> bool {
    let dir = crate::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let Ok(lock) = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(dir.join("accessible.lock")) else { return false };
    let running = matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock));
    // Left open on purpose: the lock goes with the process, even one that crashes.
    std::mem::forget(lock);
    running
}

/// Background threads call this when there's something new for the window.
fn wake() {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if !ASKED.swap(true, Ordering::AcqRel) {
        wxdragon::call_after(Box::new(|| {
            ASKED.store(false, Ordering::Release);
            window::pump();
        }));
    }
    wxdragon::wake_up_idle();
}

/// Runs the app until its window closes.
pub fn run() {
    let dir = crate::data_dir();
    let original = Original::load(&dir);
    let language = original.get("language").filter(|l| !l.is_empty());
    if !alone(language) {
        return;
    }
    if let Some((link, _)) = crate::deeplink::from_args() {
        crate::deeplink::push(link);
    }
    crate::init_logging();
    crate::i18n::init(language);
    titles::init();
    crate::trim::watch();
    crate::stream::init_dev_hooks();
    crate::dns::init(&dir);
    crate::proxy::init(&dir);
    crate::deeplink::listen(wake);
    let settings = Settings::load(&dir);
    let started = wxdragon::main(move |_| match core(&dir, &original, &settings) {
        Ok(core) => {
            window::open(core, original, settings);
            // For the link it was started with.
            wake();
        }
        Err(e) => {
            log::error!("failed to start: {e:#}");
            crate::show_startup_error(&format!("{e:#}"), false);
        }
    });
    if let Err(e) = started {
        log::error!("failed to start: {e}");
        crate::show_startup_error(&e.to_string(), false);
    }
}

/// The gain for a volume. Squared, for even steps to sound even: the original cubes it, which
/// leaves the lowest third too quiet to hear.
fn volume_gain(volume: f32) -> f32 {
    volume.clamp(0.0, 1.0).powi(2)
}

/// The volume `gain` is for.
fn volume_of(gain: f32) -> f32 {
    gain.sqrt()
}

/// The parts under the interface, and what they say back.
struct Core {
    backend: Backend,
    audio: crate::audio::AudioHandle,
    responses: crossbeam_channel::Receiver<crate::backend::Resp>,
    events: crossbeam_channel::Receiver<crate::audio::AudioEvent>,
}

/// Starts them, set up as the original's settings have them.
fn core(dir: &Path, original: &Original, settings: &Settings) -> anyhow::Result<Core> {
    // The original's volume until one is set here. Saved before its slider was logarithmic,
    // it's a plain gain. Either way it moves to where it sounds the same.
    let theirs = original.get("volume").and_then(|v| v.parse().ok()).unwrap_or(0.8f32).clamp(0.0, 1.0);
    let theirs = if original.get("log_volume") == Some("1") { theirs.powi(3) } else { theirs };
    // Dev hook: YTM_MUTE starts silent.
    let volume = if std::env::var_os("YTM_MUTE").is_some() { 0.0 } else { settings.volume.map_or(theirs, volume_gain) };
    let choices = settings.choices(original);
    let device = crate::destination::Destination::parse(&choices.device);
    crate::destination::set_allowed(original.on("local_network", false));

    let (audio_tx, events) = crossbeam_channel::unbounded();
    let audio = crate::audio::spawn(volume, false, device, audio_tx, wake);
    audio.set_normalize(choices.normalize(original));
    audio.set_pause_fade(original.on("pause_fade", true));
    audio.set_skip_silence(original.on("skip_silence", false));

    let (resp_tx, responses) = crossbeam_channel::unbounded();
    let backend = Backend::new(dir.to_owned(), resp_tx, audio.clone(), Arc::new(wake))?;
    backend.set_high_quality(choices.high_quality);
    backend.set_backup_stream(original.on("backup_stream", false));
    backend.set_music_premium(original.on("music_premium", false));
    backend.set_hide_explicit(choices.hide_explicit, original.on("restricted_mode", false));
    let country = original.get("content_country").or(crate::locale::system_country());
    backend.set_locale(crate::locale::Locale::from_codes(original.get("content_language"), country));
    crate::ytm::set_podcasts(false);
    Ok(Core { backend, audio, responses, events })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_comes_back_from_its_gain() {
        assert_eq!((volume_gain(0.0), volume_gain(0.5), volume_gain(1.0)), (0.0, 0.25, 1.0));
        for step in 0..=20u8 {
            let v = f32::from(step) * 0.05;
            assert_eq!((volume_of(volume_gain(v)) / 0.05).round(), f32::from(step));
        }
    }
}
