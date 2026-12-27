//! Last.fm and ListenBrainz: connecting them, and telling them what's played. A song
//! counts once it has played half its length or 4 minutes, from 30 seconds long.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use wxdragon::prelude::*;

use super::player::Player;
use super::playlists::{buttons, finish, titled};
use crate::backend::Backend;
use crate::{lastfm, listenbrainz};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Service {
    LastFm,
    ListenBrainz,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Self::LastFm => "Last.fm",
            Self::ListenBrainz => "ListenBrainz",
        }
    }

    /// The account that's connected.
    pub fn user(self) -> Option<String> {
        match self {
            Self::LastFm => lastfm::user(),
            Self::ListenBrainz => listenbrainz::user(),
        }
    }
}

/// What a listener types to connect ListenBrainz.
pub struct Login {
    token: String,
    server: String,
}

/// How connecting went, with which try it was: only the last one's failure is told.
type Outcome = (Service, u64, Result<String, String>);

#[derive(Default)]
pub struct Scrobbles {
    /// Who's connected as far as the listener has been told: Last.fm, ListenBrainz.
    users: [Option<String>; 2],
    outcomes: Arc<Mutex<Vec<Outcome>>>,
    tries: u64,
    /// The play they last heard about, and whether it has counted.
    sent: Option<(u64, bool)>,
}

/// Whether a song that's `at` in has played enough to count.
fn due(at: Duration, length: Duration) -> bool {
    length >= Duration::from_secs(30) && at >= (length / 2).min(Duration::from_secs(240))
}

impl Scrobbles {
    /// Loads who's connected, and the plays that couldn't be sent yet.
    pub fn new(backend: &Backend) -> Self {
        lastfm::init(backend.data_dir());
        listenbrainz::init(backend.data_dir());
        Self { users: [lastfm::user(), listenbrainz::user()], ..Default::default() }
    }

    /// Opens Last.fm's page for the listener to allow this app, and waits for that. Asked
    /// for again, as the page may have been closed, it opens another.
    pub fn connect_lastfm(&mut self, backend: &Backend) {
        let http = backend.http();
        self.connect(backend, Service::LastFm, async move { lastfm::sign_in(&http).await });
    }

    pub fn connect_listenbrainz(&mut self, backend: &Backend, login: Login) {
        let http = backend.http();
        self.connect(backend, Service::ListenBrainz, async move { listenbrainz::connect(&http, &login.server, &login.token).await });
    }

    fn connect(&mut self, backend: &Backend, service: Service, work: impl Future<Output = anyhow::Result<String>> + Send + 'static) {
        self.tries += 1;
        let (outcomes, tried, waker) = (self.outcomes.clone(), self.tries, backend.clone());
        backend.spawn(async move {
            let outcome = work.await.map_err(|e| format!("{e:#}"));
            outcomes.lock().unwrap().push((service, tried, outcome));
            waker.wake();
        });
    }

    pub fn disconnect(&mut self, service: Service) {
        match service {
            Service::LastFm => lastfm::sign_out(),
            Service::ListenBrainz => listenbrainz::sign_out(),
        }
        self.users[service as usize] = None;
    }

    /// What there is to say about connecting, after which the Accounts menu has changed.
    pub fn news(&mut self) -> Vec<String> {
        let mut news = Vec::new();
        for (service, tried, outcome) in std::mem::take(&mut *self.outcomes.lock().unwrap()) {
            match outcome {
                Ok(user) => {
                    news.push(crate::tr!("wx-connected", service = service.name(), name = user.as_str()));
                    // The song playing is told to it, unless the other has it already.
                    if self.users.iter().all(Option::is_none) {
                        self.sent = None;
                    }
                    self.users[service as usize] = Some(user);
                }
                Err(e) if tried == self.tries => news.push(format!("{}: {e}", service.name())),
                Err(_) => {}
            }
        }
        // Turned down by the service since: its sign-in has run out or was taken back.
        for service in [Service::LastFm, Service::ListenBrainz] {
            if service.user().is_none() && self.users[service as usize].take().is_some() {
                news.push(crate::tr!("wx-disconnected-by", service = service.name()));
            }
        }
        news
    }

    /// Tells them what's playing now, and once it counts.
    pub fn sync(&mut self, backend: &Backend, player: &Player) {
        if self.users.iter().all(Option::is_none) || !player.playing() || player.loading() {
            return;
        }
        let (Some(t), at, length) = (player.heard(), player.position(), player.duration().unwrap_or_default()) else { return };
        let Some(artist) = t.artists.first().map(|a| a.name.clone()).filter(|a| !a.is_empty()) else { return };
        let play = player.generation();
        let new = self.sent.is_none_or(|(sent, _)| sent != play);
        let due = due(at, length);
        if !new && (!due || self.sent == Some((play, true))) {
            return;
        }
        // One that starts past the mark was picked up again, and counted when it got there.
        self.sent = Some((play, due));
        let song = lastfm::Scrobble {
            artist,
            track: crate::lyrics::scrobble_title(&t.title),
            album: t.album.as_ref().map(|a| a.name.clone()),
            duration: (!length.is_zero()).then_some(length.as_secs() as u32),
            // When it started.
            timestamp: crate::unix_secs() as i64 - at.as_secs() as i64,
        };
        let listen = listenbrainz::Listen {
            artist: t.artist_line(),
            track: song.track.clone(),
            album: song.album.clone(),
            duration: song.duration,
            timestamp: song.timestamp,
            video_id: t.id.clone(),
        };
        let http = backend.http();
        if self.users[Service::LastFm as usize].is_some() {
            if new {
                backend.spawn(lastfm::now_playing(&http, &song));
            } else {
                backend.spawn(lastfm::scrobble(&http, song));
            }
        }
        if self.users[Service::ListenBrainz as usize].is_some() {
            if new {
                backend.spawn(listenbrainz::now_playing(&http, &listen));
            } else {
                backend.spawn(listenbrainz::listen(&http, listen));
            }
        }
    }
}

/// Asks for a ListenBrainz token.
pub fn ask(parent: &Frame) -> Option<Login> {
    let dialog = Dialog::builder(parent, &titled(&crate::tr!("wx-title-connect", service = Service::ListenBrainz.name()))).build();
    let panel = Panel::builder(&dialog).build();
    let sizer = BoxSizer::builder(Orientation::Vertical).build();
    // Each field takes its name from the label before it.
    let field = |label: &str| {
        sizer.add(&StaticText::builder(&panel).with_label(label).build(), 0, SizerFlag::All, 6);
        let field = TextCtrl::builder(&panel).with_size(Size::new(420, -1)).build();
        sizer.add(&field, 0, SizerFlag::Expand | SizerFlag::All, 6);
        field
    };
    let token = field(crate::tr!("wx-listenbrainz-token"));
    let page = Button::builder(&panel).with_label(crate::tr!("wx-listenbrainz-page")).build();
    sizer.add(&page, 0, SizerFlag::All, 6);
    page.on_click(|_| {
        launch_default_browser("https://listenbrainz.org/settings/", BrowserLaunchFlags::Default);
    });
    let server = field(crate::tr!("wx-listenbrainz-server"));
    if let Some(connected) = listenbrainz::server() {
        server.set_value(&connected);
    }
    let ok = buttons(&panel, &sizer, crate::tr!("settings-connect"));
    finish(&dialog, &panel, sizer);
    token.set_focus();
    // The dialog stays open until there's a token.
    ok.on_click(move |e| {
        let typed = !token.get_value().trim().is_empty();
        e.event.event.skip(typed);
        if typed {
            return;
        }
        MessageDialog::builder(&dialog, crate::tr!("wx-token-needed"), &titled(crate::tr!("wx-title-token-needed"))).with_style(MessageDialogStyle::OK).build().show_modal();
        token.set_focus();
    });
    let login = (dialog.show_modal() == ID_OK).then(|| Login { token: token.get_value().trim().to_owned(), server: server.get_value().trim().to_owned() });
    dialog.destroy();
    login
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_counts_at_half_or_four_minutes() {
        let due = |at, length| super::due(Duration::from_secs(at), Duration::from_secs(length));
        assert_eq!((due(99, 200), due(100, 200)), (false, true));
        assert_eq!((due(239, 3600), due(240, 3600)), (false, true));
        // Too short, or not known.
        assert_eq!((due(29, 29), due(300, 0)), (false, false));
    }
}
