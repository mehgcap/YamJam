//! The keys commands have, and changing them.

use std::collections::BTreeMap;

use wx_utils::shortcuts::{KeyChord, ShortcutModel, TabScope, prompt_for_shortcuts};
use wxdragon::prelude::*;

use super::window::{Cmd, SEEK_STEP, Tab};

/// A command that can have a key.
struct Action {
    cmd: Cmd,
    /// What it's saved as, so this stays.
    id: String,
    group: Group,
    /// As its menu item says it.
    label: &'static str,
    /// Its key until another is chosen, or nothing.
    key: String,
}

/// The menu it's in, or would be.
#[derive(Clone, Copy, PartialEq)]
enum Group {
    File,
    Playback,
    Selected,
    Go,
}

const GROUPS: [Group; 4] = [Group::File, Group::Playback, Group::Selected, Group::Go];

fn actions() -> Vec<Action> {
    use Group::{File, Go, Playback, Selected};
    let mut all: Vec<Action> = [
        (Cmd::NewPlaylist, "new-playlist", File, crate::tr!("wx-new-playlist"), "Ctrl+Shift+N"),
        (Cmd::OpenLink, "open-link", File, crate::tr!("wx-open-link"), "Ctrl+O"),
        (Cmd::Refresh, "refresh", File, crate::tr!("wx-refresh"), "F5"),
        (Cmd::Settings, "settings", File, crate::tr!("wx-settings"), "Ctrl+,"),
        (Cmd::Keys, "keys", File, crate::tr!("wx-keys"), ""),
        (Cmd::PlayPause, "play-pause", Playback, crate::tr!("wx-play-pause"), "Ctrl+P"),
        (Cmd::Next, "next", Playback, crate::tr!("wx-next"), "Ctrl+N"),
        (Cmd::Previous, "previous", Playback, crate::tr!("wx-previous"), "Ctrl+B"),
        (Cmd::Seek(SEEK_STEP), "seek-forward", Playback, crate::tr!("wx-seek-forward"), "Ctrl+Right"),
        (Cmd::Seek(-SEEK_STEP), "seek-back", Playback, crate::tr!("wx-seek-back"), "Ctrl+Left"),
        (Cmd::Volume(true), "volume-up", Playback, crate::tr!("wx-volume-up"), "Ctrl+Up"),
        (Cmd::Volume(false), "volume-down", Playback, crate::tr!("wx-volume-down"), "Ctrl+Down"),
        (Cmd::NowPlaying, "now-playing", Playback, crate::tr!("wx-now-playing"), "Ctrl+I"),
        (Cmd::Lyrics, "lyrics", Playback, crate::tr!("wx-show-lyrics"), "Ctrl+Y"),
        (Cmd::LikePlaying, "like-playing", Playback, crate::tr!("wx-like-playing"), "Ctrl+L"),
        (Cmd::DislikePlaying, "dislike-playing", Playback, crate::tr!("wx-dislike-playing"), "Ctrl+Shift+L"),
        (Cmd::Shuffle, "shuffle", Playback, crate::tr!("wx-shuffle"), "Ctrl+S"),
        (Cmd::Repeat, "repeat", Playback, crate::tr!("wx-repeat-change"), "Ctrl+T"),
        (Cmd::ToggleAnnounce, "announce", Playback, crate::tr!("wx-announce"), ""),
        (Cmd::OpenList, "open-list", Selected, crate::tr!("wx-open-list"), "Ctrl+Enter"),
        (Cmd::PlayNext, "play-next", Selected, crate::tr!("wx-play-next"), "Ctrl+Shift+Q"),
        (Cmd::AddQueue, "add-queue", Selected, crate::tr!("wx-add-queue"), "Ctrl+Q"),
        (Cmd::StartRadio, "radio", Selected, crate::tr!("wx-start-radio"), "Ctrl+R"),
        (Cmd::Like, "like", Selected, crate::tr!("wx-like"), ""),
        (Cmd::Dislike, "dislike", Selected, crate::tr!("wx-dislike"), ""),
        (Cmd::Keep, "save", Selected, crate::tr!("wx-save"), ""),
        (Cmd::GoArtist, "artist", Selected, crate::tr!("wx-go-artist"), ""),
        (Cmd::GoAlbum, "album", Selected, crate::tr!("wx-go-album"), ""),
        (Cmd::AddToPlaylist, "add-to-playlist", Selected, crate::tr!("wx-add-playlist"), "Ctrl+D"),
        (Cmd::Remove, "remove", Selected, crate::tr!("wx-remove-either"), "Delete"),
        (Cmd::Move(true), "move-up", Selected, crate::tr!("wx-move-up"), "Ctrl+Shift+Up"),
        (Cmd::Move(false), "move-down", Selected, crate::tr!("wx-move-down"), "Ctrl+Shift+Down"),
        (Cmd::EditPlaylist, "edit-playlist", Selected, crate::tr!("wx-edit-playlist"), ""),
        (Cmd::DeletePlaylist, "delete-playlist", Selected, crate::tr!("wx-delete-playlist"), ""),
        (Cmd::Back, "back", Go, crate::tr!("wx-back"), "Alt+Left"),
        (Cmd::Find, "search", Go, crate::tr!("wx-search"), "Ctrl+F"),
        (Cmd::Section(true), "next-section", Go, crate::tr!("wx-next-section"), "Shift+Down"),
        (Cmd::Section(false), "previous-section", Go, crate::tr!("wx-previous-section"), "Shift+Up"),
    ]
    .into_iter()
    .map(|(cmd, id, group, label, key)| Action { cmd, id: id.to_owned(), group, label, key: key.to_owned() })
    .collect();
    for (i, tab) in Tab::ALL.into_iter().enumerate().filter(|(_, t)| *t != Tab::Search) {
        all.push(Action { cmd: Cmd::GoTab(tab), id: format!("tab-{}", i + 1), group: Go, label: tab.title(), key: format!("Ctrl+{}", (i + 1) % 10) });
    }
    all
}

/// The keys that aren't what they were made as, by their command's id: a key, or "none".
#[derive(Clone, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Keys(BTreeMap<String, String>);

impl Keys {
    fn of(&self, action: &Action) -> Option<KeyChord> {
        if let Some(key) = self.0.get(&action.id) {
            return KeyChord::parse(key);
        }
        // Given to another command, it's that one's.
        let taken = |key: &KeyChord| self.0.values().filter_map(|k| KeyChord::parse(k)).any(|k| k.conflicts_with(key));
        KeyChord::parse(&action.key).filter(|key| !taken(key))
    }

    fn set(&mut self, cmd: Cmd, key: Option<&KeyChord>) {
        if let Some(action) = actions().into_iter().find(|a| a.cmd == cmd) {
            self.0.insert(action.id, key.map_or_else(|| "none".to_owned(), KeyChord::to_shortcut_string));
        }
    }

    fn reset(&mut self, cmd: Cmd) {
        let Some(action) = actions().into_iter().find(|a| a.cmd == cmd) else { return };
        self.0.remove(&action.id);
        // Whichever has its key now goes back to its own.
        if let Some(key) = KeyChord::parse(&action.key) {
            self.0.retain(|_, k| !KeyChord::parse(k).is_some_and(|k| k.conflicts_with(&key)));
        }
    }

    /// The command a key pressed in a list is for.
    pub fn pressed(&self, key: &KeyChord) -> Option<Cmd> {
        actions().into_iter().find(|a| self.of(a).is_some_and(|k| k.conflicts_with(key))).map(|a| a.cmd)
    }

    /// A menu item saying `label`, with its command's key.
    pub fn text(&self, cmd: Cmd, label: &str) -> String {
        match actions().iter().find(|a| a.cmd == cmd).and_then(|a| self.of(a)) {
            // After a tab, wxWidgets takes the key for the whole window.
            Some(key) if everywhere(&key) => format!("{label}\t{}", key.to_shortcut_string()),
            Some(key) => format!("{label} ({})", key.to_display_string()),
            None => label.to_owned(),
        }
    }

    pub fn item(&self, cmd: Cmd) -> String {
        self.text(cmd, actions().iter().find(|a| a.cmd == cmd).map_or("", |a| a.label))
    }

    /// The commands with a key and a menu item each.
    pub fn commands() -> Vec<Cmd> {
        actions().into_iter().map(|a| a.cmd).collect()
    }
}

/// Whether a key works in the whole window. One that types or edits text works in the lists
/// only, or it couldn't be used in the search box.
fn everywhere(key: &KeyChord) -> bool {
    let function = key.key.len() > 1 && key.key.starts_with('F') && key.key[1..].bytes().all(|b| b.is_ascii_digit());
    let edits = key.ctrl && !key.alt && ["Left", "Right", "Home", "End", "Backspace", "Delete", "A", "C", "V", "X", "Z"].contains(&key.key.as_str());
    function || (key.ctrl || key.alt) && !edits
}

/// For the dialog: the tabs are the menus, over one set of keys.
impl ShortcutModel for Keys {
    type Action = Cmd;

    fn tabs(&self) -> Vec<String> {
        GROUPS
            .iter()
            .map(|g| match g {
                Group::File => crate::tr!("wx-menu-file"),
                Group::Playback => crate::tr!("wx-menu-playback"),
                Group::Selected => crate::tr!("wx-menu-item"),
                Group::Go => crate::tr!("wx-menu-go"),
            })
            .map(|label| label.replace('&', ""))
            .collect()
    }

    fn tab_scope(&self, _tab: usize) -> TabScope {
        TabScope::Mode(0)
    }

    fn actions(&self, tab: usize) -> Vec<Cmd> {
        actions().into_iter().filter(|a| a.group == GROUPS[tab]).map(|a| a.cmd).collect()
    }

    fn action_name(&self, cmd: Cmd) -> String {
        actions().iter().find(|a| a.cmd == cmd).map(|a| a.label.replace(['&', '…'], "")).unwrap_or_default()
    }

    fn chord(&self, _tab: usize, cmd: Cmd) -> Option<KeyChord> {
        actions().iter().find(|a| a.cmd == cmd).and_then(|a| self.of(a))
    }

    fn set_chord(&mut self, _tab: usize, cmd: Cmd, chord: Option<KeyChord>) {
        self.set(cmd, chord.as_ref());
    }

    fn reset_action(&mut self, _tab: usize, cmd: Cmd) {
        self.reset(cmd);
    }

    fn reset_all(&mut self, _tab: usize) {
        self.0.clear();
    }
}

/// Shows the dialog that changes them. The new ones, if it was closed with OK.
pub fn show(parent: &Frame, now: &Keys) -> Option<Keys> {
    // Its title doesn't name the app, and can't be chosen.
    #[cfg(windows)]
    {
        let frame = parent.get_handle() as isize;
        wxdragon::call_after(Box::new(move || {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{GetLastActivePopup, SetWindowTextW};
            use windows::core::HSTRING;
            let title = format!("{} - {}", crate::tr!("wx-title-keys"), crate::tr!("wx-app-name"));
            let frame = HWND(frame as _);
            // SAFETY: the app's own window, on the thread it belongs to.
            unsafe {
                let dialog = GetLastActivePopup(frame);
                if dialog != frame {
                    let _ = SetWindowTextW(dialog, &HSTRING::from(title));
                }
            }
        }));
    }
    prompt_for_shortcuts(parent, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> KeyChord {
        KeyChord::parse(text).unwrap()
    }

    #[test]
    fn no_two_commands_start_with_the_same_key_or_id() {
        let all = actions();
        for (i, a) in all.iter().enumerate() {
            for b in &all[..i] {
                assert_ne!(a.id, b.id);
                assert!(KeyChord::parse(&a.key).is_none_or(|k| Some(k) != KeyChord::parse(&b.key)), "{} {}", a.id, b.id);
            }
        }
    }

    #[test]
    fn a_key_is_one_commands_at_a_time() {
        let mut keys = Keys::default();
        assert_eq!(keys.pressed(&key("Ctrl+L")), Some(Cmd::LikePlaying));
        // Taken over: the command that had it has none.
        keys.set(Cmd::Like, Some(&key("Ctrl+L")));
        assert_eq!(keys.pressed(&key("Ctrl+L")), Some(Cmd::Like));
        assert_eq!(keys.chord(0, Cmd::LikePlaying), None);
        // And has it again once it's reset, and the other its own, which is none.
        keys.reset(Cmd::LikePlaying);
        assert_eq!(keys.pressed(&key("Ctrl+L")), Some(Cmd::LikePlaying));
        assert_eq!(keys.chord(0, Cmd::Like), None);
        // Without one on purpose isn't the same as unchanged.
        keys.set(Cmd::LikePlaying, None);
        assert_eq!((keys.pressed(&key("Ctrl+L")), keys.0.len()), (None, 1));
    }

    #[test]
    fn a_key_that_types_or_edits_is_for_the_lists() {
        for text in ["Ctrl+L", "F5", "Shift+F6", "Alt+Left", "Ctrl+Up", "Ctrl+Alt+V"] {
            assert!(everywhere(&key(text)), "{text}");
        }
        for text in ["J", "Shift+J", "Delete", "Shift+Down", "Ctrl+Left", "Ctrl+Shift+Right", "Ctrl+V", "Space"] {
            assert!(!everywhere(&key(text)), "{text}");
        }
        let mut keys = Keys::default();
        keys.set(Cmd::Like, Some(&key("J")));
        assert_eq!((keys.text(Cmd::Like, "Like"), keys.text(Cmd::LikePlaying, "Like")), ("Like (J)".into(), "Like\tCtrl+L".into()));
    }
}
