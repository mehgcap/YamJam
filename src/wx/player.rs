//! What plays, and what plays after it: the queue, the songs YouTube Music adds to its end,
//! and starting over when a song breaks off.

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
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Origin {
    /// With the list it was played from.
    List,
    /// The listener queued it.
    Added,
    /// It's like the songs before it, for when they run out.
    Radio,
}

pub struct Entry {
    /// Its own, as a song can be queued twice.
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

pub struct Player {
    backend: Backend,
    audio: AudioHandle,
    media: Option<Media>,
    pub queue: Vec<Entry>,
    pub index: Option<usize>,
    uids: u64,
    generation: u64,
    /// The song asked for hasn't started yet.
    loading: bool,
    /// Nothing is loaded: Play starts the current song from here.
    resume_at: Option<Duration>,
    /// The queue ran out, and plays on should more songs come.
    ended: bool,
    recoveries: u32,
    skips: u32,
    radio_asks: u64,
    radio_pending: Option<u64>,
    autoplay: bool,
    play_songs: bool,
    pub notes: Vec<Note>,
}

impl Player {
    pub fn new(backend: Backend, audio: AudioHandle, media: Option<Media>, autoplay: bool, play_songs: bool) -> Self {
        Self {
            backend, audio, media, autoplay, play_songs,
            queue: Vec::new(), index: None, uids: 0, generation: 0, loading: false, resume_at: None, ended: false,
            recoveries: 0, skips: 0, radio_asks: 0, radio_pending: None, notes: Vec::new(),
        }
    }

    pub fn current(&self) -> Option<&Track> {
        self.queue.get(self.index?).map(|e| &e.track)
    }

    pub fn playing(&self) -> bool {
        self.audio.status.playing.load(Ordering::Relaxed)
    }

    pub fn loading(&self) -> bool {
        self.loading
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
        if at >= tracks.len() {
            return;
        }
        let list = tracks.into_iter().map(|t| self.entry(t, Origin::List)).collect();
        self.queue = replaced(std::mem::take(&mut self.queue), self.index, list, at);
        self.index = Some(at);
        self.radio_pending = None;
        self.play_current();
    }

    /// Play `track`, and songs like it. They're asked for here, as at the queue's end they
    /// would be like the last song the listener added.
    pub fn play_radio(&mut self, track: Track) {
        self.play(vec![track.clone()], 0);
        self.ask_radio(track);
    }

    pub fn play_index(&mut self, at: usize) {
        if at < self.queue.len() {
            self.index = Some(at);
            self.play_current();
        }
    }

    /// Queue `track`: after the song playing (`next`), or after all but the radio's songs.
    pub fn enqueue(&mut self, track: Track, next: bool) {
        let Some(index) = self.index else { return self.play(vec![track], 0) };
        let entry = self.entry(track, Origin::Added);
        let at = place(&self.queue, index, next);
        self.queue.insert(at, entry);
        self.notes.push(Note::Queue);
        if std::mem::take(&mut self.ended) {
            self.next();
        }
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
        self.recoveries = 0;
        self.start(Duration::ZERO, true);
    }

    /// `report`: it's a new play for the account's history, not one picked up again.
    fn start(&mut self, at: Duration, report: bool) {
        let Some(track) = self.current().cloned() else { return };
        self.generation += 1;
        self.loading = true;
        self.resume_at = None;
        self.ended = false;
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
        if !self.autoplay || self.radio_pending.is_some() || self.index.is_none_or(|i| i + 1 < self.queue.len()) {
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
        match self.index {
            Some(i) if i + 1 < self.queue.len() => self.play_index(i + 1),
            Some(_) => {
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
                if self.recoveries == 0 && let Some(t) = self.current().cloned() {
                    self.notes.push(Note::Started(t));
                }
                self.prefetch();
            }
            AudioEvent::Finished { generation } if generation == self.generation => match self.index {
                Some(i) if i + 1 < self.queue.len() => self.play_index(i + 1),
                _ => {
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
        let Some(t) = self.index.and_then(|i| self.queue.get(i + 1)).map(|e| &e.track) else { return };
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
            if !self.queue.iter().any(|e| e.track.id == t.id) {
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
        self.hold(Duration::ZERO);
        let title = self.current().map(|t| t.title.clone()).unwrap_or_default();
        let has_next = self.index.is_some_and(|i| i + 1 < self.queue.len());
        // The account or the connection is what's wrong: the next song would fail too.
        let blocked = {
            let m = msg.to_ascii_lowercase();
            m.contains("premium") || m.contains("sign in") || msg == crate::tr!("backend-connection-refused") || msg == crate::tr!("backend-connection-refused-signed-out")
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
    fn an_added_song_goes_ahead_of_the_radio() {
        use Origin::{Added, List, Radio};
        let q = queue(&[("a", List), ("b", List), ("c", Added), ("r", Radio), ("s", Radio)]);
        assert_eq!(place(&q, 0, false), 3);
        assert_eq!(place(&q, 0, true), 1);
        // In the radio already: after what's been added since, never before the song playing.
        assert_eq!(place(&q, 3, false), 4);
        assert_eq!(place(&q, 4, false), 5);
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
