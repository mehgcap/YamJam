//! Updates of this interface: they come from the fork's own releases, not the original's,
//! and are checked against the fork's own key. `accessible/release.ps1` makes them.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ship_shape::ui::{self, CheckTrigger};
use ship_shape::{InstallKind, UpdateChannel, UpdaterConfig};
use wxdragon::prelude::*;

const REPO: &str = "mehgcap/ytm-rs-accessible";
/// What a release's files are named after. Copies out there look for it, so it stays.
const FILES: &str = "ytm-rs-accessible";
/// Its own: the package's is the original's, which its changes are merged with.
const VERSION: &str = include_str!("../../accessible/version.txt");
/// The public half of the key releases are signed with. Empty, nothing updates.
const KEY: &str = include_str!("../../accessible/update-key.txt");

/// How long after looking by itself it does again: an update that was turned down isn't
/// brought up every time the app opens.
const WAIT: u64 = 24 * 60 * 60;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// When to look again by itself, after doing so now.
pub fn next() -> u64 {
    now() + WAIT
}

/// Whether to look by itself. A clock that was ahead for a while doesn't put it off for good.
pub fn due(after: u64) -> bool {
    let now = now();
    now >= after || after > now + WAIT
}

/// Whether this copy can update itself. An update is the portable download unpacked over
/// the app's folder: anywhere else (a build being tried out) it would leave its files.
fn can_update() -> bool {
    !KEY.trim().is_empty() && crate::update::portable_dir().is_some()
}

/// Looks for a newer version in the background and offers it. `asked` for, it also says
/// when there's none.
pub fn check(frame: &Frame, asked: bool) {
    if !can_update() {
        if asked {
            let title = format!("{} - {}", crate::tr!("wx-title-updates"), crate::tr!("wx-app-name"));
            MessageDialog::builder(frame, crate::tr!("wx-cant-update"), &title)
                .with_style(MessageDialogStyle::OK | MessageDialogStyle::IconInformation)
                .build()
                .show_modal();
        }
        return;
    }
    // Windows' own PowerShell unpacks the update. Started from PowerShell 7, the app hands it
    // that one's modules, which it can't use, and the old version would only start again.
    #[cfg(windows)]
    // SAFETY: on Windows the environment can be changed whatever other threads are doing.
    unsafe {
        std::env::remove_var("PSModulePath");
    }
    let config = UpdaterConfig::new(REPO, FILES, crate::tr!("wx-app-name"), KEY.trim(), VERSION.trim()).with_install_kind(InstallKind::Portable);
    let trigger = if asked { CheckTrigger::Manual } else { CheckTrigger::Automatic };
    ui::run_update_check(Arc::new(config), frame, UpdateChannel::Stable, trigger);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_looks_once_a_day() {
        assert!(due(0));
        assert!(!due(next()));
        assert!(due(now() + 2 * WAIT));
    }

    #[test]
    fn the_version_is_one_releases_can_be_compared_with() {
        let parts: Vec<_> = VERSION.trim().split('.').map(str::parse::<u64>).collect();
        assert!(parts.len() == 3 && parts.iter().all(Result::is_ok), "{VERSION:?}");
    }
}
