//! Playlists of the listener's own: the dialogs that make and change them, and the changes
//! made here lately to those and the rest of the library, which YouTube Music goes on listing without for a few minutes.

use std::time::{Duration, Instant};

use wxdragon::prelude::*;

use crate::backend::Collection;
use crate::model::{Card, Target, Track};

/// How long YouTube Music may go on listing things as they were.
pub const LAG: Duration = Duration::from_secs(180);

/// Liked Music.
pub const LIKED: &str = "LM";

/// Whether a playlist's id is of the kind people make. Ones saved from others have it too.
pub fn made_by_people(id: &str) -> bool {
    id.starts_with("PL")
}

/// What a listener says about a playlist.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    pub title: String,
    pub description: String,
    /// `None`: as it is.
    pub privacy: Option<&'static str>,
}

/// Changes made here, for what YouTube Music lists without them.
#[derive(Default)]
pub struct Edits {
    made: Vec<(Card, Instant)>,
    renamed: Vec<(String, String, Instant)>,
    deleted: Vec<(String, Instant)>,
    /// What was saved to the library or subscribed to (`true`), or taken out of it.
    kept: Vec<(Card, bool, Instant)>,
    /// Songs whose like was taken away, each by all its ids: the song's and its video's.
    unliked: Vec<(Vec<String>, Instant)>,
    /// Songs liked, with all their ids.
    liked: Vec<(Track, Vec<String>, Instant)>,
    /// Playlist, and the song put in it.
    added: Vec<(String, Track, Instant)>,
    /// Playlist, and the entry (`setVideoId`) taken out of it.
    removed: Vec<(String, String, Instant)>,
}

fn bare_card(target: Target, title: &str) -> Card {
    Card { title: title.to_owned(), subtitle: String::new(), thumbs: Vec::new(), target, round: false, links: Vec::new(), album: None }
}

fn goes_by(track: &Track, ids: &[String]) -> bool {
    ids.contains(&track.id) || track.stands_for.as_ref().is_some_and(|id| ids.contains(id))
}

fn card_id(card: &Card) -> Option<&str> {
    match &card.target {
        Target::Playlist(id) => Some(id),
        _ => None,
    }
}

impl Edits {
    pub fn made(&mut self, id: &str, title: &str) {
        self.made.push((bare_card(Target::Playlist(id.to_owned()), title), Instant::now()));
    }

    pub fn kept(&mut self, target: Target, title: &str, on: bool) {
        self.kept.retain(|(c, ..)| c.target != target);
        self.kept.push((bare_card(target, title), on, Instant::now()));
    }

    /// All the ids `track` goes by, its other version's too if that lost its like with it.
    pub fn liked(&mut self, track: Track) -> Vec<String> {
        let mut ids: Vec<String> = std::iter::once(track.id.clone()).chain(track.stands_for.clone()).collect();
        self.unliked.retain(|(gone, _)| {
            let same = gone.iter().any(|id| ids.contains(id));
            if same {
                ids.extend(gone.iter().cloned());
            }
            !same
        });
        self.liked.retain(|(t, ..)| !goes_by(t, &ids));
        self.liked.push((track, ids.clone(), Instant::now()));
        ids
    }

    pub fn unliked(&mut self, ids: Vec<String>) {
        self.liked.retain(|(t, ..)| !goes_by(t, &ids));
        self.unliked.push((ids, Instant::now()));
    }

    pub fn renamed(&mut self, id: &str, title: &str) {
        self.renamed.retain(|(r, ..)| r != id);
        self.renamed.push((id.to_owned(), title.to_owned(), Instant::now()));
    }

    pub fn deleted(&mut self, id: &str) {
        self.deleted.push((id.to_owned(), Instant::now()));
    }

    pub fn added(&mut self, id: &str, track: Track) {
        self.added.push((id.to_owned(), track, Instant::now()));
    }

    pub fn removed(&mut self, id: &str, video_id: &str, entry: &str) {
        self.added.retain(|(l, t, _)| l != id || t.id != video_id);
        if !entry.is_empty() {
            self.removed.push((id.to_owned(), entry.to_owned(), Instant::now()));
        }
    }

    /// YouTube Music didn't take a removal: what it lists stands.
    pub fn removal_failed(&mut self, id: &str) {
        self.removed.retain(|(l, ..)| l != id);
    }

    fn forget_old(&mut self) {
        self.made.retain(|(_, at)| at.elapsed() < LAG);
        self.renamed.retain(|(.., at)| at.elapsed() < LAG);
        self.deleted.retain(|(_, at)| at.elapsed() < LAG);
        self.kept.retain(|(.., at)| at.elapsed() < LAG);
        self.unliked.retain(|(_, at)| at.elapsed() < LAG);
        self.liked.retain(|(.., at)| at.elapsed() < LAG);
        self.added.retain(|(.., at)| at.elapsed() < LAG);
        self.removed.retain(|(.., at)| at.elapsed() < LAG);
    }

    /// The library's playlists, with what was made, renamed and deleted here. New ones go
    /// before the other playlists people made, after Liked Music and the like.
    pub fn correct_library(&mut self, cards: &mut Vec<Card>) {
        self.forget_old();
        for (card, _) in &self.made {
            if !cards.iter().any(|c| c.target == card.target) {
                let at = cards.iter().position(|c| card_id(c).is_some_and(made_by_people)).unwrap_or(cards.len());
                cards.insert(at, card.clone());
            }
        }
        cards.retain(|c| !self.deleted.iter().any(|(id, _)| card_id(c) == Some(id)));
        for (id, title, _) in &self.renamed {
            for card in cards.iter_mut().filter(|c| card_id(c) == Some(id)) {
                card.title.clone_from(title);
            }
        }
    }

    /// The library's playlists, albums or artists (`of` one of them), with what was saved
    /// and taken out here.
    pub fn correct_saved(&mut self, cards: &mut Vec<Card>, of: fn(&Target) -> bool) {
        self.forget_old();
        for (card, on, _) in self.kept.iter().filter(|(c, ..)| of(&c.target)) {
            if !on {
                cards.retain(|c| c.target != card.target);
            } else if !cards.iter().any(|c| c.target == card.target) {
                let own = |c: &Card| card_id(c).is_some_and(|id| !made_by_people(id));
                let at = cards.iter().position(|c| !own(c)).unwrap_or(cards.len());
                cards.insert(at, card.clone());
            }
        }
    }

    /// A playlist's name and songs, with those put in and taken out here. `whole`: its last ones
    /// are in, so what's missing isn't still to come.
    pub fn correct_songs(&mut self, c: &mut Collection, whole: bool) {
        self.forget_old();
        if let Some((_, title, _)) = self.renamed.iter().find(|(id, ..)| *id == c.id) {
            c.title.clone_from(title);
        }
        let gone: Vec<usize> = (0..c.tracks.len())
            .filter(|i| {
                let entry = c.set_ids.get(*i).and_then(Option::as_deref);
                let track = &c.tracks[*i];
                self.removed.iter().any(|(id, taken, _)| *id == c.id && entry == Some(taken))
                    || c.id == LIKED && self.unliked.iter().any(|(ids, _)| goes_by(track, ids))
            })
            .collect();
        c.remove_rows(&gone);
        if c.id == LIKED {
            // The newest go first, wherever an earlier like still has them listed.
            for (track, ids, _) in &self.liked {
                let listed: Vec<usize> = (0..c.tracks.len()).filter(|i| goes_by(&c.tracks[*i], ids)).collect();
                c.remove_rows(&listed);
                c.set_ids.resize(c.tracks.len(), None);
                c.tracks.insert(0, track.clone());
                c.set_ids.insert(0, None);
                c.count = c.count.map(|n| n + 1);
            }
        }
        if !whole {
            return;
        }
        let list = c.id.clone();
        for (_, track, _) in self.added.iter().filter(|(id, ..)| *id == list) {
            if !c.tracks.iter().any(|t| t.id == track.id) {
                append(c, track.clone());
            }
        }
        // The header's count lags behind too, both ways.
        if self.added.iter().any(|(id, ..)| *id == c.id) || self.removed.iter().any(|(id, ..)| *id == c.id) {
            c.count = Some(c.tracks.len() as u64);
        }
    }
}

/// Puts a song at a playlist's end. Which entry it is there only a new load says.
pub fn append(c: &mut Collection, track: Track) {
    c.set_ids.resize(c.tracks.len(), None);
    c.tracks.push(track);
    c.set_ids.push(None);
    c.count = c.count.map(|n| n + 1);
}

/// Where a shown row is among all of a playlist's songs, some of which may be hidden.
pub fn place(tracks: &[Track], hide_explicit: bool, row: usize) -> Option<usize> {
    tracks.iter().enumerate().filter(|(_, t)| !(hide_explicit && t.explicit)).nth(row).map(|(i, _)| i)
}

pub fn buttons(panel: &Panel, sizer: &BoxSizer, ok: &str) -> Button {
    let ok = Button::builder(panel).with_id(ID_OK).with_label(ok).build();
    let cancel = Button::builder(panel).with_id(ID_CANCEL).with_label(crate::tr!("wx-cancel")).build();
    ok.set_default();
    let row = BoxSizer::builder(Orientation::Horizontal).build();
    row.add(&ok, 0, SizerFlag::All, 6);
    row.add(&cancel, 0, SizerFlag::All, 6);
    sizer.add_sizer(&row, 0, SizerFlag::AlignRight, 0);
    ok
}

pub fn finish(dialog: &Dialog, panel: &Panel, sizer: BoxSizer) {
    panel.set_sizer(sizer, true);
    let outer = BoxSizer::builder(Orientation::Vertical).build();
    outer.add(panel, 1, SizerFlag::Expand | SizerFlag::All, 6);
    dialog.set_sizer_and_fit(outer, true);
    dialog.set_affirmative_id(ID_OK);
    dialog.set_escape_id(ID_CANCEL);
    dialog.centre();
}

pub fn titled(title: &str) -> String {
    format!("{title} - {}", crate::tr!("wx-app-name"))
}

/// Asks which playlist takes `song`: a place in `names`, or `None` in the answer for a new
/// one. `at` is where the list starts.
pub fn pick(parent: &Frame, song: &str, names: &[String], at: Option<usize>) -> Option<Option<usize>> {
    let dialog = Dialog::builder(parent, &titled(&crate::tr!("wx-title-add", song = song))).build();
    let panel = Panel::builder(&dialog).build();
    let sizer = BoxSizer::builder(Orientation::Vertical).build();
    // Before the list, which takes its name from it.
    let label = StaticText::builder(&panel).with_label(crate::tr!("wx-add-to")).build();
    let list = ListBox::builder(&panel).with_size(Size::new(420, 300)).build();
    list.append(crate::tr!("wx-new-playlist-row"));
    for name in names {
        list.append(&name.replace('\0', ""));
    }
    list.set_selection(at.map_or(0, |i| i as u32 + 1), true);
    sizer.add(&label, 0, SizerFlag::All, 6);
    sizer.add(&list, 1, SizerFlag::Expand | SizerFlag::All, 6);
    buttons(&panel, &sizer, crate::tr!("wx-add"));
    finish(&dialog, &panel, sizer);
    list.set_focus();
    let picked = (dialog.show_modal() == ID_OK).then(|| list.get_selection()).flatten();
    dialog.destroy();
    picked.map(|i| (i as usize).checked_sub(1))
}

/// Asks for a new playlist's name and the rest, or for changes to the one that's `now`.
pub fn details(parent: &Frame, now: Option<&Details>) -> Option<Details> {
    let title = match now {
        Some(d) => crate::tr!("wx-title-edit-playlist", title = d.title.as_str()),
        None => crate::tr!("wx-title-new-playlist").to_owned(),
    };
    let dialog = Dialog::builder(parent, &titled(&title)).build();
    let panel = Panel::builder(&dialog).build();
    let sizer = BoxSizer::builder(Orientation::Vertical).build();
    let label = |text: &str| sizer.add(&StaticText::builder(&panel).with_label(text).build(), 0, SizerFlag::All, 6);

    label(crate::tr!("wx-playlist-name"));
    let name = TextCtrl::builder(&panel).with_size(Size::new(420, -1)).build();
    sizer.add(&name, 0, SizerFlag::Expand | SizerFlag::All, 6);
    label(crate::tr!("wx-playlist-description"));
    let description = TextCtrl::builder(&panel).with_style(TextCtrlStyle::MultiLine).with_size(Size::new(420, 90)).build();
    sizer.add(&description, 1, SizerFlag::Expand | SizerFlag::All, 6);
    label(crate::tr!("wx-playlist-visibility"));
    let mut seen_by = vec![
        (Some("PRIVATE"), crate::tr!("wx-private")),
        (Some("UNLISTED"), crate::tr!("wx-unlisted")),
        (Some("PUBLIC"), crate::tr!("wx-public")),
    ];
    if let Some(d) = now {
        name.set_value(&d.title);
        name.select_all();
        description.set_value(&d.description);
        // YouTube Music's page doesn't say which it is.
        seen_by.insert(0, (None, crate::tr!("wx-visibility-same")));
    }
    let privacy = Choice::builder(&panel).with_choices(seen_by.iter().map(|(_, l)| (*l).to_owned()).collect()).build();
    privacy.set_selection(0);
    sizer.add(&privacy, 0, SizerFlag::Expand | SizerFlag::All, 6);
    let ok = buttons(&panel, &sizer, if now.is_some() { crate::tr!("wx-save-changes") } else { crate::tr!("wx-create") });
    finish(&dialog, &panel, sizer);
    name.set_focus();

    // YouTube Music fails on a name with these in it.
    let title = move || name.get_value().replace(['<', '>'], "").trim().to_owned();
    // The dialog stays open until there's a name.
    ok.on_click(move |e| {
        // Passed on, the click closes it.
        let named = !title().is_empty();
        e.event.event.skip(named);
        if named {
            return;
        }
        let ask = MessageDialog::builder(&dialog, crate::tr!("wx-name-needed"), &titled(crate::tr!("wx-title-name-needed"))).with_style(MessageDialogStyle::OK).build();
        ask.show_modal();
        name.set_focus();
    });
    let chosen = (dialog.show_modal() == ID_OK).then(|| {
        let privacy = privacy.get_selection().and_then(|i| seen_by.get(i as usize)).and_then(|(p, _)| *p);
        Details { title: title(), description: description.get_value().trim().to_owned(), privacy }
    });
    dialog.destroy();
    chosen
}

/// Asks before something is done. Cancel is where it starts.
pub fn sure(parent: &Frame, title: &str, body: &str, yes: &str) -> bool {
    let dialog = MessageDialog::builder(parent, body, &titled(title))
        .with_style(MessageDialogStyle::OK | MessageDialogStyle::Cancel | MessageDialogStyle::CancelDefault | MessageDialogStyle::IconQuestion)
        .build();
    dialog.set_ok_cancel_labels(yes, crate::tr!("wx-cancel"));
    dialog.show_modal() == ID_OK
}

/// Offers something that does no harm: Enter takes it.
pub fn offer(parent: &Frame, title: &str, body: &str, yes: &str, no: &str) -> bool {
    let dialog = MessageDialog::builder(parent, body, &titled(title))
        .with_style(MessageDialogStyle::OK | MessageDialogStyle::Cancel | MessageDialogStyle::IconInformation)
        .build();
    dialog.set_ok_cancel_labels(yes, no);
    dialog.show_modal() == ID_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> Track {
        Track { id: id.into(), title: id.into(), ..Default::default() }
    }

    fn list(ids: &[&str]) -> Collection {
        Collection {
            id: "PL1".into(),
            is_album: false,
            save_id: None,
            mix: None,
            title: "One".into(),
            subtitle: String::new(),
            artists: Vec::new(),
            description: None,
            thumbs: Vec::new(),
            tracks: ids.iter().map(|i| track(i)).collect(),
            album_credit_videos: Vec::new(),
            set_ids: ids.iter().map(|i| Some(format!("set-{i}"))).collect(),
            count: Some(ids.len() as u64),
            owned: true,
            sorts: Vec::new(),
            suggestions_token: None,
        }
    }

    fn ids(c: &Collection) -> Vec<&str> {
        c.tracks.iter().map(|t| t.id.as_str()).collect()
    }

    #[test]
    fn an_old_list_gets_the_songs_added_and_loses_the_ones_removed() {
        let mut edits = Edits::default();
        edits.added("PL1", track("x"));
        edits.added("PL2", track("y"));
        edits.removed("PL1", "a", "set-a");
        let mut c = list(&["a", "b"]);
        edits.correct_songs(&mut c, false);
        assert_eq!(ids(&c), ["b"]);
        edits.correct_songs(&mut c, true);
        assert_eq!((ids(&c), c.count, c.set_ids.len()), (vec!["b", "x"], Some(2), 2));
        edits.renamed("PL1", "Uno");
        // Listed by now: not twice.
        let mut c = list(&["b", "x"]);
        edits.correct_songs(&mut c, true);
        assert_eq!((ids(&c), c.title.as_str()), (vec!["b", "x"], "Uno"));
        // Added and taken out again: it stays out.
        edits.removed("PL1", "x", "");
        edits.removal_failed("PL1");
        let mut c = list(&["a", "b"]);
        edits.correct_songs(&mut c, true);
        assert_eq!(ids(&c), ["a", "b"]);
    }

    #[test]
    fn an_old_library_has_what_was_made_renamed_and_deleted() {
        let mut from = Edits::default();
        from.made("PLnew", "New");
        from.made("PLold", "Old");
        from.made("LM", "Liked");
        let mut cards: Vec<Card> = [2, 1].into_iter().map(|i| from.made[i].0.clone()).collect();
        let mut edits = Edits::default();
        edits.made("PLnew", "New");
        edits.renamed("PLnew", "Newer");
        edits.correct_library(&mut cards);
        let titles = |cards: &[Card]| cards.iter().map(|c| c.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&cards), ["Liked", "Newer", "Old"]);
        edits.deleted("PLnew");
        edits.deleted("PLold");
        edits.correct_library(&mut cards);
        assert_eq!(titles(&cards), ["Liked"]);
    }

    #[test]
    fn an_old_library_has_what_was_saved_and_not_what_was_taken_out() {
        let albums = |t: &Target| matches!(t, Target::Album(_));
        let album = |id: &str| Target::Album(id.into());
        let mut edits = Edits::default();
        edits.kept(album("new"), "New", true);
        edits.kept(album("old"), "Old", false);
        edits.kept(Target::Artist("someone".into()), "Someone", true);
        let mut cards = vec![bare_card(album("old"), "Old"), bare_card(album("other"), "Other")];
        edits.correct_saved(&mut cards, albums);
        let targets = |cards: &[Card]| cards.iter().map(|c| c.target.clone()).collect::<Vec<_>>();
        assert_eq!(targets(&cards), [album("new"), album("other")]);
        // Taken out again.
        edits.kept(album("new"), "New", false);
        edits.correct_saved(&mut cards, albums);
        assert_eq!(targets(&cards), [album("other")]);
    }

    #[test]
    fn a_song_unliked_here_leaves_liked_music_only() {
        let mut edits = Edits::default();
        edits.unliked(vec!["a".into()]);
        edits.unliked(vec!["video".into()]);
        let mut c = list(&["a", "b", "c"]);
        c.tracks[2].stands_for = Some("video".into());
        edits.correct_songs(&mut c, true);
        assert_eq!(ids(&c), ["a", "b", "c"]);
        c.id = LIKED.into();
        edits.correct_songs(&mut c, true);
        assert_eq!(ids(&c), ["b"]);
    }

    #[test]
    fn a_song_liked_here_goes_first_in_liked_music() {
        let liked = |ids: &[&str]| Collection { id: LIKED.into(), ..list(ids) };
        let mut edits = Edits::default();
        // Its video lost its like with it, and is the one YouTube Music lists.
        edits.unliked(vec!["a".into(), "video".into()]);
        assert_eq!(edits.liked(track("a")), ["a", "a", "video"]);
        let mut c = liked(&["b", "video"]);
        edits.correct_songs(&mut c, false);
        assert_eq!((ids(&c), c.count), (vec!["a", "b"], Some(2)));
        // Not listed yet, or in the part that comes later, it's there once.
        let mut c = liked(&["b"]);
        edits.correct_songs(&mut c, false);
        append(&mut c, track("a"));
        edits.correct_songs(&mut c, true);
        assert_eq!((ids(&c), c.count), (vec!["a", "b"], Some(2)));
        let mut other = list(&["b"]);
        edits.correct_songs(&mut other, true);
        assert_eq!(ids(&other), ["b"]);
        edits.unliked(vec!["a".into()]);
        edits.correct_songs(&mut c, true);
        assert_eq!(ids(&c), ["b"]);
    }

    #[test]
    fn a_row_is_found_past_the_hidden_songs() {
        let tracks = [Track { explicit: true, ..track("a") }, track("b"), Track { explicit: true, ..track("c") }, track("d")];
        assert_eq!((place(&tracks, true, 1), place(&tracks, false, 1), place(&tracks, true, 2)), (Some(3), Some(1), None));
    }
}
