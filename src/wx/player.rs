//! What plays, and what plays after it: the queue, the songs YouTube Music adds to its end,
//! and starting over when a song breaks off.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::audio::{AudioCmd, AudioEvent, AudioHandle};
use crate::backend::{Backend, Req, Resp};
use crate::media::Media;
use crate::model::Track;

/// Songs in a row that may fail before it stops trying the next one.
const MAX_SKIPS: u32 = 5;
/// Times a song that breaks off is picked up again before it waits for Play.
const MAX_RECOVERIES: u32 = 3;
/// Previous goes back to the song's start when it's further in than this.
const RESTART_AFTER: Duration = Duration::from_secs(3);

/// Something to tell the listener, or to show.
pub enum Note {
    Started(Track),
    Say(String),
    Queue,
}

/// How a song came to be in the queue.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Origin {
    /// With the list it was played from.
    #[default]
    List,
    /// The listener queued it.
    Added,
    /// It's like the songs before it, for when they run out.
    Radio,
}

/// What plays again.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    /// The queue, without the radio's songs.
    All,
    One,
}

impl Repeat {
    fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    /// Its own, as a song can be queued twice. Later in its list is higher, which is the
    /// order to go back to from shuffle.
    pub uid: u64,
    pub track: Track,
    origin: Origin,
}

/// Where a song the listener adds goes while the one at `index` plays: right after it
/// (`next`), or last, but ahead of the songs the radio added.
fn place(queue: &[Entry], index: usize, next: bool) -> usize {
    let after = index + 1;
    if next {
        return after;
    }
    (after..queue.len()).find(|i| queue[*i].origin == Origin::Radio).unwrap_or(queue.len())
}

/// `queue` with `list` in its place, from the song at `at`. What the listener had added and
/// not yet heard stays, right after that song.
fn replaced(queue: Vec<Entry>, index: Option<usize>, mut list: Vec<Entry>, at: usize) -> Vec<Entry> {
    let heard = index.map_or(0, |i| i + 1);
    let kept: Vec<_> =
        queue.into_iter().skip(heard).filter(|e| e.origin == Origin::Added && e.track.id != list[at].track.id).collect();
    list.splice(at + 1..at + 1, kept);
    list
}

/// A list about to play, from the song at `at` or from any, and where that song is now.
/// Shuffled, that one goes first and all the others come after it.
fn arranged(mut list: Vec<Entry>, at: Option<usize>, shuffle: bool) -> (Vec<Entry>, usize) {
    if !shuffle {
        return (list, at.unwrap_or(0));
    }
    if let Some(at) = at {
        list[..=at].rotate_right(1);
    }
    let (first, rest) = list.split_at_mut(usize::from(at.is_some()));
    crate::ui::shuffle(rest, first, |e| &e.track);
    (list, 0)
}

/// Shuffles the list's songs after the one at `index`. Those the listener added, and the
/// radio's, keep their places.
fn shuffle_rest(queue: &mut [Entry], index: usize) {
    let (done, rest) = queue.split_at_mut(index + 1);
    let mut list: Vec<Entry> = rest.iter_mut().filter(|e| e.origin == Origin::List).map(std::mem::take).collect();
    crate::ui::shuffle(&mut list, &done[index..], |e| &e.track);
    let mut list = list.into_iter();
    // The ones taken out are blank, so they're the list's still.
    for slot in rest.iter_mut().filter(|e| e.origin == Origin::List) {
        if let Some(e) = list.next() {
            *slot = e;
        }
    }
}

/// `queue` with its list in order again, and where the song at `index` is now: the list goes
/// on from that song's place in it. Songs added to play next still do.
fn unshuffled(queue: Vec<Entry>, index: usize) -> (Vec<Entry>, usize) {
    let place = queue[..=index].iter().rev().find(|e| e.origin == Origin::List).map_or(0, |e| e.uid);
    let current = queue[index].uid;
    let mut rest = queue.into_iter();
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let mut file = |e: Entry| if e.uid < place { before.push(e) } else { after.push(e) };
    let mut out = Vec::new();
    let mut playing = None;
    for e in rest.by_ref().take(index + 1) {
        match e.origin {
            _ if e.uid == current => playing = Some(e),
            Origin::List if e.uid != place => file(e),
            _ => out.push(e),
        }
    }
    let (mut next, mut last) = (Vec::new(), Vec::new());
    let mut leading = true;
    for e in rest {
        leading &= e.origin == Origin::Added;
        match e.origin {
            Origin::List => file(e),
            _ if leading => next.push(e),
            _ => last.push(e),
        }
    }
    before.sort_by_key(|e| e.uid);
    after.sort_by_key(|e| e.uid);
    before.append(&mut out);
    let at = before.len();
    before.extend(playing);
    for mut part in [next, after, last] {
        before.append(&mut part);
    }
    (before, at)
}

/// `tracks` without the explicit ones, and where the one at `at` is then: if it was one, the
/// next that's left.
fn clean(mut tracks: Vec<Track>, at: Option<usize>) -> (Vec<Track>, Option<usize>) {
    let at = at.map(|at| tracks[..at].iter().filter(|t| !t.explicit).count());
    tracks.retain(|t| !t.explicit);
    let last = tracks.len().saturating_sub(1);
    (tracks, at.map(|at| at.min(last)))
}

/// Takes the explicit songs out of `queue`, all but the one at `index`; where that is now.
fn drop_explicit(queue: &mut Vec<Entry>, index: usize) -> usize {
    let before = queue[..index].iter().filter(|e| !e.track.explicit).count();
    let mut at = 0;
    queue.retain(|e| {
        at += 1;
        at == index + 1 || !e.track.explicit
    });
    before
}

/// The queue as it's kept between runs: the songs themselves, as the list they came from
/// may change or go.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Saved<'a> {
    queue: Cow<'a, [Entry]>,
    index: usize,
    position_ms: u64,
    #[serde(default)]
    station: bool,
}

impl Saved<'_> {
    fn file(dir: &Path) -> PathBuf {
        dir.join("accessible_queue.json")
    }

    /// The last run's, if there is one and it makes sense.
    pub fn load(dir: &Path) -> Option<Self> {
        let bytes = std::fs::read(Self::file(dir)).ok()?;
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(saved) => Some(saved).filter(|s| s.index < s.queue.len()),
            Err(e) => {
                log::warn!("last queue not read: {e}");
                None
            }
        }
    }

    pub fn save(&self, dir: &Path) {
        // In one go: a queue half written would be lost.
        let saved = serde_json::to_vec(self).map_err(std::io::Error::from).and_then(|b| crate::cache::write_atomic(&Self::file(dir), &b));
        if let Err(e) = saved {
            log::warn!("queue not saved: {e}");
        }
    }
}

pub struct Player {
    backend: Backend,
    audio: AudioHandle,
    media: Option<Media>,
    pub queue: Vec<Entry>,
    pub index: Option<usize>,
    /// The song that plays in place of the current one, a music video.
    playing_as: Option<Track>,
    uids: u64,
    generation: u64,
    /// The song asked for hasn't started yet.
    loading: bool,
    /// Where it was asked to start.
    from: Duration,
    /// Nothing is loaded: Play starts the current song from here.
    resume_at: Option<Duration>,
    /// The queue ran out, and plays on should more songs come.
    ended: bool,
    recoveries: u32,
    skips: u32,
    radio_asks: u64,
    radio_pending: Option<u64>,
    autoplay: bool,
    hide_explicit: bool,
    play_songs: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// The radio's songs are what was asked for, so repeating keeps them.
    station: bool,
    /// The song starting is the one that just ended, which needs no telling.
    again: bool,
    pub notes: Vec<Note>,
}

impl Player {
    pub fn new(backend: Backend, audio: AudioHandle, media: Option<Media>, autoplay: bool, hide_explicit: bool, play_songs: bool) -> Self {
        Self {
            backend, audio, media, autoplay, hide_explicit, play_songs,
            queue: Vec::new(), index: None, playing_as: None, uids: 0, generation: 0, loading: false, from: Duration::ZERO, resume_at: None, ended: false,
            recoveries: 0, skips: 0, radio_asks: 0, radio_pending: None, notes: Vec::new(),
            shuffle: false, repeat: Repeat::Off, station: false, again: false,
        }
    }

    /// What to keep for the next run, once something is queued.
    pub fn saved(&self) -> Option<Saved<'_>> {
        // A song that hasn't started leaves the last one's position showing.
        let at = self.resume_at.unwrap_or_else(|| if self.loading { self.from } else { self.position() });
        Some(Saved { queue: Cow::Borrowed(&self.queue), index: self.index?, position_ms: at.as_millis() as u64, station: self.station })
    }

    /// The last run's queue, paused where it was: nothing is asked for until Play.
    pub fn restore(&mut self, saved: Saved<'_>) {
        self.queue = saved.queue.into_owned();
        self.uids = self.queue.iter().map(|e| e.uid).max().unwrap_or(0);
        self.index = Some(saved.index);
        self.station = saved.station;
        let Some(track) = self.current().cloned() else { return };
        self.audio.status.duration_ms.store(track.duration.map_or(0, |d| u64::from(d) * 1000), Ordering::Relaxed);
        self.hold(Duration::from_millis(saved.position_ms));
        self.show_in_media(&track);
        self.notes.push(Note::Queue);
        // Settings can have changed in the original since.
        self.drop_explicit();
    }

    pub fn current(&self) -> Option<&Track> {
        self.queue.get(self.index?).map(|e| &e.track)
    }

    /// What's heard, which times and lyrics go by.
    pub fn heard(&self) -> Option<&Track> {
        self.playing_as.as_ref().or(self.current())
    }

    pub fn playing(&self) -> bool {
        self.audio.status.playing.load(Ordering::Relaxed)
    }

    pub fn loading(&self) -> bool {
        self.loading
    }

    /// Which play this is: a new one each time a song starts.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn position(&self) -> Duration {
        self.audio.status.position()
    }

    pub fn duration(&self) -> Option<Duration> {
        self.audio.status.duration()
    }

    fn entry(&mut self, track: Track, origin: Origin) -> Entry {
        self.uids += 1;
        Entry { uid: self.uids, track, origin }
    }

    /// Play `tracks` from the one at `at`, in place of the queue but for the songs the
    /// listener added.
    pub fn play(&mut self, tracks: Vec<Track>, at: usize) {
        if at < tracks.len() {
            self.play_list(tracks, Some(at), Duration::ZERO);
        }
    }

    /// The same, but the first song starts at `from`.
    pub fn play_from(&mut self, tracks: Vec<Track>, at: usize, from: Duration) {
        if at < tracks.len() {
            self.play_list(tracks, Some(at), from);
        }
    }

    /// Play all of `tracks`: from the first, or shuffled from any.
    pub fn play_all(&mut self, tracks: Vec<Track>) {
        if !tracks.is_empty() {
            self.play_list(tracks, None, Duration::ZERO);
        }
    }

    fn play_list(&mut self, tracks: Vec<Track>, at: Option<usize>, from: Duration) {
        // Hidden, it gives way to another, which starts at its start.
        let hidden = at.is_some_and(|at| self.hides(&tracks[at]));
        let (tracks, at) = if self.hide_explicit { clean(tracks, at) } else { (tracks, at) };
        if tracks.is_empty() {
            return self.notes.push(Note::Say(crate::tr!("status-no-clean-tracks").to_owned()));
        }
        let list = tracks.into_iter().map(|t| self.entry(t, Origin::List)).collect();
        let (list, at) = arranged(list, at, self.shuffle);
        self.queue = replaced(std::mem::take(&mut self.queue), self.index, list, at);
        self.index = Some(at);
        self.radio_pending = None;
        self.station = false;
        let past_end = self.current().and_then(|t| t.duration).is_some_and(|d| from.as_secs() >= u64::from(d));
        self.play_current_from(if hidden || past_end { Duration::ZERO } else { from });
    }

    /// Play `track`, and songs like it. They're asked for here, as at the queue's end they
    /// would be like the last song the listener added.
    pub fn play_radio(&mut self, track: Track) {
        self.play(vec![track.clone()], 0);
        if self.hides(&track) {
            return;
        }
        self.station = true;
        self.ask_radio(track);
    }

    pub fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        let Some(index) = self.index else { return };
        if self.shuffle {
            shuffle_rest(&mut self.queue, index);
        } else {
            let (queue, index) = unshuffled(std::mem::take(&mut self.queue), index);
            (self.queue, self.index) = (queue, Some(index));
        }
        self.queue_changed();
    }

    /// Repeat goes from off to all, to one, to off.
    pub fn next_repeat(&mut self) {
        self.repeat = self.repeat.next();
        if self.repeat == Repeat::All && !self.station {
            self.drop_radio();
        }
        self.queue_changed();
        self.top_up();
    }

    /// Takes out the radio's songs still to come.
    fn drop_radio(&mut self) {
        self.radio_pending = None;
        // One that's playing stays, as does what came before it.
        let from = self.index.map_or(0, |i| i + 1);
        let mut at = 0;
        self.queue.retain(|e| {
            at += 1;
            at <= from || e.origin != Origin::Radio
        });
    }

    /// Whether songs like the last one follow the queue. Off, those already in it go, but
    /// for a radio that was asked for.
    pub fn set_autoplay(&mut self, on: bool) {
        self.autoplay = on;
        if !on && !self.station {
            self.drop_radio();
        }
        self.queue_changed();
        self.top_up();
    }

    pub fn set_hide_explicit(&mut self, on: bool) {
        self.hide_explicit = on;
        self.drop_explicit();
        self.queue_changed();
        self.top_up();
    }

    fn hides(&self, t: &Track) -> bool {
        self.hide_explicit && t.explicit
    }

    /// Takes the explicit songs out, when they're hidden, but for the one playing: it plays
    /// to its end, and goes once another plays.
    fn drop_explicit(&mut self) {
        if self.hide_explicit && let Some(index) = self.index {
            self.index = Some(drop_explicit(&mut self.queue, index));
        }
    }

    /// Another song may be next.
    fn queue_changed(&mut self) {
        self.notes.push(Note::Queue);
        if !self.loading {
            self.prefetch();
        }
    }

    /// The song after the current one.
    fn following(&self) -> Option<usize> {
        let next = self.index? + 1;
        let next = if next < self.queue.len() { Some(next) } else { (self.repeat == Repeat::All).then_some(0) };
        next.filter(|i| !self.hides(&self.queue[*i].track))
    }

    pub fn play_index(&mut self, at: usize) {
        if at < self.queue.len() {
            self.index = Some(at);
            self.drop_explicit();
            self.play_current();
        }
    }

    /// Queue `track`: after the song playing (`next`), or after all but the radio's songs.
    /// Whether it was: an explicit one isn't while those are hidden.
    pub fn enqueue(&mut self, track: Track, next: bool) -> bool {
        let hidden = self.hides(&track);
        let Some(index) = self.index.filter(|_| !hidden) else {
            self.play_list(vec![track], Some(0), Duration::ZERO);
            return !hidden;
        };
        let entry = self.entry(track, Origin::Added);
        let at = place(&self.queue, index, next);
        self.queue.insert(at, entry);
        self.notes.push(Note::Queue);
        if std::mem::take(&mut self.ended) {
            self.next();
        }
        true
    }

    /// The same for a whole list, in its order: how many of its songs were queued.
    pub fn enqueue_all(&mut self, mut tracks: Vec<Track>, next: bool) -> usize {
        tracks.retain(|t| !self.hides(t));
        let count = tracks.len();
        let Some(index) = self.index else {
            self.play_all(tracks);
            return count;
        };
        if count == 0 {
            return 0;
        }
        let entries: Vec<_> = tracks.into_iter().map(|t| self.entry(t, Origin::Added)).collect();
        let at = place(&self.queue, index, next);
        self.queue.splice(at..at, entries);
        self.notes.push(Note::Queue);
        if std::mem::take(&mut self.ended) {
            self.next();
        }
        count
    }

    /// Whether the song at `at` was taken out: the one playing stays.
    pub fn remove(&mut self, at: usize) -> bool {
        if at >= self.queue.len() || self.index == Some(at) {
            return false;
        }
        self.queue.remove(at);
        self.index = self.index.map(|i| if at < i { i - 1 } else { i });
        self.notes.push(Note::Queue);
        self.top_up();
        true
    }

    fn play_current(&mut self) {
        self.play_current_from(Duration::ZERO);
    }

    fn play_current_from(&mut self, from: Duration) {
        self.recoveries = 0;
        self.again = false;
        self.start(from, true);
    }

    /// `report`: it's a new play for the account's history, not one picked up again.
    fn start(&mut self, at: Duration, report: bool) {
        let Some(track) = self.current().cloned() else { return };
        self.generation += 1;
        self.loading = true;
        self.from = at;
        self.resume_at = None;
        self.ended = false;
        self.playing_as = None;
        let status = &self.audio.status;
        status.wanted_gen.store(self.generation, Ordering::Relaxed);
        status.duration_ms.store(track.duration.map_or(0, |d| u64::from(d) * 1000), Ordering::Relaxed);
        self.audio.send(AudioCmd::Stop);
        self.audio.send(AudioCmd::Warm);
        self.audio.use_speed(Arc::default());
        self.backend.request(Req::Play {
            video_id: track.id.clone(),
            generation: self.generation,
            at,
            listed_at: at,
            report,
            song_of: self.song_of(&track),
            song: None,
            ask: None,
        });
        self.show_in_media(&track);
        if let Some(m) = &mut self.media {
            m.start(at);
        }
        self.notes.push(Note::Queue);
        self.top_up();
    }

    /// `t`, when it's a music video to play as its song.
    fn song_of(&self, t: &Track) -> Option<Track> {
        (self.play_songs && t.music_video).then(|| t.clone())
    }

    fn show_in_media(&mut self, t: &Track) {
        let Some(m) = &mut self.media else { return };
        // Windows fetches the cover by itself, past the app's own proxy and DNS settings.
        let by_url = matches!(crate::proxy::active(), crate::proxy::Setting::System) && !crate::proxy::dns_active();
        let art = crate::backend::art_url(t).filter(|_| by_url);
        m.set_track(&t.title, &t.artist_line(), t.album.as_ref().map(|a| a.name.as_str()), art.as_deref(), t.duration);
    }

    /// Keeps the media controls in step.
    pub fn sync_media(&mut self) {
        let (playing, loading, at) = (self.playing(), self.loading, self.position());
        if self.index.is_some() && let Some(m) = &mut self.media {
            m.sync(playing, loading, at);
        }
    }

    /// Asks for songs like the last one once it's playing.
    fn top_up(&mut self) {
        if !self.autoplay || self.repeat == Repeat::All || self.radio_pending.is_some() || self.index.is_none_or(|i| i + 1 < self.queue.len()) {
            return;
        }
        let Some(t) = self.current().cloned() else { return };
        self.ask_radio(t);
    }

    fn ask_radio(&mut self, t: Track) {
        self.radio_asks += 1;
        self.radio_pending = Some(self.radio_asks);
        self.backend.request(Req::Radio { song_of: self.song_of(&t), seed: t.id, smart: false, mix: None, ask: self.radio_asks });
    }

    pub fn next(&mut self) {
        match self.following() {
            Some(i) => self.play_index(i),
            None if self.index.is_some() => {
                self.notes.push(Note::Say(crate::tr!("wx-queue-end").to_owned()));
                self.top_up();
            }
            None => {}
        }
    }

    pub fn prev(&mut self) {
        let Some(i) = self.index else { return };
        if i == 0 || self.position() > RESTART_AFTER {
            self.seek(Duration::ZERO);
        } else {
            self.play_index(i - 1);
        }
    }

    pub fn seek(&mut self, at: Duration) {
        if self.index.is_none() || self.loading {
            return;
        }
        if self.resume_at.is_some() {
            self.hold(at);
        } else {
            self.audio.send(AudioCmd::Seek(at));
        }
    }

    pub fn seek_by(&mut self, secs: i64) {
        let by = Duration::from_secs(secs.unsigned_abs());
        let at = if secs < 0 { self.position().saturating_sub(by) } else { self.position() + by };
        // Past the end would only skip the rest of the song.
        if self.duration().is_none_or(|d| at < d) {
            self.seek(at);
        }
    }

    /// Whether it's to play now, or `None` with nothing to play.
    pub fn toggle(&mut self) -> Option<bool> {
        self.index?;
        if let Some(at) = self.resume_at {
            self.start(at, at.is_zero());
            return Some(true);
        }
        let play = !self.playing();
        self.audio.send(if play { AudioCmd::Resume } else { AudioCmd::Pause });
        Some(play)
    }

    /// The current song waits at `at` with nothing loaded.
    fn hold(&mut self, at: Duration) {
        self.loading = false;
        self.audio.status.position_ms.store(at.as_millis() as u64, Ordering::Relaxed);
        self.resume_at = Some(at);
    }

    pub fn on_audio(&mut self, ev: AudioEvent) {
        match ev {
            AudioEvent::Started { generation } if generation == self.generation => {
                self.loading = false;
                self.skips = 0;
                if self.recoveries == 0 && !self.again && let Some(t) = self.current().cloned() {
                    self.notes.push(Note::Started(t));
                }
                self.prefetch();
            }
            AudioEvent::Finished { generation } if generation == self.generation => match self.following() {
                _ if self.repeat == Repeat::One && !self.current().is_some_and(|t| self.hides(t)) => {
                    self.play_current();
                    self.again = true;
                }
                Some(i) => {
                    let again = self.index == Some(i);
                    self.play_index(i);
                    self.again = again;
                }
                None => {
                    self.hold(Duration::ZERO);
                    self.ended = true;
                    self.top_up();
                }
            },
            AudioEvent::Interrupted { generation, at, failure } if generation == self.generation => {
                log::warn!("playback interrupted at {at:?} ({})", failure.reason);
                if self.recoveries < MAX_RECOVERIES {
                    self.recoveries += 1;
                    self.start(at, false);
                } else {
                    self.hold(at);
                    let title = self.current().map(|t| t.title.clone()).unwrap_or_default();
                    self.notes.push(Note::Say(crate::tr!("status-track-disconnected", title = title.as_str())));
                }
            }
            AudioEvent::Error(e) => self.notes.push(Note::Say(e)),
            // Gapless and crossfade aren't on, and the rest are an earlier song's.
            _ => {}
        }
    }

    /// Fetches the next song ahead, for it to start at once.
    fn prefetch(&self) {
        let Some(t) = self.following().and_then(|i| self.queue.get(i)).map(|e| &e.track) else { return };
        self.backend.request(Req::Prefetch { video_id: t.id.clone(), song_of: self.song_of(t), ask: None, restored: None });
    }

    /// Takes the answers that are the player's; gives back the others.
    pub fn on_resp(&mut self, resp: Resp) -> Option<Resp> {
        match resp {
            Resp::PlayError { generation, msg, .. } => {
                if generation == self.generation {
                    self.on_play_error(&msg);
                }
            }
            Resp::PlayingAs { generation, song, .. } => {
                if generation == self.generation {
                    self.playing_as = song;
                }
            }
            Resp::Radio { tracks, smart: false, ask, .. } => {
                if self.radio_pending == Some(ask) {
                    self.radio_pending = None;
                    self.add_radio(tracks);
                }
            }
            Resp::RadioFailed { ask } => {
                self.radio_pending.take_if(|p| *p == ask);
            }
            other => return Some(other),
        }
        None
    }

    fn add_radio(&mut self, tracks: Vec<Track>) {
        let before = self.queue.len();
        for t in tracks {
            if !self.hides(&t) && !self.queue.iter().any(|e| e.track.id == t.id) {
                let entry = self.entry(t, Origin::Radio);
                self.queue.push(entry);
            }
        }
        if self.queue.len() == before {
            return;
        }
        self.notes.push(Note::Queue);
        if std::mem::take(&mut self.ended) {
            self.next();
        } else if !self.loading {
            self.prefetch();
        }
    }

    fn on_play_error(&mut self, msg: &str) {
        // Where it was to start, for Play to try again from there.
        self.hold(self.from);
        let title = self.current().map(|t| t.title.clone()).unwrap_or_default();
        let has_next = self.following().is_some_and(|i| self.index != Some(i));
        // The account or the connection is what's wrong: the next song would fail too.
        let blocked = {
            let m = msg.to_ascii_lowercase();
            m.contains("premium") || m.contains("sign in") || msg == crate::tr!("backend-unreachable") || msg == crate::tr!("backend-connection-refused") || msg == crate::tr!("backend-connection-refused-signed-out")
        };
        if has_next && !blocked && self.skips < MAX_SKIPS {
            self.skips += 1;
            self.notes.push(Note::Say(crate::tr!("status-skipped-track", title = title.as_str(), reason = msg)));
            self.next();
        } else {
            self.skips = 0;
            self.notes.push(Note::Say(crate::tr!("status-track-failed", title = title.as_str(), reason = msg)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(songs: &[(&str, Origin)]) -> Vec<Entry> {
        songs.iter().map(|(id, origin)| Entry { uid: 0, track: Track { id: (*id).into(), ..Default::default() }, origin: *origin }).collect()
    }

    fn ids(queue: &[Entry]) -> Vec<&str> {
        queue.iter().map(|e| e.track.id.as_str()).collect()
    }

    #[test]
    fn explicit_songs_go_but_for_the_one_playing() {
        let mut q = queue(&[("a", Origin::List), ("B", Origin::List), ("C", Origin::List), ("d", Origin::Added), ("E", Origin::Radio)]);
        for e in &mut q {
            e.track.explicit = e.track.id.chars().all(char::is_uppercase);
        }
        let tracks: Vec<_> = q.iter().map(|e| e.track.clone()).collect();
        assert_eq!(drop_explicit(&mut q, 2), 1);
        assert_eq!(ids(&q), ["a", "C", "d"]);
        // The one picked, or the next that's left, or the last.
        let at = |i| clean(tracks.clone(), Some(i)).1;
        assert_eq!((at(0), at(1), at(3), at(4)), (Some(0), Some(1), Some(1), Some(1)));
        assert_eq!(clean(tracks[1..3].to_vec(), Some(1)).0.len(), 0);
    }

    #[test]
    fn an_added_song_goes_ahead_of_the_radio() {
        use Origin::{Added, List, Radio};
        let q = queue(&[("a", List), ("b", List), ("c", Added), ("r", Radio), ("s", Radio)]);
        assert_eq!(place(&q, 0, false), 3);
        assert_eq!(place(&q, 0, true), 1);
        // In the radio already: after what's been added since, never before the song playing.
        assert_eq!(place(&q, 3, false), 4);
        assert_eq!(place(&q, 4, false), 5);
    }

    fn numbered(songs: &[(&str, u64, Origin)]) -> Vec<Entry> {
        songs.iter().map(|(id, uid, origin)| Entry { uid: *uid, track: Track { id: (*id).into(), ..Default::default() }, origin: *origin }).collect()
    }

    #[test]
    fn shuffled_a_list_starts_with_the_song_chosen_and_has_them_all() {
        use Origin::List;
        let list = || queue(&[("1", List), ("2", List), ("3", List), ("4", List)]);
        let (q, at) = arranged(list(), Some(2), true);
        assert_eq!((ids(&q)[0], at), ("3", 0));
        for from in [Some(2), None] {
            let (q, _) = arranged(list(), from, true);
            let mut all = ids(&q);
            all.sort_unstable();
            assert_eq!(all, ["1", "2", "3", "4"]);
        }
        let (q, at) = arranged(list(), Some(2), false);
        assert_eq!((ids(&q), at), (vec!["1", "2", "3", "4"], 2));
    }

    #[test]
    fn shuffle_moves_only_the_lists_songs_to_come() {
        use Origin::{Added, List, Radio};
        let mut q = queue(&[("1", List), ("2", List), ("x", Added), ("3", List), ("4", List), ("r", Radio)]);
        shuffle_rest(&mut q, 1);
        let mut now = ids(&q);
        assert_eq!((&now[..3], now[5]), (&["1", "2", "x"][..], "r"));
        now[3..5].sort_unstable();
        assert_eq!(now[3..5], ["3", "4"]);
        // The last song: nothing to shuffle.
        shuffle_rest(&mut q, 5);
    }

    #[test]
    fn shuffle_off_goes_on_from_the_song_playing() {
        use Origin::{Added, List, Radio};
        let songs = [("3", 3, List), ("x", 9, Added), ("2", 2, List), ("y", 10, Added), ("4", 4, List), ("1", 1, List), ("z", 11, Added), ("r", 12, Radio)];
        let (q, at) = unshuffled(numbered(&songs), 2);
        assert_eq!((ids(&q), at), (vec!["1", "x", "2", "y", "3", "4", "z", "r"], 2));
        // On an added song, from the list's song before it.
        let (q, at) = unshuffled(numbered(&songs), 1);
        assert_eq!((ids(&q), at), (vec!["1", "2", "3", "x", "4", "y", "z", "r"], 3));
        let (q, at) = unshuffled(numbered(&[("x", 9, Added), ("2", 2, List), ("1", 1, List)]), 0);
        assert_eq!((ids(&q), at), (vec!["x", "1", "2"], 0));
    }

    #[test]
    fn a_saved_queue_comes_back_as_it_was() {
        use Origin::{Added, List, Radio};
        let dir = std::env::temp_dir().join(format!("aeri-saved-queue-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(Saved::load(&dir).is_none());
        let queue = numbered(&[("b", 2, List), ("x", 9, Added), ("a", 1, List), ("r", 10, Radio)]);
        Saved { queue: Cow::Borrowed(&queue), index: 1, position_ms: 61_500, station: true }.save(&dir);
        let back = Saved::load(&dir).unwrap();
        let kept: Vec<_> = back.queue.iter().map(|e| (e.track.id.as_str(), e.uid, e.origin)).collect();
        assert_eq!(kept, [("b", 2, List), ("x", 9, Added), ("a", 1, List), ("r", 10, Radio)]);
        assert_eq!((back.index, back.position_ms, back.station), (1, 61_500, true));
        // A place that isn't in the queue, or a file that isn't one: start without.
        Saved { queue: Cow::Borrowed(&queue), index: 4, position_ms: 0, station: false }.save(&dir);
        assert!(Saved::load(&dir).is_none());
        std::fs::write(Saved::file(&dir), "{").unwrap();
        assert!(Saved::load(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_list_keeps_the_added_songs_not_yet_heard() {
        use Origin::{Added, List, Radio};
        let old = || queue(&[("heard", Added), ("a", List), ("x", Added), ("b", List), ("y", Added), ("r", Radio)]);
        let list = || queue(&[("1", List), ("2", List), ("3", List)]);
        assert_eq!(ids(&replaced(old(), Some(1), list(), 1)), ["1", "2", "x", "y", "3"]);
        // One of them chosen outright plays once.
        assert_eq!(ids(&replaced(old(), Some(1), queue(&[("x", List)]), 0)), ["x", "y"]);
        assert_eq!(ids(&replaced(Vec::new(), None, list(), 0)), ["1", "2", "3"]);
    }
}
