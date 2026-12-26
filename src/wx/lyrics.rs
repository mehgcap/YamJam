//! A song's lyrics in a dialog: plain text to read with the arrows, a line each, and a
//! button that goes to the line being sung when the lyrics are timed.

use std::rc::Rc;

use live_region::{Priority, announce_with_priority, set_live_region};
use wxdragon::prelude::*;

use crate::lyrics::{Lyrics, Sync, line_words};
use crate::model::Track;

/// A song's lyrics as the dialog shows them.
pub struct Sheet {
    pub song: Track,
    rows: Vec<Row>,
    /// Seconds the lyrics are to come later than they say.
    pub offset: f64,
}

#[derive(PartialEq, Debug)]
struct Row {
    text: String,
    /// When it's sung, in milliseconds. A row between verses, or a credit, has none, and
    /// neither has any row of untimed lyrics.
    start: Option<i32>,
}

impl Sheet {
    pub fn new(song: Track, lyrics: &Lyrics, offset: f64) -> Self {
        Self { song, rows: rows(lyrics), offset }
    }

    fn text(&self) -> String {
        self.rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    fn timed(&self) -> bool {
        self.rows.iter().any(|r| r.start.is_some())
    }

    /// The row sung at `ms`: in a break the last one sung, and before the first that one.
    fn row_at(&self, ms: i32) -> Option<usize> {
        let sung = |r: &Row| r.start.is_some_and(|s| s <= ms);
        self.rows.iter().rposition(sung).or_else(|| self.rows.iter().position(|r| r.start.is_some()))
    }
}

fn rows(lyrics: &Lyrics) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let gap = |rows: &mut Vec<Row>| {
        if rows.last().is_some_and(|r| !r.text.is_empty()) {
            rows.push(Row { text: String::new(), start: None });
        }
    };
    for line in &lyrics.lines {
        // On one row whatever is in it, for a row to be a line; and no text control takes a NUL.
        let text = line_words(line).replace('\0', "").split_whitespace().collect::<Vec<_>>().join(" ");
        if line.instrumental || text.is_empty() {
            gap(&mut rows);
        } else {
            rows.push(Row { text, start: (lyrics.sync != Sync::None).then_some(line.start) });
        }
    }
    gap(&mut rows);
    rows.extend(credits(lyrics).into_iter().map(|text| Row { text: text.replace('\0', ""), start: None }));
    rows
}

/// Who wrote the song, and where its lyrics are from: Unison asks to be credited with a
/// link, along with who gave it the lyrics.
fn credits(lyrics: &Lyrics) -> Vec<String> {
    let mut out = Vec::new();
    match &lyrics.songwriters[..] {
        [] => {}
        [name] => out.push(crate::tr!("player-lyrics-written-by", name = name.as_str())),
        [names @ .., last] => out.push(crate::tr!("player-lyrics-written-by-several", names = names.join(", "), last = last.as_str())),
    }
    match &lyrics.unison {
        Some(credit) => {
            let from = crate::tr!("player-lyrics-from-unison");
            out.push(match &credit.submitter {
                Some((name, _)) => format!("{from}, {}", crate::tr!("player-lyrics-submitted-by", name = name.as_str())),
                None => from.to_owned(),
            });
            out.push(credit.song_url());
        }
        None => out.push(crate::tr!("player-lyrics-source-name", name = lyrics.provider.name())),
    }
    out
}

/// Shows `sheet` until it's dismissed. `now` is where its song is, in milliseconds, or
/// nothing when another one plays.
pub fn show(parent: &Frame, sheet: Sheet, title: &str, now: impl Fn(&Sheet) -> Option<i32> + 'static) {
    let dialog = Dialog::builder(parent, title)
        .with_style(DialogStyle::DefaultDialogStyle | DialogStyle::ResizeBorder | DialogStyle::MaximizeBox)
        .with_size(700, 600)
        .build();
    let panel = Panel::builder(&dialog).build();
    // Before the text, which takes its name from it.
    let label = StaticText::builder(&panel).with_label(crate::tr!("wx-lyrics")).build();
    // Without wrapping a row stays a line to the arrows, and to `xy_to_position`.
    let text = TextCtrl::builder(&panel).with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly | TextCtrlStyle::DontWrap).build();
    text.set_value(&sheet.text());
    text.set_insertion_point(0);
    let teller = StaticText::builder(&panel).with_label("").build();
    set_live_region(&teller);

    let buttons = BoxSizer::builder(Orientation::Horizontal).build();
    if sheet.timed() {
        let jump = Button::builder(&panel).with_label(crate::tr!("wx-lyrics-jump")).build();
        buttons.add(&jump, 0, SizerFlag::All, 4);
        let sheet = Rc::new(sheet);
        jump.on_click(move |_| {
            let tell = |what: &str| {
                teller.set_label(what);
                announce_with_priority(teller, what, Priority::Medium);
            };
            let Some(row) = now(&sheet).and_then(|ms| sheet.row_at(ms)) else {
                return tell(crate::tr!("wx-lyrics-not-playing"));
            };
            let at = text.xy_to_position(0, row as i64);
            text.set_insertion_point(at);
            text.show_position(at);
            // Coming to the text reads its line; already in it, only this does.
            if text.has_focus() {
                tell(&sheet.rows[row].text);
            } else {
                text.set_focus();
            }
        });
    }
    // Cancel's own button is what Escape presses.
    let dismiss = Button::builder(&panel).with_id(ID_CANCEL).with_label(crate::tr!("wx-dismiss")).build();
    buttons.add(&dismiss, 0, SizerFlag::All, 4);

    let sizer = BoxSizer::builder(Orientation::Vertical).build();
    sizer.add(&label, 0, SizerFlag::All, 4);
    sizer.add(&text, 1, SizerFlag::Expand | SizerFlag::All, 4);
    sizer.add(&teller, 0, SizerFlag::Expand | SizerFlag::All, 4);
    sizer.add_sizer(&buttons, 0, SizerFlag::AlignRight, 0);
    panel.set_sizer(sizer, true);
    let outer = BoxSizer::builder(Orientation::Vertical).build();
    outer.add(&panel, 1, SizerFlag::Expand, 0);
    dialog.set_sizer(outer, false);
    dialog.layout();
    dialog.set_escape_id(ID_CANCEL);
    dialog.centre();
    text.set_focus();
    dialog.show_modal();
    dialog.destroy();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::{Line, Provider, UnisonCredit};

    fn lyrics(sync: Sync, lines: Vec<Line>) -> Lyrics {
        Lyrics { lines, sync, provider: Provider::LrclibSynced, language: None, songwriters: vec![], unison: None }
    }

    fn line(start: i32, text: &str) -> Line {
        Line { start, dur: 1000, text: text.into(), ..Default::default() }
    }

    fn pause(start: i32) -> Line {
        Line { start, instrumental: true, ..Default::default() }
    }

    fn sheet(l: &Lyrics) -> Sheet {
        Sheet::new(Track::default(), l, 0.0)
    }

    #[test]
    fn a_line_sung_is_a_row_and_a_break_one_empty_row() {
        let s = sheet(&lyrics(Sync::Line, vec![pause(0), line(9000, "One\n two"), pause(10_000), line(16_000, ""), line(17_000, "Three")]));
        assert!(s.text().starts_with("One two\n\nThree\n\n"), "{}", s.text());
    }

    #[test]
    fn the_row_sung_now() {
        let s = sheet(&lyrics(Sync::Line, vec![pause(0), line(9000, "One"), pause(10_000), line(17_000, "Two")]));
        let at = |ms| s.row_at(ms).map(|i| s.rows[i].text.as_str());
        assert_eq!(at(0), Some("One"));
        assert_eq!(at(9000), Some("One"));
        assert_eq!(at(12_000), Some("One"));
        assert_eq!(at(17_000), Some("Two"));
        assert_eq!(at(900_000), Some("Two"));
    }

    #[test]
    fn untimed_lyrics_have_no_row_to_go_to() {
        let s = sheet(&lyrics(Sync::None, vec![line(0, "One"), line(0, "Two")]));
        assert!(!s.timed() && s.row_at(5000).is_none());
    }

    #[test]
    fn unison_is_credited_with_its_link() {
        let credit = UnisonCredit { video_id: "abc".into(), submitter: Some(("Someone".into(), "key".into())) };
        let l = Lyrics { unison: Some(credit), ..lyrics(Sync::Line, vec![line(0, "One")]) };
        let text = sheet(&l).text();
        assert!(text.contains("Someone") && text.ends_with("/song/abc"), "{text}");
    }
}
