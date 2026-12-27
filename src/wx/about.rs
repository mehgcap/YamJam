//! What this app is, and whose work it's built on.

use wxdragon::prelude::*;

use super::playlists::titled;

const HOME: &str = "https://github.com/mehgcap/YamJam";
const PROBLEMS: &str = "https://github.com/mehgcap/YamJam/issues";
/// The app this one is a fork of.
const ORIGINAL: &str = "https://github.com/grapedjuice/ytm-rs";

pub fn report_problem() {
    crate::lastfm::open_browser(PROBLEMS);
}

pub fn show(parent: &Frame) {
    let dialog = Dialog::builder(parent, &titled(crate::tr!("wx-title-about"))).build();
    let panel = Panel::builder(&dialog).build();
    let sizer = BoxSizer::builder(Orientation::Vertical).build();
    // Before the text, which takes its name from it.
    let label = StaticText::builder(&panel).with_label(crate::tr!("wx-about-label")).build();
    // A text box: it can be read by line and copied from.
    let text = TextCtrl::builder(&panel).with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly).with_size(Size::new(480, 200)).build();
    text.set_value(&crate::tr!("wx-about-text", version = super::updates::VERSION.trim(), home = HOME, original = ORIGINAL));
    text.set_insertion_point(0);
    sizer.add(&label, 0, SizerFlag::All, 6);
    sizer.add(&text, 1, SizerFlag::Expand | SizerFlag::All, 6);
    let row = BoxSizer::builder(Orientation::Horizontal).build();
    for (label, url) in [(crate::tr!("wx-about-home"), HOME), (crate::tr!("wx-about-original"), ORIGINAL)] {
        let button = Button::builder(&panel).with_label(label).build();
        button.on_click(move |_| crate::lastfm::open_browser(url));
        row.add(&button, 0, SizerFlag::All, 6);
    }
    let close = Button::builder(&panel).with_id(ID_CANCEL).with_label(crate::tr!("wx-about-close")).build();
    close.set_default();
    row.add(&close, 0, SizerFlag::All, 6);
    sizer.add_sizer(&row, 0, SizerFlag::AlignRight, 0);
    super::playlists::finish(&dialog, &panel, sizer);
    text.set_focus();
    dialog.show_modal();
    dialog.destroy();
}
