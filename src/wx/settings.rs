//! The Settings dialog: what can be chosen that has no menu item of its own.

use wxdragon::prelude::*;

use super::Original;
use crate::audio::{Normalize, OutputDevice};
use crate::destination::Destination;

/// What the dialog changes. It's the original's until OK is pressed here once.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Choices {
    /// As `Destination::key` has it.
    pub device: String,
    /// The device's name, for while it isn't connected.
    pub device_name: String,
    pub even_volume: bool,
    pub high_quality: bool,
    pub autoplay: bool,
    pub hide_explicit: bool,
    /// Look for a newer version when the app opens. This interface's own.
    pub check_updates: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Self { device: String::new(), device_name: String::new(), even_volume: true, high_quality: true, autoplay: true, hide_explicit: false, check_updates: true }
    }
}

impl Choices {
    pub fn of(original: &Original) -> Self {
        let text = |key| original.get(key).unwrap_or_default().to_owned();
        Self {
            device: text("output_device"),
            device_name: text("output_device_name"),
            even_volume: level(original) != Normalize::Off,
            high_quality: original.on("high_quality", true),
            autoplay: original.on("autoplay", true),
            hide_explicit: original.on("hide_explicit", false),
            ..Self::default()
        }
    }

    /// The level songs are brought to: the original's, unless that's none.
    pub fn normalize(&self, original: &Original) -> Normalize {
        match level(original) {
            _ if !self.even_volume => Normalize::Off,
            Normalize::Off => Normalize::Normal,
            level => level,
        }
    }
}

fn level(original: &Original) -> Normalize {
    original.get("normalize").map_or_else(Default::default, Normalize::from_key)
}

/// The devices to pick from, as key, name and what the list says, and which is picked. The
/// picked one is there even when it isn't connected: the music goes back to it once it is.
fn devices(now: &Choices, connected: Vec<OutputDevice>) -> (Vec<(String, String, String)>, usize) {
    let default = if cfg!(windows) { crate::tr!("settings-windows-default") } else { crate::tr!("settings-system-default") };
    let mut out = vec![(String::new(), String::new(), default.to_owned())];
    out.extend(connected.into_iter().map(|d| (d.id, d.name.clone(), d.name)));
    let at = out.iter().position(|(key, ..)| *key == now.device).unwrap_or_else(|| {
        let name = if now.device_name.is_empty() { "?" } else { now.device_name.as_str() };
        // Whether a network speaker is there takes a search to say.
        let label = if Destination::parse(&now.device).is_remote() { name.to_owned() } else { crate::tr!("settings-not-connected", name = name) };
        out.push((now.device.clone(), now.device_name.clone(), label));
        out.len() - 1
    });
    (out, at)
}

/// Shows the dialog with `now` chosen. What was chosen instead, if it was closed with OK.
pub fn show(parent: &Frame, now: &Choices) -> Option<Choices> {
    let title = format!("{} - {}", crate::tr!("wx-title-settings"), crate::tr!("wx-app-name"));
    let dialog = Dialog::builder(parent, &title).build();
    let panel = Panel::builder(&dialog).build();
    let sizer = BoxSizer::builder(Orientation::Vertical).build();

    let card = match Destination::parse(&now.device) {
        Destination::Local(card) => card,
        Destination::Remote { .. } => None,
    };
    let (devices, picked) = devices(now, crate::audio::output_devices(card.as_deref()));
    // Before the list, which takes its name from it.
    let label = StaticText::builder(&panel).with_label(crate::tr!("wx-set-device")).build();
    let device = Choice::builder(&panel).with_choices(devices.iter().map(|(.., label)| label.replace('\0', "")).collect()).build();
    device.set_selection(picked as u32);
    sizer.add(&label, 0, SizerFlag::All, 6);
    sizer.add(&device, 0, SizerFlag::Expand | SizerFlag::All, 6);

    let check = |label: &str, on: bool| {
        let c = CheckBox::builder(&panel).with_label(label).build();
        c.set_value(on);
        sizer.add(&c, 0, SizerFlag::All, 6);
        c
    };
    let even_volume = check(crate::tr!("wx-set-even-volume"), now.even_volume);
    let high_quality = check(crate::tr!("wx-set-high-quality"), now.high_quality);
    let autoplay = check(crate::tr!("wx-set-autoplay"), now.autoplay);
    let hide_explicit = check(crate::tr!("wx-set-hide-explicit"), now.hide_explicit);
    let check_updates = check(crate::tr!("wx-set-check-updates"), now.check_updates);

    let ok = Button::builder(&panel).with_id(ID_OK).with_label(crate::tr!("wx-ok")).build();
    let cancel = Button::builder(&panel).with_id(ID_CANCEL).with_label(crate::tr!("wx-cancel")).build();
    ok.set_default();
    let buttons = BoxSizer::builder(Orientation::Horizontal).build();
    buttons.add(&ok, 0, SizerFlag::All, 6);
    buttons.add(&cancel, 0, SizerFlag::All, 6);
    sizer.add_sizer(&buttons, 0, SizerFlag::AlignRight, 0);

    panel.set_sizer(sizer, true);
    let outer = BoxSizer::builder(Orientation::Vertical).build();
    outer.add(&panel, 1, SizerFlag::Expand | SizerFlag::All, 6);
    dialog.set_sizer_and_fit(outer, true);
    dialog.set_affirmative_id(ID_OK);
    dialog.set_escape_id(ID_CANCEL);
    dialog.centre();
    device.set_focus();
    let chosen = (dialog.show_modal() == ID_OK).then(|| {
        let at = device.get_selection().map_or(picked, |i| i as usize);
        let (key, name, _) = devices[at].clone();
        Choices {
            device: key,
            device_name: name,
            even_volume: even_volume.get_value(),
            high_quality: high_quality.get_value(),
            autoplay: autoplay.get_value(),
            hide_explicit: hide_explicit.get_value(),
            check_updates: check_updates.get_value(),
        }
    });
    dialog.destroy();
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn original(pairs: &[(&str, &str)]) -> Original {
        Original(pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect())
    }

    #[test]
    fn nothing_saved_by_the_original_is_its_defaults() {
        assert_eq!(Choices::of(&original(&[])), Choices::default());
    }

    #[test]
    fn evening_out_the_volume_keeps_the_originals_level() {
        let on = Choices::default();
        let off = Choices { even_volume: false, ..Choices::default() };
        assert_eq!(on.normalize(&original(&[("normalize", "quiet")])), Normalize::Quiet);
        assert_eq!(on.normalize(&original(&[("normalize", "0")])), Normalize::Normal);
        assert_eq!(off.normalize(&original(&[("normalize", "loud")])), Normalize::Off);
    }

    #[test]
    fn a_picked_device_thats_gone_stays_picked() {
        crate::i18n::init(Some("en-US"));
        let card = |id: &str| OutputDevice { id: id.into(), name: format!("Card {id}") };
        let now = |device: &str| Choices { device: device.into(), device_name: "Headphones".into(), ..Choices::default() };
        assert_eq!(devices(&now(""), vec![card("a")]).1, 0);
        assert_eq!(devices(&now("a"), vec![card("a")]).1, 1);
        let (all, at) = devices(&now("b"), vec![card("a")]);
        assert_eq!((all.len(), at), (3, 2));
        assert_eq!(all[2].2, "Headphones (not connected)");
    }
}
