//! Asking for a link to open.

use wxdragon::prelude::*;

use super::playlists::{buttons, finish, titled};
use crate::link::{Link, parse};

/// The first word of `text` that's a link the app knows.
fn first(text: &str) -> Option<&str> {
    text.split_whitespace().find(|word| parse(word).is_some())
}

/// Asks for a link. One that's been copied is there already.
pub fn pick(parent: &Frame) -> Option<Link> {
    let dialog = Dialog::builder(parent, &titled(crate::tr!("wx-title-open-link"))).build();
    let panel = Panel::builder(&dialog).build();
    let sizer = BoxSizer::builder(Orientation::Vertical).build();
    // Before the field, which takes its name from it.
    let label = StaticText::builder(&panel).with_label(crate::tr!("wx-link-field")).build();
    let field = TextCtrl::builder(&panel).with_size(Size::new(480, -1)).build();
    if let Some(link) = Clipboard::get().get_text().as_deref().and_then(first) {
        field.set_value(link);
        field.select_all();
    }
    sizer.add(&label, 0, SizerFlag::All, 6);
    sizer.add(&field, 0, SizerFlag::Expand | SizerFlag::All, 6);
    let ok = buttons(&panel, &sizer, crate::tr!("wx-open-link-button"));
    finish(&dialog, &panel, sizer);
    field.set_focus();
    // The dialog stays open until there's a link.
    ok.on_click(move |e| {
        let known = parse(&field.get_value()).is_some();
        e.event.event.skip(known);
        if known {
            return;
        }
        let told = MessageDialog::builder(&dialog, crate::tr!("wx-link-needed"), &titled(crate::tr!("wx-title-link-needed"))).with_style(MessageDialogStyle::OK).build();
        told.show_modal();
        field.set_focus();
    });
    let link = (dialog.show_modal() == ID_OK).then(|| parse(&field.get_value())).flatten();
    dialog.destroy();
    link
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_link_is_taken_from_what_was_copied() {
        assert_eq!(first("hear this: https://youtu.be/lYBUbBu4W08 !"), Some("https://youtu.be/lYBUbBu4W08"));
        assert_eq!(first("a password, https://example.com/x"), None);
        assert_eq!(first(""), None);
    }
}
