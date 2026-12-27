//! The titles of the dialogs that come with the crates (updates, keyboard shortcuts), which
//! don't name the app. They look their text up in the app's `patois` catalog, so this is one,
//! of titles only. It's here and not in `locales`, as it has to be there when the program is
//! built.

use patois::{EmbeddedDomain, EmbeddedLocale, inventory};

const DOMAIN: &str = "yamjam";
/// Whatever language the app is in: a dialog's other text is English in all of them.
const LOCALE: &str = "en";

/// In the order of their bytes, by which they're looked up.
const FROM: [&str; 11] = [
    "%s Update",
    "Customize Keyboard Shortcuts",
    "Error",
    "Info",
    "Reset Shortcuts",
    "Security Error",
    "Set Shortcut for {}",
    "Shortcut Conflict",
    "Shortcut Not Allowed",
    "Update Ready",
    "Update to %s",
];

/// One after another, as in `FROM`, each ending with a line break here and nowhere else.
const TO: &str = "\
Downloading update - %s
Keyboard shortcuts - YamJam
Update error - YamJam
Updates - YamJam
Reset shortcuts - YamJam
Update security error - YamJam
Set shortcut for {} - YamJam
Shortcut conflict - YamJam
Shortcut not allowed - YamJam
Update ready - YamJam
Update to %s - YamJam
";

/// `TO` with what a catalog has between two forms of a text in place of its line breaks.
const TEXT: [u8; TO.len()] = {
    let mut text = [0; TO.len()];
    let mut i = 0;
    while i < TO.len() {
        let byte = TO.as_bytes()[i];
        text[i] = if byte == b'\n' { 0 } else { byte };
        i += 1;
    }
    text
};

/// Where each starts, and where the last one ends.
const STARTS: [u32; FROM.len() + 1] = {
    let mut starts = [0; FROM.len() + 1];
    let (mut i, mut n) = (0, 0);
    while i < TO.len() {
        if TO.as_bytes()[i] == b'\n' {
            n += 1;
            starts[n] = i as u32 + 1;
        }
        i += 1;
    }
    assert!(n == FROM.len());
    starts
};

const TITLES: &str = match std::str::from_utf8(&TEXT) {
    Ok(text) => text,
    Err(_) => panic!(),
};

inventory::submit! {
    EmbeddedDomain { name: DOMAIN, msgids: &FROM, locales: &[EmbeddedLocale { code: LOCALE, header: "", text: TITLES, starts: &STARTS }] }
}

/// Has them used from here on.
pub fn init() {
    patois::set_default_domain(DOMAIN);
    patois::set_locale(LOCALE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_title_is_found_and_names_the_app() {
        assert!(FROM.is_sorted());
        init();
        for from in FROM {
            let to = patois::t(from).replace("%s", "YamJam");
            assert!(to != from && to.contains(" - YamJam"), "{from}: {to}");
        }
        assert_eq!(patois::t("Info"), "Updates - YamJam");
        assert_eq!(patois::t("Update to %s"), "Update to %s - YamJam");
        assert_eq!(patois::t("&Yes"), "&Yes");
    }
}
