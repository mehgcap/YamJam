//! What the lists show: one row for each song, card, category or heading, and the words a
//! screen reader says for it.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use crate::backend::{ArtistPage, Explore, SearchResults, SearchSection};
use crate::model::{Card, Shelf, ShelfKind, Target, Track};

#[derive(Clone, Debug)]
pub enum Row {
    /// Names the rows after it.
    Heading(String),
    /// `run`: it's one of a list that plays on from it (an album's songs, Quick picks), not
    /// a song of its own (a search result), which its radio follows.
    Song { track: Track, run: bool },
    Card(Card),
    Mood { title: String, params: String },
    /// The next page of a search's songs or videos.
    More { section: SearchSection, token: String },
    /// Only says something.
    Info(String),
    /// Loads the tab again.
    Retry,
    SignIn,
}

impl Row {
    pub fn label(&self) -> String {
        match self {
            Row::Heading(title) => crate::tr!("wx-section", title = title.as_str()),
            Row::Song { track, .. } => song_label(track),
            Row::Card(card) => card_label(card),
            Row::Mood { title, .. } => title.clone(),
            Row::More { section: SearchSection::Videos, .. } => crate::tr!("wx-more-videos").to_owned(),
            Row::More { .. } => crate::tr!("wx-more-songs").to_owned(),
            Row::Info(text) => text.clone(),
            Row::Retry => crate::tr!("wx-load-failed").to_owned(),
            Row::SignIn => crate::tr!("wx-sign-in-row").to_owned(),
        }
    }

    /// The song it is, whether listed as a song or as a card.
    pub fn track(&self) -> Option<Track> {
        match self {
            Row::Song { track, .. } => Some(track.clone()),
            Row::Card(Card { target: Target::Song(track), .. }) => Some(track.clone()),
            _ => None,
        }
    }

    /// What it is, for a message (`$kind`) that it's not a song.
    pub fn kind(&self) -> &'static str {
        match self.opens() {
            Some((Target::Album(_), _)) => "album",
            Some((Target::Playlist(_), _)) => "playlist",
            Some((Target::Artist(_), _)) => "artist",
            _ => "other",
        }
    }

    /// The album, playlist or artist it opens.
    pub fn opens(&self) -> Option<(&Target, &str)> {
        match self {
            Row::Card(card) if !matches!(card.target, Target::Song(_)) => Some((&card.target, &card.title)),
            _ => None,
        }
    }

    /// What tells it apart from the other rows, whatever its place in the list.
    fn identity(&self) -> String {
        match self {
            Row::Heading(title) => format!("h:{title}"),
            Row::Song { track, .. } => format!("s:{}", track.id),
            Row::Card(card) => match &card.target {
                Target::Song(t) => format!("s:{}", t.id),
                Target::Album(id) => format!("al:{id}"),
                Target::Playlist(id) => format!("pl:{id}"),
                Target::Artist(id) => format!("ar:{id}"),
            },
            Row::Mood { params, .. } => format!("m:{params}"),
            Row::More { section, .. } => format!("more:{section:?}"),
            Row::Info(text) => format!("i:{text}"),
            Row::Retry => "retry".to_owned(),
            Row::SignIn => "signin".to_owned(),
        }
    }
}

/// A key for each row, for the list to keep the selection on its row while others come and
/// go: the same row in the same section gets the same key every time. `view` sets one
/// page's rows apart from another's.
pub fn keys(view: u64, rows: &[Row]) -> Vec<u64> {
    let mut seen = HashSet::new();
    let mut section = String::new();
    rows.iter()
        .map(|row| {
            let id = row.identity();
            if matches!(row, Row::Heading(_)) {
                section.clone_from(&id);
            }
            // A playlist can have the same song twice.
            (0u32..)
                .map(|nth| {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    (view, &section, &id, nth).hash(&mut h);
                    h.finish()
                })
                .find(|key| seen.insert(*key))
                .unwrap_or_default()
        })
        .collect()
}

pub fn time(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub fn song_label(t: &Track) -> String {
    let mut parts = vec![t.title.clone()];
    let artists = t.artist_line();
    if !artists.is_empty() {
        parts.push(artists);
    }
    if t.explicit {
        parts.push(crate::tr!("wx-explicit").to_owned());
    }
    if let Some(secs) = t.duration {
        parts.push(time(secs.into()));
    }
    parts.join(", ")
}

fn card_label(card: &Card) -> String {
    let kind = match &card.target {
        Target::Song(t) if t.has_video() => crate::tr!("wx-kind-video"),
        Target::Song(_) => crate::tr!("wx-kind-song"),
        Target::Album(_) => crate::tr!("wx-kind-album"),
        Target::Playlist(_) => crate::tr!("wx-kind-playlist"),
        Target::Artist(_) => crate::tr!("wx-kind-artist"),
    };
    // YouTube Music sets the parts of a subtitle apart with bullets, which are read out.
    let mut parts = vec![card.title.trim().to_owned()];
    parts.extend(card.subtitle.split('•').map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned));
    // Most say what they are already ("Album • Björk", "Single • 2024").
    let told = parts[1..].iter().any(|p| {
        let p = p.to_lowercase();
        p == kind || matches!(card.target, Target::Album(_)) && (p == "single" || p == "ep")
    });
    if !told {
        parts.push(kind.to_owned());
    }
    parts.join(", ")
}

/// A heading and its rows, or nothing at all when there are none.
fn section(out: &mut Vec<Row>, title: &str, rows: impl IntoIterator<Item = Row>) {
    let mut rows = rows.into_iter().peekable();
    if rows.peek().is_some() {
        out.push(Row::Heading(title.to_owned()));
        out.extend(rows);
    }
}

fn songs(tracks: &[Track], run: bool) -> impl Iterator<Item = Row> {
    tracks.iter().map(move |t| Row::Song { track: t.clone(), run })
}

fn cards(cards: &[Card]) -> impl Iterator<Item = Row> {
    cards.iter().cloned().map(Row::Card)
}

fn shelf_rows(shelf: &Shelf) -> Vec<Row> {
    match &shelf.kind {
        ShelfKind::Cards(c) => cards(c).collect(),
        ShelfKind::Songs { tracks, episodes, .. } => songs(tracks, !episodes).collect(),
    }
}

/// Whether a playlist is one YouTube Music mixes for the listener (My Supermix, Discover
/// Mix, an artist's mix), by its id: the titles come in the listener's language. `RDCLAK`
/// ones are made by its editors, for everyone.
fn is_mix(card: &Card) -> bool {
    matches!(&card.target, Target::Playlist(id) if id.starts_with("RD") && !id.starts_with("RDCLAK"))
}

/// Home, shared out over three tabs.
#[derive(Default)]
pub struct Home {
    pub for_you: Vec<Row>,
    pub mixes: Vec<Row>,
    pub suggestions: Vec<Row>,
}

/// `hl`: the language the titles are in, which Quick picks is told by.
pub fn home(shelves: &[Shelf], hl: &str) -> Home {
    let mut home = Home::default();
    let mut mixed = HashSet::new();
    let quick = crate::model::quick_picks(shelves, hl);
    for (i, shelf) in shelves.iter().enumerate() {
        let all_mixes = match &shelf.kind {
            ShelfKind::Cards(c) => {
                for card in c.iter().filter(|c| is_mix(c)) {
                    if let Target::Playlist(id) = &card.target
                        && mixed.insert(id.clone())
                    {
                        home.mixes.push(Row::Card(card.clone()));
                    }
                }
                !c.is_empty() && c.iter().all(is_mix)
            }
            ShelfKind::Songs { .. } => false,
        };
        if all_mixes {
            continue;
        }
        let to = if Some(i) == quick || shelf.speed_dial || shelf.own { &mut home.for_you } else { &mut home.suggestions };
        section(to, &shelf.title, shelf_rows(shelf));
    }
    home
}

pub fn shelves(shelves: &[Shelf]) -> Vec<Row> {
    let mut out = Vec::new();
    for shelf in shelves {
        section(&mut out, &shelf.title, shelf_rows(shelf));
    }
    out
}

pub fn explore(e: &Explore) -> Vec<Row> {
    let mut out = Vec::new();
    section(&mut out, crate::tr!("wx-new-albums"), cards(if e.new_all.is_empty() { &e.new_albums } else { &e.new_all }));
    section(&mut out, crate::tr!("wx-charts"), cards(&e.charts));
    section(&mut out, crate::tr!("wx-top-songs"), songs(&e.top, true));
    out
}

pub fn moods(groups: &[crate::ytm::MoodGroup]) -> Vec<Row> {
    let mut out = Vec::new();
    for g in groups {
        section(&mut out, &g.title, g.moods.iter().map(|m| Row::Mood { title: m.title.clone(), params: m.params.clone() }));
    }
    out
}

pub fn tracks(tracks: &[Track]) -> Vec<Row> {
    songs(tracks, true).collect()
}

pub fn search(r: &SearchResults) -> Vec<Row> {
    let mut out = Vec::new();
    let more = |section, token: &Option<String>| token.clone().map(|token| Row::More { section, token });
    section(&mut out, crate::tr!("wx-top-result"), r.top.iter().cloned().map(Row::Card));
    section(&mut out, crate::tr!("wx-songs"), songs(&r.tracks, false).chain(more(SearchSection::Songs, &r.tracks_more)));
    section(&mut out, crate::tr!("wx-artists"), cards(&r.artists));
    section(&mut out, crate::tr!("wx-albums"), cards(&r.albums));
    section(&mut out, crate::tr!("wx-playlists"), cards(&r.playlists).chain(cards(&r.community)));
    section(&mut out, crate::tr!("wx-videos"), songs(&r.videos, false).chain(more(SearchSection::Videos, &r.videos_more)));
    out
}

pub fn artist(a: &ArtistPage) -> Vec<Row> {
    let mut out = Vec::new();
    let all = a.top_playlist.as_ref().map(|id| {
        let title = crate::tr!("wx-all-songs").to_owned();
        Row::Card(Card { title, subtitle: String::new(), thumbs: Vec::new(), target: Target::Playlist(id.clone()), round: false, links: Vec::new(), album: None })
    });
    section(&mut out, crate::tr!("wx-top-songs"), songs(&a.top, true).chain(all));
    for shelf in &a.releases {
        section(&mut out, &shelf.title, cards(&shelf.cards));
    }
    section(&mut out, crate::tr!("wx-from-library"), cards(&a.library));
    section(&mut out, crate::tr!("wx-videos"), cards(&a.videos));
    section(&mut out, crate::tr!("wx-playlists"), cards(&a.playlists));
    section(&mut out, crate::tr!("wx-similar"), cards(&a.similar));
    out
}

/// `rows` without the explicit songs, or the headings that leaves with nothing under them.
pub fn without_explicit(rows: &[Row]) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for row in rows.iter().filter(|r| !r.track().is_some_and(|t| t.explicit)) {
        if matches!(row, Row::Heading(_)) && matches!(out.last(), Some(Row::Heading(_))) {
            out.pop();
        }
        out.push(row.clone());
    }
    if matches!(out.last(), Some(Row::Heading(_))) {
        out.pop();
    }
    out
}

/// The songs that play from row `at` on, and which of them is that row: its section, when
/// that plays through, else the one song.
pub fn run_from(rows: &[Row], at: usize) -> Option<(Vec<Track>, usize)> {
    let Some(Row::Song { track, run }) = rows.get(at) else {
        return rows.get(at)?.track().map(|t| (vec![t], 0));
    };
    if !run {
        return Some((vec![track.clone()], 0));
    }
    let in_run = |r: &Row| matches!(r, Row::Song { run: true, .. });
    let start = rows[..at].iter().rposition(|r| !in_run(r)).map_or(0, |i| i + 1);
    let tracks = rows[start..].iter().take_while(|r| in_run(r)).filter_map(Row::track).collect();
    Some((tracks, at - start))
}

/// The row to move to for the next (or previous) section: its first row after the heading,
/// so its first item is what's read.
pub fn jump(rows: &[Row], from: usize, forward: bool) -> Option<usize> {
    let heading = |i: &usize| matches!(rows.get(*i), Some(Row::Heading(_)));
    if forward {
        (from + 1..rows.len()).find(heading)
    } else {
        (0..from.min(rows.len())).rev().find(heading)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> Track {
        Track { id: id.into(), title: id.into(), ..Default::default() }
    }

    fn card(title: &str, subtitle: &str, target: Target) -> Card {
        Card { title: title.into(), subtitle: subtitle.into(), thumbs: vec![], target, round: false, links: vec![], album: None }
    }

    fn shelf(title: &str, kind: ShelfKind) -> Shelf {
        Shelf { title: title.into(), strapline: None, strap_thumb: None, own: false, speed_dial: false, more: None, kind }
    }

    #[test]
    fn a_card_says_what_it_is_once() {
        crate::i18n::init(Some("en-US"));
        assert_eq!(card_label(&card("Homogenic", "Album • Björk", Target::Album("a".into()))), "Homogenic, Album, Björk");
        assert_eq!(card_label(&card("Hunter", "Single • Björk", Target::Album("a".into()))), "Hunter, Single, Björk");
        assert_eq!(card_label(&card("My Mix 1", "Björk, Portishead", Target::Playlist("p".into()))), "My Mix 1, Björk, Portishead, playlist");
    }

    #[test]
    fn a_command_for_songs_says_what_it_was_used_on() {
        crate::i18n::init(Some("en-US"));
        let told = |row: Row| crate::tr!("wx-only-songs-playlist", kind = row.kind());
        assert_eq!(told(Row::Card(card("Björk", "", Target::Artist("b".into())))), "Artists can't be added to a playlist, only songs, albums and playlists");
        assert_eq!(told(Row::Heading("Songs".into())), "Select a song first");
    }

    #[test]
    fn adding_a_whole_album_says_how_many_songs_went_where() {
        crate::i18n::init(Some("en-US"));
        let plain = |s: String| s.replace(['\u{2068}', '\u{2069}'], "");
        let all = |n: usize| plain(crate::tr!("wx-added-all", title = "Road trip", from = "Homogenic", count = n));
        assert_eq!((all(1), all(10)), ("Road trip now has 1 song from Homogenic".into(), "Road trip now has 10 songs from Homogenic".into()));
        assert_eq!(plain(crate::tr!("wx-queued-all", title = "Homogenic", count = 10)), "Added 10 songs from Homogenic to the queue");
        assert_eq!(plain(crate::tr!("wx-queued-all-next", title = "Homogenic", count = 1)), "1 song from Homogenic plays next");
        assert_eq!(plain(crate::tr!("wx-created-with", title = "Road trip", count = 1)), "Created Road trip with the song in it");
    }

    #[test]
    fn a_section_of_explicit_songs_goes_with_them() {
        let song = |id: &str, explicit| Row::Song { track: Track { explicit, ..track(id) }, run: true };
        let heading = |t: &str| Row::Heading(t.into());
        let as_card = Row::Card(card("c", "", Target::Song(Track { explicit: true, ..track("c") })));
        let rows = [heading("A"), song("a", true), heading("B"), song("b", false), as_card, heading("C"), song("d", true)];
        let left: Vec<_> = without_explicit(&rows).iter().map(Row::identity).collect();
        assert_eq!(left, ["h:B", "s:b"]);
    }

    #[test]
    fn a_song_plays_on_through_its_own_section_only() {
        let rows = vec![
            Row::Heading("Quick picks".into()),
            Row::Song { track: track("a"), run: true },
            Row::Song { track: track("b"), run: true },
            Row::Heading("More".into()),
            Row::Song { track: track("c"), run: true },
            Row::Song { track: track("d"), run: false },
        ];
        let ids = |at| run_from(&rows, at).map(|(t, i)| (t.into_iter().map(|t| t.id).collect::<Vec<_>>(), i));
        assert_eq!(ids(2), Some((vec!["a".into(), "b".into()], 1)));
        assert_eq!(ids(4), Some((vec!["c".into()], 0)));
        assert_eq!(ids(5), Some((vec!["d".into()], 0)));
        assert_eq!(ids(0), None);
        assert_eq!((jump(&rows, 1, true), jump(&rows, 4, false), jump(&rows, 4, true)), (Some(3), Some(3), None));
    }

    #[test]
    fn keys_stay_with_their_rows_and_never_repeat() {
        let rows = |ids: &[&str]| ids.iter().map(|id| Row::Song { track: track(id), run: true }).collect::<Vec<_>>();
        let before = keys(1, &rows(&["a", "b", "a"]));
        let after = keys(1, &rows(&["x", "a", "b"]));
        assert_eq!((before[0], before[1]), (after[1], after[2]));
        assert_ne!(before[0], before[2]);
        assert_ne!(keys(2, &rows(&["a"])), keys(1, &rows(&["a"])));
    }

    #[test]
    fn home_is_shared_out_over_the_tabs() {
        let mix = || card("My Mix 1", "", Target::Playlist("RDTMAK5uy_a".into()));
        let made = card("Rain", "", Target::Playlist("RDCLAK5uy_b".into()));
        let shelves = [
            shelf("Quick picks", ShelfKind::Songs { tracks: vec![track("a")], rows: 4, episodes: false }),
            shelf("Mixed for you", ShelfKind::Cards(vec![mix()])),
            shelf("Relax", ShelfKind::Cards(vec![made, mix()])),
        ];
        let home = home(&shelves, "en");
        assert_eq!((home.for_you.len(), home.mixes.len(), home.suggestions.len()), (2, 1, 3));
    }
}
