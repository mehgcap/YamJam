//! The window: a tab for each part of YouTube Music, each a list, with a menu bar that has
//! every command and its keys. Enter plays an album or playlist, and Ctrl+Enter shows its
//! songs. What's opened, an artist or a category too, shows in the same tab, and Back returns to the row it was opened from.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use live_region::{Priority, announce_with_priority, set_live_region};
use quiet_list::{QuietList, Select};
use souvlaki::MediaControlEvent;
use wx_utils::shortcuts::KeyChord;
use wxdragon::event::WindowEventData;
use wxdragon::id::ID_EXIT;
use wxdragon::menus::menu::MenuBuilder;
use wxdragon::prelude::*;

use super::about;
use super::keys::{self, Keys};
use super::lyrics::{self, Sheet};
use super::player::{Note, Player, Repeat, Saved};
use super::playlists::{self, Details, Edits};
use super::rows::{self, Row};
use super::scrobble::{self, Scrobbles, Service};
use super::settings::{self, Choices};
use super::{Core, Original, Settings, links, updates, wake};
use crate::audio::AudioEvent;
use crate::backend::{ArtistPage, Backend, Channels, Collection, LinkTo, LinkUse, PlaylistChange, Req, Resp, SearchResults, SearchSection};
use crate::lyrics::{LyricsSet, Sync};
use crate::model::{Card, Link, Shelf, Target, Track};
use crate::ytm::{Duplicates, Scope, SongRating};

/// Pages of Home asked for: each has a few more shelves.
const HOME_PAGES: u32 = 6;
const VOLUME_STEP: f32 = 0.05;
pub const SEEK_STEP: i64 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tab {
    ForYou,
    Mixes,
    Suggestions,
    Explore,
    Moods,
    Playlists,
    Albums,
    Artists,
    History,
    Queue,
    Search,
}

impl Tab {
    /// In the order of the tabs, and of Ctrl+1 to Ctrl+9 and Ctrl+0. Search has Ctrl+F.
    pub const ALL: [Self; 11] =
        [Self::ForYou, Self::Mixes, Self::Suggestions, Self::Explore, Self::Moods, Self::Playlists, Self::Albums, Self::Artists, Self::History, Self::Queue, Self::Search];
    const HOME: [Self; 3] = [Self::ForYou, Self::Mixes, Self::Suggestions];
    const LIBRARY: [Self; 3] = [Self::Playlists, Self::Albums, Self::Artists];

    pub fn title(self) -> &'static str {
        match self {
            Self::ForYou => crate::tr!("wx-tab-for-you"),
            Self::Mixes => crate::tr!("wx-tab-mixes"),
            Self::Suggestions => crate::tr!("wx-tab-suggestions"),
            Self::Explore => crate::tr!("wx-tab-explore"),
            Self::Moods => crate::tr!("wx-tab-moods"),
            Self::Playlists => crate::tr!("wx-tab-playlists"),
            Self::Albums => crate::tr!("wx-tab-albums"),
            Self::Artists => crate::tr!("wx-tab-artists"),
            Self::History => crate::tr!("wx-tab-history"),
            Self::Queue => crate::tr!("wx-tab-queue"),
            Self::Search => crate::tr!("wx-tab-search"),
        }
    }

    fn source(self) -> Source {
        match self {
            Self::ForYou | Self::Mixes | Self::Suggestions => Source::Home,
            Self::Explore | Self::Moods => Source::Explore,
            Self::Playlists | Self::Albums | Self::Artists => Source::Library,
            Self::History => Source::History,
            Self::Queue | Self::Search => Source::None,
        }
    }

    fn at(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::ForYou)
    }
}

/// What fills a tab: some share one answer.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Source {
    Home,
    Explore,
    Library,
    History,
    None,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum OwnUse {
    Edit,
    Delete,
    Unsave,
}

/// Where all of an album's or playlist's songs go.
#[derive(Clone, PartialEq, Debug)]
enum SongsFor {
    Queue { next: bool },
    Playlist(String),
    NewPlaylist(Details),
}

/// What goes in a playlist.
#[derive(Clone, Debug)]
enum Adding {
    Song(Track),
    /// All the songs of an album or playlist, with its name.
    All(Target, String),
}

impl Adding {
    fn name(&self) -> String {
        match self {
            Adding::Song(track) => song_by(track),
            Adding::All(_, title) => title.clone(),
        }
    }
}

/// Songs on their way to a playlist.
struct Sent {
    playlist: String,
    tracks: Vec<Track>,
    /// The album or playlist they're all of, if they are.
    from: Option<String>,
}

/// What a request on its way is for.
#[derive(Clone, PartialEq, Debug)]
enum Load {
    Source(Source),
    Collection(Tab),
    /// A playlist's songs once more, for the open page with this id.
    Again(u64),
    /// A playlist to change, delete or take out of the library, which says whether it's the
    /// listener's own.
    Own(OwnUse),
    /// An album's or playlist's songs, for more than its page.
    Songs(SongsFor),
    /// An album or playlist, with its name, on its way to the library.
    Save(Target, String),
    /// An artist's page (by its id), for subscribing or not.
    Subscribe(String, bool),
    Artist(Tab, String),
    Mood(Tab, String),
    Search(String),
}

impl Load {
    /// The tab it opens a page in, or the search's.
    fn tab(&self) -> Option<Tab> {
        match self {
            Load::Source(_) | Load::Again(_) | Load::Own(_) | Load::Songs(_) | Load::Save(..) | Load::Subscribe(..) => None,
            Load::Collection(tab) | Load::Artist(tab, _) | Load::Mood(tab, _) => Some(*tab),
            Load::Search(_) => Some(Tab::Search),
        }
    }
}

/// A list as it's shown: a tab's own, or a page opened from it.
struct View {
    id: u64,
    title: String,
    /// All of them, with the explicit songs too.
    all: Vec<Row>,
    /// Those the list shows.
    rows: Vec<Row>,
    keys: Vec<u64>,
    /// The row to come back to.
    selected: Option<u64>,
    /// The playlist load its next songs come with.
    load: u64,
    artist: Option<ArtistPage>,
    /// The playlist it shows, with which entry each song is.
    list: Option<Collection>,
    /// All of its songs are in.
    whole: bool,
    /// The album it shows.
    album: Option<String>,
}

impl View {
    /// The playlist it shows, if that's the listener's own to change.
    fn own_list(&mut self) -> Option<&mut Collection> {
        self.list.as_mut().filter(|c| c.owned && playlists::made_by_people(&c.id))
    }

    fn shows_list(&self, id: &str) -> bool {
        self.list.as_ref().is_some_and(|c| c.id == id)
    }
}

/// A dialog for `ask` to show.
enum Ask {
    /// To sign in, at the start or once Google has ended the last sign-in.
    SignIn { expired: bool },
    /// Which link to open.
    Link,
    /// The token to connect ListenBrainz with.
    ListenBrainz,
    /// Which playlist it goes to.
    Add(Adding),
    /// For a new playlist, with something in it or not.
    New(Option<Adding>),
    Edit { id: String, now: Details },
    Delete { id: String, title: String },
    /// The song is in the playlist already.
    Twice { id: String, title: String, track: Track },
}

struct Page {
    list: Rc<QuietList<u64>>,
    /// The tab's own list first, then the pages opened from it.
    views: Vec<View>,
}

/// What the listener asked for, from a menu, a key or a list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    Pump,
    Tick,
    TabShown(Tab),
    GoTab(Tab),
    Find,
    SearchNow,
    Open,
    OpenList,
    PlayNext,
    AddQueue,
    Remove,
    StartRadio,
    Like,
    GoArtist,
    GoAlbum,
    Back,
    Section(bool),
    Refresh,
    SignIn,
    PlayPause,
    Next,
    Previous,
    Seek(i64),
    Volume(bool),
    NowPlaying,
    LikePlaying,
    ToggleAnnounce,
    Shuffle,
    Repeat,
    Lyrics,
    /// By its place in the account's channels.
    Channel(usize),
    /// Asked about first (see `sure_to_sign_out`).
    SignOut,
    /// Shown by the menu itself (see `show_settings`).
    Settings,
    CheckUpdates,
    NewPlaylist,
    AddToPlaylist,
    /// In a playlist: up, or down.
    Move(bool),
    EditPlaylist,
    DeletePlaylist,
    /// Save to the library or take out of it; for an artist, subscribe or unsubscribe.
    Keep,
    Dislike,
    DislikePlaying,
    OpenLink,
    Connect(Service),
    Disconnect(Service),
    /// These are carried out by the menu itself (see `choose`).
    Keys,
    About,
    ReportProblem,
}

const FIRST_ID: Id = ID_HIGHEST + 100;
const FIRST_TAB_ID: Id = FIRST_ID + 100;
const FIRST_CHANNEL_ID: Id = FIRST_TAB_ID + 100;
/// The Accounts menu's place in the menu bar.
const ACCOUNTS_AT: usize = 4;

/// The commands with a menu item, whose place here is their id's.
const MENU: [Cmd; 44] = [
    Cmd::SignIn,
    Cmd::Refresh,
    Cmd::PlayPause,
    Cmd::Next,
    Cmd::Previous,
    Cmd::Volume(true),
    Cmd::Volume(false),
    Cmd::NowPlaying,
    Cmd::LikePlaying,
    Cmd::ToggleAnnounce,
    Cmd::Open,
    Cmd::OpenList,
    Cmd::PlayNext,
    Cmd::AddQueue,
    Cmd::Remove,
    Cmd::StartRadio,
    Cmd::Like,
    Cmd::GoArtist,
    Cmd::GoAlbum,
    Cmd::Back,
    Cmd::Find,
    Cmd::Shuffle,
    Cmd::Repeat,
    Cmd::SignOut,
    Cmd::Lyrics,
    Cmd::Settings,
    Cmd::CheckUpdates,
    Cmd::NewPlaylist,
    Cmd::AddToPlaylist,
    Cmd::Move(true),
    Cmd::Move(false),
    Cmd::EditPlaylist,
    Cmd::DeletePlaylist,
    Cmd::Keep,
    Cmd::Dislike,
    Cmd::DislikePlaying,
    Cmd::OpenLink,
    Cmd::Connect(Service::LastFm),
    Cmd::Disconnect(Service::LastFm),
    Cmd::Connect(Service::ListenBrainz),
    Cmd::Disconnect(Service::ListenBrainz),
    Cmd::Keys,
    Cmd::About,
    Cmd::ReportProblem,
];

fn id_of(cmd: Cmd) -> Id {
    if let Cmd::GoTab(tab) = cmd {
        return FIRST_TAB_ID + tab as Id;
    }
    MENU.iter().position(|c| *c == cmd).map_or(ID_ANY as Id, |i| FIRST_ID + i as Id)
}

fn cmd_of(id: Id) -> Option<Cmd> {
    if id >= FIRST_CHANNEL_ID {
        return usize::try_from(id - FIRST_CHANNEL_ID).ok().map(Cmd::Channel);
    }
    if id >= FIRST_TAB_ID {
        return Tab::ALL.get((id - FIRST_TAB_ID) as usize).map(|t| Cmd::GoTab(*t));
    }
    MENU.get(usize::try_from(id - FIRST_ID).ok()?).copied()
}

/// The app's state behind a queue of commands: a control can call back while a command is
/// being carried out (showing a tab says which one is shown), and that one then waits.
struct Shell {
    app: RefCell<App>,
    inbox: RefCell<VecDeque<Cmd>>,
}

impl Shell {
    fn send(&self, cmd: Cmd) {
        // One of these does for all that have come since.
        if !(matches!(cmd, Cmd::Pump | Cmd::Tick) && self.inbox.borrow().contains(&cmd)) {
            self.inbox.borrow_mut().push_back(cmd);
        }
        if let Ok(mut app) = self.app.try_borrow_mut() {
            loop {
                let next = self.inbox.borrow_mut().pop_front();
                let Some(cmd) = next else { break };
                app.run(cmd);
            }
        }
    }
}

thread_local! {
    static SHELL: RefCell<Option<Rc<Shell>>> = const { RefCell::new(None) };
    static TIMER: RefCell<Option<Timer<Frame>>> = const { RefCell::new(None) };
}

fn send(cmd: Cmd) {
    let shell = SHELL.with(|s| s.borrow().clone());
    if let Some(shell) = shell {
        shell.send(cmd);
    }
}

/// Takes what the background threads have sent.
pub fn pump() {
    send(Cmd::Pump);
}

struct App {
    backend: Backend,
    audio: crate::audio::AudioHandle,
    responses: crossbeam_channel::Receiver<Resp>,
    events: crossbeam_channel::Receiver<AudioEvent>,
    media: crossbeam_channel::Receiver<MediaControlEvent>,
    player: Player,
    scrobbles: Scrobbles,
    /// The queue has changed since it was saved.
    unsaved: bool,
    settings: Settings,
    /// The Settings dialog's, as they are now.
    choices: Choices,
    /// Of the original's settings, for `choices` to go by.
    original: Original,
    /// The original's lyrics settings: which source goes first, and their timing.
    lyric_prefs: crate::ui::LyricPrefs,
    /// The song whose lyrics are on their way.
    lyrics_for: Option<Track>,
    /// Lyrics for `show_lyrics` to show.
    sheet: Option<Sheet>,
    frame: Frame,
    announcer: StaticText,
    notebook: Notebook,
    field: TextCtrl,
    pages: Vec<Page>,
    tab: Tab,
    logged_in: bool,
    /// The account's name, once it's known.
    account: Option<String>,
    /// The account was just signed in to: its name is said when it comes.
    name_account: bool,
    /// The account's channels, once they're known.
    channels: Option<Channels>,
    /// The channel on its way to being used.
    switching_to: Option<String>,
    /// The Accounts menu was open when it was to change.
    accounts_stale: bool,
    signing_in: Arc<AtomicBool>,
    /// The listener chose to sign out: nothing to offer signing in again for.
    signing_out: bool,
    /// Google ended the sign-in: a new one is to be offered, once no dialog or menu is open.
    expired: bool,
    /// Told apart by number, for what fails or comes late.
    loads: HashMap<u64, Load>,
    ids: u64,
    /// Sources asked for already.
    asked: Vec<Source>,
    home: Vec<Shelf>,
    home_pages: u32,
    home_videos: bool,
    hl: &'static str,
    results: Option<SearchResults>,
    /// The library's playlists, albums and artists, once they're in (as `Tab::LIBRARY`).
    library: [Option<Vec<Card>>; 3],
    /// Artists being subscribed to or not, by what that takes: their page's id and name.
    subscribing: HashMap<String, (String, String)>,
    /// The song to put in one of them, once they are.
    adding: Option<Adding>,
    /// Songs on their way to a playlist, by its id.
    sent: Vec<Sent>,
    /// Playlists' new names and descriptions on their way.
    changing: HashMap<String, Details>,
    edits: Edits,
    /// Songs rated here lately, which YouTube Music may not say yet, by video id.
    rated: HashMap<String, (SongRating, Instant)>,
    /// The song whose rating was asked for, to like it (or not: dislike it).
    rating: Option<(u64, Track, bool)>,
    /// What to call the songs being rated, by every id the answer may come with.
    rating_names: HashMap<String, String>,
    /// The songs in Liked Music, as far as it's been loaded.
    listed: Listed,
    /// Songs whose like is on its way.
    liking: Vec<Track>,
    /// The last link to open, while what it stands for is looked up.
    link: Option<crate::link::Link>,
    /// The playlist a song went to last, where the next choice starts.
    last_playlist: Option<String>,
    /// For `ask` to show, one after another.
    asks: VecDeque<Ask>,
    asking: bool,
    status: String,
    /// The window's title.
    title: String,
}

/// Builds the window and starts loading.
pub fn open(core: Core, original: Original, settings: Settings) {
    let Core { backend, audio, responses, events } = core;
    let frame = Frame::builder().with_title(crate::tr!("wx-app-name")).with_size(Size::new(900, 640)).build();
    let panel = Panel::builder(&frame).build();
    // Says what happens in the background, and shows the last of it.
    let announcer = StaticText::builder(&panel).with_label("").build();
    set_live_region(&announcer);
    let notebook = Notebook::builder(&panel).build();
    let mut field = None;
    let pages: Vec<Page> = Tab::ALL
        .into_iter()
        .map(|tab| {
            let page = Panel::builder(&notebook).build();
            let sizer = BoxSizer::builder(Orientation::Vertical).build();
            let mut name = tab.title();
            if tab == Tab::Search {
                let label = StaticText::builder(&page).with_label(crate::tr!("wx-search-field")).build();
                let text = TextCtrl::builder(&page).with_style(TextCtrlStyle::ProcessEnter).build();
                text.on_text_enter(|_| send(Cmd::SearchNow));
                sizer.add(&label, 0, SizerFlag::All, 4);
                sizer.add(&text, 0, SizerFlag::Expand | SizerFlag::All, 4);
                field = Some(text);
                name = crate::tr!("wx-results");
            }
            let label = StaticText::builder(&page).with_label(name).build();
            sizer.add(&label, 0, SizerFlag::All, 4);
            let list = Rc::new(QuietList::new(&page, name));
            #[cfg(target_os = "linux")]
            super::gtk::name_list(&*list, name);
            sizer.add(&*list, 1, SizerFlag::Expand | SizerFlag::All, 4);
            page.set_sizer(sizer, true);
            bind_list(&list);
            notebook.add_page(&page, tab.title(), tab == Tab::ForYou, None);
            let first = match tab {
                Tab::Queue => Row::Info(crate::tr!("wx-queue-empty").to_owned()),
                Tab::Search => Row::Info(crate::tr!("wx-search-start").to_owned()),
                _ => Row::Info(crate::tr!("wx-loading").to_owned()),
            };
            let id = Tab::ALL.iter().position(|t| *t == tab).unwrap_or_default() as u64;
            Page { list, views: vec![View { id, title: name.to_owned(), all: vec![first], rows: Vec::new(), keys: Vec::new(), selected: None, load: 0, artist: None, list: None, whole: true, album: None }] }
        })
        .collect();
    let sizer = BoxSizer::builder(Orientation::Vertical).build();
    sizer.add(&notebook, 1, SizerFlag::Expand | SizerFlag::All, 4);
    sizer.add(&announcer, 0, SizerFlag::Expand | SizerFlag::All, 4);
    panel.set_sizer(sizer, true);
    frame.create_status_bar(1, 0, ID_ANY as Id, "status");
    frame.set_menu_bar(menu_bar(&settings));
    let Some(field) = field else { return };

    let (media_tx, media) = crossbeam_channel::unbounded();
    let mut controls = crate::media::Media::new(Some(frame.get_handle()), media_tx, crate::media::Direct::new(audio.clone()), wake);
    controls.set_enabled(true);
    let choices = settings.choices(&original);
    let mut player = Player::new(backend.clone(), audio.clone(), Some(controls), choices.autoplay, choices.hide_explicit, original.on("play_songs", true));
    (player.shuffle, player.repeat) = (settings.shuffle, settings.repeat);

    let lyric_prefs = crate::ui::LyricPrefs::load(&|key| original.get(key).map(str::to_owned));
    crate::lyrics::set_netease_enabled(lyric_prefs.order.iter().any(|(p, on)| p.is_netease() && *on));

    let logged_in = backend.is_logged_in();
    log::info!("signed in: {logged_in}");
    let hl = crate::locale::Locale::from_codes(original.get("content_language"), None).hl;
    let home_videos = original.on("home_videos", false);
    let ids = Tab::ALL.len() as u64;
    let mut app = App {
        scrobbles: Scrobbles::new(&backend), backend, audio, responses, events, media, player, unsaved: false, settings, choices, original, lyric_prefs, lyrics_for: None, sheet: None, frame, announcer, notebook, field, pages,
        tab: Tab::ForYou, logged_in, account: None, name_account: false, channels: None, switching_to: None, accounts_stale: false, signing_in: Arc::default(), signing_out: false, expired: false, loads: HashMap::new(), ids, asked: Vec::new(),
        home: Vec::new(), home_pages: 0, home_videos, hl, results: None, library: [None, None, None], subscribing: HashMap::new(), adding: None, sent: Vec::new(), changing: HashMap::new(), edits: Edits::default(), rated: HashMap::new(), rating: None, rating_names: HashMap::new(), listed: Listed::default(), liking: Vec::new(), link: None, last_playlist: None, asks: VecDeque::new(), asking: false,
        status: String::new(), title: String::new(),
    };
    for tab in Tab::ALL {
        app.show(tab, Select::Start);
    }
    if let Some(saved) = Saved::load(app.backend.data_dir()) {
        app.player.restore(saved);
        app.take_notes();
        app.unsaved = false;
    }
    app.load(Source::Home);
    app.show_accounts();
    if logged_in {
        app.backend.warm_signed_in();
        app.backend.request(Req::Account);
        app.backend.request(Req::Channels);
        // The menus go by what's in it.
        app.load(Source::Library);
    }
    // Most of what's here takes an account, so signing in comes first.
    if !logged_in {
        app.asks.push_back(Ask::SignIn { expired: false });
    }
    let look = app.choices.check_updates && updates::due(app.settings.updates_after);
    if look {
        app.settings.updates_after = updates::next();
        app.settings.save(app.backend.data_dir());
    }
    let shell = Rc::new(Shell { app: RefCell::new(app), inbox: RefCell::default() });
    SHELL.with(|s| *s.borrow_mut() = Some(shell));

    notebook.on_page_changed(|e| {
        if let Some(i) = e.get_selection().and_then(|i| usize::try_from(i).ok()) {
            send(Cmd::TabShown(Tab::at(i)));
        }
        e.base.skip(true);
    });
    // Windows' own tabs do this by themselves.
    #[cfg(target_os = "linux")]
    frame.on_char_hook(move |e| {
        let WindowEventData::Keyboard(key) = &e else { return };
        let turn = key.get_key_code() == Some(WXK_TAB) && key.control_down() && !key.alt_down();
        if turn {
            let (now, count) = (usize::try_from(notebook.selection()).unwrap_or(0), Tab::ALL.len());
            let to = if key.shift_down() { now + count - 1 } else { now + 1 } % count;
            send(Cmd::GoTab(Tab::at(to)));
        }
        e.skip(!turn);
    });
    frame.on_menu(move |e| {
        if e.get_id() == ID_EXIT {
            frame.close(false);
        } else if let Some(cmd) = cmd_of(e.get_id()) {
            choose(&frame, cmd);
        } else {
            e.skip(true);
        }
    });
    frame.on_menu_opened(|e| {
        name_keep_item();
        e.event().skip(true);
    });
    let timer = Timer::new(&frame);
    timer.on_tick(|_| send(Cmd::Tick));
    timer.start(500, false);
    TIMER.with(|t| *t.borrow_mut() = Some(timer));
    frame.on_close(|e| {
        // Nothing may reach the window once it's going.
        TIMER.with(|t| {
            if let Some(t) = t.borrow().as_ref() {
                t.stop();
            }
        });
        let shell = SHELL.with(|s| s.borrow_mut().take());
        if let Some(app) = shell.as_ref().and_then(|s| s.app.try_borrow().ok()) {
            app.save_queue();
            app.audio.send(crate::audio::AudioCmd::Stop);
            app.settings.save(app.backend.data_dir());
        }
        e.skip(true);
    });

    // Dev hook: YTM_BACKGROUND opens it out of the way, for automated runs.
    if std::env::var_os("YTM_BACKGROUND").is_some() {
        frame.move_window(-4000, 0);
    } else {
        frame.centre();
    }
    frame.show(true);
    ship_shape::ui::bring_to_front_after_update(&frame);
    send(Cmd::GoTab(Tab::ForYou));
    // Once the window is up, and one after the other.
    wxdragon::call_after(Box::new(move || {
        ask();
        let frame = SHELL.with(|s| s.borrow().as_ref().and_then(|s| Some(s.app.try_borrow().ok()?.frame)));
        if let Some(frame) = frame.filter(|_| look) {
            updates::check(&frame, false);
        }
    }));
}

/// Carries out a command from a menu or its key. What some ask first is outside of any
/// command, for songs to go on meanwhile.
fn choose(frame: &Frame, cmd: Cmd) {
    match cmd {
        Cmd::Settings => show_settings(),
        Cmd::Keys => show_keys(),
        Cmd::CheckUpdates => updates::check(frame, true),
        Cmd::About => about::show(frame),
        Cmd::ReportProblem => about::report_problem(),
        Cmd::SignOut if !sure_to_sign_out(frame) => {}
        _ => send(cmd),
    }
}

/// The keys a list has: those that never change, and the listener's, of which the menus take
/// most before a list gets them.
fn bind_list(list: &QuietList<u64>) {
    list.on_activate(|| send(Cmd::Open));
    list.on_space(|| send(Cmd::PlayPause));
    list.on_context_menu(context_menu);
    list.on_key_down(|event| {
        let WindowEventData::Keyboard(key) = event else { return false };
        let (control, shift, alt) = (key.control_down(), key.shift_down(), key.alt_down());
        let code = key.get_key_code().unwrap_or(0);
        if let Some(chord) = KeyChord::from_key_code(code, control, alt, shift)
            && let Some(shell) = SHELL.with(|s| s.borrow().clone())
            && let Some((frame, cmd)) = shell.app.try_borrow().ok().and_then(|app| Some((app.frame, app.settings.keys.pressed(&chord)?)))
        {
            choose(&frame, cmd);
            return true;
        }
        let cmd = match (code, control, shift, alt) {
            (WXK_RETURN | WXK_NUMPAD_ENTER, false, false, false) => Cmd::Open,
            (WXK_BACK | WXK_ESCAPE, false, false, false) => Cmd::Back,
            _ => return false,
        };
        send(cmd);
        true
    });
}

/// The selected row's commands. Shown outside of any command: it stays open as long as the
/// listener likes, and songs go on meanwhile.
fn context_menu() {
    let Some(shell) = SHELL.with(|s| s.borrow().clone()) else { return };
    let (mut menu, list) = {
        let Ok(app) = shell.app.try_borrow() else { return };
        let Some(row) = app.selected_row() else { return };
        let mut menu = Menu::builder();
        let own = Own {
            queue: app.tab == Tab::Queue,
            list: app.view().list.as_ref().is_some_and(|c| c.owned && playlists::made_by_people(&c.id)),
            playlist: app.selected_playlist().is_some_and(|(id, _)| app.playlist_title(&id).is_some()),
        };
        for (cmd, label) in row_commands(row, own) {
            menu = menu.append_item(id_of(cmd), label, "");
        }
        if app.keepable().is_some() {
            menu = menu.append_item(id_of(Cmd::Keep), app.keep_label(), "");
        }
        (menu.build(), app.pages[app.tab as usize].list.clone())
    };
    if menu.get_item_count() > 0 {
        list.popup_menu(&mut menu);
    }
}

/// What of the listener's own a row is in, or is.
struct Own {
    queue: bool,
    list: bool,
    playlist: bool,
}

/// The Selected menu says what the command would do to the row it opens on.
fn name_keep_item() {
    let Some(shell) = SHELL.with(|s| s.borrow().clone()) else { return };
    let Ok(app) = shell.app.try_borrow() else { return };
    if let Some(item) = app.frame.get_menu_bar().and_then(|bar| bar.find_item(id_of(Cmd::Keep))) {
        item.set_label(&app.settings.keys.text(Cmd::Keep, app.keep_label()));
    }
}

fn row_commands(row: &Row, own: Own) -> Vec<(Cmd, &'static str)> {
    let queue = own.queue;
    let mut out = Vec::new();
    match row.opens() {
        Some((Target::Album(_) | Target::Playlist(_), _)) => {
            out.extend([
                (Cmd::Open, crate::tr!("wx-play")),
                (Cmd::OpenList, crate::tr!("wx-open-songs")),
                (Cmd::PlayNext, crate::tr!("wx-play-next")),
                (Cmd::AddQueue, crate::tr!("wx-add-queue")),
                (Cmd::AddToPlaylist, crate::tr!("wx-add-playlist")),
            ]);
        }
        Some(_) => out.push((Cmd::Open, crate::tr!("wx-open"))),
        None if row.track().is_some() => {
            out.push((Cmd::Open, crate::tr!("wx-play")));
            if !queue {
                out.push((Cmd::OpenList, crate::tr!("wx-play-list")));
            }
        }
        None => {}
    }
    if let Some(t) = row.track() {
        out.extend([(Cmd::PlayNext, crate::tr!("wx-play-next")), (Cmd::AddQueue, crate::tr!("wx-add-queue"))]);
        if queue {
            out.push((Cmd::Remove, crate::tr!("wx-remove-queue")));
        }
        out.push((Cmd::AddToPlaylist, crate::tr!("wx-add-playlist")));
        if own.list {
            out.extend([
                (Cmd::Remove, crate::tr!("wx-remove-playlist")),
                (Cmd::Move(true), crate::tr!("wx-move-up")),
                (Cmd::Move(false), crate::tr!("wx-move-down")),
            ]);
        }
        out.extend([(Cmd::StartRadio, crate::tr!("wx-start-radio")), (Cmd::Like, crate::tr!("wx-like")), (Cmd::Dislike, crate::tr!("wx-dislike"))]);
        if t.first_artist_id().is_some() {
            out.push((Cmd::GoArtist, crate::tr!("wx-go-artist")));
        }
        if t.album.is_some_and(|a| a.id.is_some()) {
            out.push((Cmd::GoAlbum, crate::tr!("wx-go-album")));
        }
    }
    if own.playlist {
        out.extend([(Cmd::EditPlaylist, crate::tr!("wx-edit-playlist")), (Cmd::DeletePlaylist, crate::tr!("wx-delete-playlist"))]);
    }
    out
}

/// Shows the lyrics that came. Outside of any command, as the context menu is.
fn show_lyrics() {
    let Some(shell) = SHELL.with(|s| s.borrow().clone()) else { return };
    let (frame, sheet) = {
        let Ok(mut app) = shell.app.try_borrow_mut() else { return };
        let Some(sheet) = app.sheet.take() else { return };
        (app.frame, sheet)
    };
    let title = format!("{} - {}", crate::tr!("wx-title-lyrics", song = song_by(&sheet.song)), crate::tr!("wx-app-name"));
    lyrics::show(&frame, sheet, &title, move |sheet| shell.app.try_borrow().ok()?.lyrics_time(sheet));
}

/// Outside of any command, as the lyrics are.
fn show_settings() {
    let Some(shell) = SHELL.with(|s| s.borrow().clone()) else { return };
    let (frame, now) = {
        let Ok(app) = shell.app.try_borrow() else { return };
        (app.frame, app.choices.clone())
    };
    if let Some(chosen) = settings::show(&frame, &now)
        && let Ok(mut app) = shell.app.try_borrow_mut()
    {
        app.choose(chosen);
    }
}

fn show_keys() {
    let Some(shell) = SHELL.with(|s| s.borrow().clone()) else { return };
    let (frame, now) = {
        let Ok(app) = shell.app.try_borrow() else { return };
        (app.frame, app.settings.keys.clone())
    };
    if let Some(chosen) = keys::show(&frame, &now)
        && let Ok(mut app) = shell.app.try_borrow_mut()
    {
        app.use_keys(chosen);
    }
}

/// What a dialog was closed with, to be carried out.
type Then = Box<dyn FnOnce(&mut App)>;

/// Shows the dialogs that wait, one at a time. Outside of any command, as the lyrics are.
fn ask() {
    let Some(shell) = SHELL.with(|s| s.borrow().clone()) else { return };
    loop {
        let (frame, ask, cards, last) = {
            let Ok(mut app) = shell.app.try_borrow_mut() else { return };
            // The one that's open shows the rest once it closes.
            if app.asking {
                return;
            }
            let Some(ask) = app.asks.pop_front() else { return };
            app.asking = true;
            (app.frame, ask, app.playlists_to_add_to(), app.last_playlist.clone())
        };
        let mut then: Option<Then> = None;
        let make = |what: Option<Adding>| playlists::details(&frame, None).map(|d| Box::new(move |app: &mut App| app.create_playlist(d, what)) as Then);
        match ask {
            Ask::Add(what) => {
                let names: Vec<String> = cards.iter().map(|(_, title)| title.clone()).collect();
                let at = cards.iter().position(|(id, _)| Some(id) == last.as_ref()).or((!cards.is_empty()).then_some(0));
                match playlists::pick(&frame, &what.name(), &names, at) {
                    Some(Some(i)) => {
                        let id = cards[i].0.clone();
                        then = Some(Box::new(move |app| app.add_to_playlist(id, what)));
                    }
                    Some(None) => then = make(Some(what)),
                    None => {}
                }
            }
            Ask::SignIn { expired } => {
                let body = if expired { crate::tr!("backend-session-expired") } else { crate::tr!("wx-sign-in-body") };
                if playlists::offer(&frame, crate::tr!("wx-title-sign-in"), body, crate::tr!("wx-sign-in-now"), crate::tr!("wx-not-now")) {
                    then = Some(Box::new(|app| app.sign_in()));
                }
            }
            Ask::Link => then = links::pick(&frame).map(|link| Box::new(move |app: &mut App| app.open_link(link)) as Then),
            Ask::ListenBrainz => {
                then = scrobble::ask(&frame).map(|login| Box::new(move |app: &mut App| app.scrobbles.connect_listenbrainz(&app.backend, login)) as Then);
            }
            Ask::New(what) => then = make(what),
            Ask::Edit { id, now } => {
                if let Some(d) = playlists::details(&frame, Some(&now)).filter(|d| *d != now) {
                    then = Some(Box::new(move |app| app.change_playlist(id, d)));
                }
            }
            Ask::Delete { id, title } => {
                let body = crate::tr!("wx-delete-playlist-body", title = title.as_str());
                if playlists::sure(&frame, crate::tr!("wx-title-delete-playlist"), &body, crate::tr!("wx-delete")) {
                    then = Some(Box::new(move |app| app.backend.request(Req::DeletePlaylist(id))));
                }
            }
            Ask::Twice { id, title, track } => {
                let body = crate::tr!("wx-twice-body", song = track.title.as_str(), title = title.as_str());
                if playlists::sure(&frame, crate::tr!("wx-title-twice"), &body, crate::tr!("wx-add-anyway")) {
                    then = Some(Box::new(move |app| app.send_songs(id, vec![track], None, Duplicates::Add)));
                }
            }
        }
        // The app may have closed meanwhile.
        if SHELL.with(|s| s.borrow().is_none()) {
            return;
        }
        let Ok(mut app) = shell.app.try_borrow_mut() else { return };
        app.asking = false;
        if let Some(then) = then {
            then(&mut app);
        }
    }
}

fn sure_to_sign_out(frame: &Frame) -> bool {
    playlists::sure(frame, crate::tr!("wx-title-sign-out"), crate::tr!("wx-sign-out-body"), crate::tr!("wx-sign-out"))
}

/// Says what repeats now; the command goes to the next.
fn repeat_label(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Off => crate::tr!("wx-repeat-off"),
        Repeat::All => crate::tr!("wx-repeat-all"),
        Repeat::One => crate::tr!("wx-repeat-one"),
    }
}

fn menu_bar(settings: &Settings) -> MenuBar {
    let keys = &settings.keys;
    let add = |menu: MenuBuilder, cmds: &[Cmd]| cmds.iter().fold(menu, |menu, cmd| menu.append_item(id_of(*cmd), &keys.item(*cmd), ""));

    let file = add(Menu::builder(), &[Cmd::NewPlaylist, Cmd::OpenLink, Cmd::Refresh, Cmd::Settings, Cmd::Keys])
        .append_separator()
        .append_item(ID_EXIT, &format!("{}\tAlt+F4", crate::tr!("wx-exit")), "")
        .build();

    let playback = [
        Cmd::PlayPause,
        Cmd::Next,
        Cmd::Previous,
        Cmd::Volume(true),
        Cmd::Volume(false),
        Cmd::NowPlaying,
        Cmd::Lyrics,
        Cmd::LikePlaying,
        Cmd::DislikePlaying,
    ];
    let playback = add(Menu::builder(), &playback)
        .append_separator()
        .append_check_item(id_of(Cmd::Shuffle), &keys.item(Cmd::Shuffle), "")
        .append_item(id_of(Cmd::Repeat), &keys.text(Cmd::Repeat, repeat_label(settings.repeat)), "")
        .append_separator()
        .append_check_item(id_of(Cmd::ToggleAnnounce), &keys.item(Cmd::ToggleAnnounce), "")
        .build();
    playback.check_item(id_of(Cmd::Shuffle), settings.shuffle);
    playback.check_item(id_of(Cmd::ToggleAnnounce), settings.announce);

    let row = Menu::builder().append_item(id_of(Cmd::Open), crate::tr!("wx-play-or-open"), "");
    let row = add(row, &[Cmd::OpenList, Cmd::PlayNext, Cmd::AddQueue, Cmd::StartRadio, Cmd::Like, Cmd::Dislike, Cmd::Keep, Cmd::GoArtist, Cmd::GoAlbum]);
    let row = add(row.append_separator(), &[Cmd::AddToPlaylist, Cmd::Remove, Cmd::Move(true), Cmd::Move(false), Cmd::EditPlaylist, Cmd::DeletePlaylist]);

    let tabs: Vec<Cmd> = Tab::ALL.into_iter().filter(|t| *t != Tab::Search).map(Cmd::GoTab).collect();
    let go = add(add(Menu::builder(), &[Cmd::Back, Cmd::Find]).append_separator(), &tabs);

    let help = Menu::builder()
        .append_item(id_of(Cmd::CheckUpdates), crate::tr!("wx-check-updates"), "")
        .append_item(id_of(Cmd::ReportProblem), crate::tr!("wx-report-problem"), "")
        .append_separator()
        .append_item(id_of(Cmd::About), crate::tr!("wx-about"), "")
        .build();

    MenuBar::builder()
        .append(file, crate::tr!("wx-menu-file"))
        .append(playback, crate::tr!("wx-menu-playback"))
        .append(row.build(), crate::tr!("wx-menu-item"))
        .append(go.build(), crate::tr!("wx-menu-go"))
        .append(Menu::builder().build(), crate::tr!("wx-menu-accounts"))
        .append(help, crate::tr!("wx-menu-help"))
        .build()
}

impl App {
    fn run(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Pump => self.pump(),
            Cmd::Tick => {
                self.pump();
                self.tick();
            }
            Cmd::TabShown(tab) => {
                self.tab = tab;
                self.load(tab.source());
            }
            Cmd::GoTab(tab) => {
                self.notebook.set_selection(tab as usize);
                self.tab = tab;
                self.load(tab.source());
                self.pages[tab as usize].list.set_focus();
            }
            Cmd::Find => {
                self.notebook.set_selection(Tab::Search as usize);
                self.tab = Tab::Search;
                self.field.set_focus();
                self.field.select_all();
            }
            Cmd::SearchNow => self.search(),
            Cmd::OpenLink => self.ask(Ask::Link),
            Cmd::Connect(Service::ListenBrainz) => self.ask(Ask::ListenBrainz),
            Cmd::Connect(Service::LastFm) => {
                self.scrobbles.connect_lastfm(&self.backend);
                self.say(crate::tr!("wx-lastfm-allow"));
            }
            Cmd::Disconnect(service) => {
                self.scrobbles.disconnect(service);
                self.show_accounts();
                self.say(&crate::tr!("wx-disconnected", service = service.name()));
            }
            Cmd::Open => self.open_row(),
            Cmd::OpenList => self.open_list(),
            Cmd::PlayNext | Cmd::AddQueue => {
                let next = cmd == Cmd::PlayNext;
                if let Some((target, _)) = self.selected_list() {
                    self.load_songs(target, SongsFor::Queue { next });
                } else if let Some(t) = self.selected_track() {
                    if self.player.enqueue(t, next) {
                        self.say(if next { crate::tr!("wx-queued-next") } else { crate::tr!("wx-queued") });
                    }
                } else {
                    self.say(&crate::tr!("wx-only-songs-queue", kind = self.selected_kind()));
                }
            }
            Cmd::Remove => {
                if self.tab == Tab::Queue {
                    if self.selected_index().is_some_and(|at| self.player.remove(at)) {
                        self.say(crate::tr!("wx-removed"));
                    }
                } else if self.selected_track().is_some() {
                    self.take_out();
                } else if self.tab == Tab::Playlists && self.selected_playlist().is_some() {
                    self.own_playlist(OwnUse::Delete);
                }
            }
            Cmd::NewPlaylist if !self.logged_in => self.say(crate::tr!("status-sign-in-create")),
            Cmd::NewPlaylist => self.ask(Ask::New(None)),
            Cmd::AddToPlaylist => self.start_adding(),
            Cmd::Move(up) => self.move_song(up),
            Cmd::EditPlaylist => self.own_playlist(OwnUse::Edit),
            Cmd::DeletePlaylist => self.own_playlist(OwnUse::Delete),
            Cmd::StartRadio => {
                if let Some(t) = self.selected_track() {
                    self.player.play_radio(t);
                } else {
                    self.say(&crate::tr!("wx-only-songs-radio", kind = self.selected_kind()));
                }
            }
            Cmd::Like | Cmd::Dislike => match self.selected_track() {
                None => self.say(&crate::tr!("wx-only-songs-rate", kind = self.selected_kind())),
                t => self.rate(t, cmd == Cmd::Like),
            },
            Cmd::LikePlaying => {
                let t = self.player.current().cloned();
                self.rate(t, true);
            }
            Cmd::DislikePlaying => {
                let t = self.player.current().cloned();
                self.rate(t, false);
            }
            Cmd::Keep => self.keep(),
            Cmd::GoArtist => {
                if let Some((id, name)) = self.selected_track().and_then(|t| t.artists.into_iter().find_map(|a| Some((a.id?, a.name)))) {
                    self.open_target(&Target::Artist(id), &name);
                }
            }
            Cmd::GoAlbum => {
                if let Some(Link { name, id: Some(id) }) = self.selected_track().and_then(|t| t.album) {
                    self.open_target(&Target::Album(id), &name);
                }
            }
            Cmd::Back => self.back(),
            Cmd::Section(forward) => {
                let page = &self.pages[self.tab as usize];
                let Some(view) = page.views.last() else { return };
                if let Some(to) = page.list.selected_index().and_then(|at| rows::jump(&view.rows, at, forward)) {
                    page.list.select(view.keys.get(to));
                }
            }
            Cmd::Refresh => self.refresh(),
            Cmd::SignIn => self.sign_in(),
            Cmd::SignOut => {
                self.signing_out = true;
                self.backend.request(Req::Logout);
            }
            Cmd::Channel(at) => self.switch_channel(at),
            Cmd::Settings | Cmd::Keys | Cmd::CheckUpdates | Cmd::About | Cmd::ReportProblem => {}
            Cmd::PlayPause => match self.player.toggle() {
                Some(true) => {}
                Some(false) => self.say(crate::tr!("wx-paused")),
                None => self.say(crate::tr!("wx-nothing-playing")),
            },
            Cmd::Next => self.player.next(),
            Cmd::Previous => self.player.prev(),
            Cmd::Seek(by) => self.player.seek_by(by),
            Cmd::Volume(up) => {
                let v = super::volume_of(self.audio.volume()) + if up { VOLUME_STEP } else { -VOLUME_STEP };
                // Whole steps, so five down and five up come back to the same place.
                let v = ((v / VOLUME_STEP).round() * VOLUME_STEP).clamp(0.0, 1.0);
                self.audio.set_volume(super::volume_gain(v));
                self.settings.volume = Some(v);
                self.say(&crate::tr!("wx-volume", percent = (v * 100.0).round() as u32));
            }
            Cmd::NowPlaying => {
                let text = self.playing_text().unwrap_or_else(|| crate::tr!("wx-nothing-playing").to_owned());
                self.say(&text);
            }
            Cmd::Lyrics => self.ask_lyrics(),
            Cmd::Shuffle => {
                self.player.toggle_shuffle();
                let on = self.player.shuffle;
                self.settings.shuffle = on;
                self.settings.save(self.backend.data_dir());
                if let Some(bar) = self.frame.get_menu_bar() {
                    bar.check_item(id_of(Cmd::Shuffle), on);
                }
                self.say(if on { crate::tr!("wx-shuffle-on") } else { crate::tr!("wx-shuffle-off") });
            }
            Cmd::Repeat => {
                self.player.next_repeat();
                let repeat = self.player.repeat;
                self.settings.repeat = repeat;
                self.settings.save(self.backend.data_dir());
                if let Some(item) = self.frame.get_menu_bar().and_then(|bar| bar.find_item(id_of(Cmd::Repeat))) {
                    item.set_label(&self.settings.keys.text(Cmd::Repeat, repeat_label(repeat)));
                }
                self.say(match repeat {
                    Repeat::Off => crate::tr!("wx-repeats-off"),
                    Repeat::All => crate::tr!("wx-repeats-all"),
                    Repeat::One => crate::tr!("wx-repeats-one"),
                });
            }
            Cmd::ToggleAnnounce => {
                self.settings.announce = !self.settings.announce;
                self.settings.save(self.backend.data_dir());
            }
        }
        self.take_notes();
        self.show_title();
    }

    /// The window is called what it shows, then the app: where a screen reader's title
    /// command says which tab this is, and what's open in it.
    fn show_title(&mut self) {
        let page = &self.pages[self.tab as usize];
        let tab = match &self.results {
            Some(r) if self.tab == Tab::Search => crate::tr!("wx-title-search", query = r.query.as_str()),
            _ => self.tab.title().to_owned(),
        };
        let mut parts = vec![tab, crate::tr!("wx-app-name").to_owned()];
        if page.views.len() > 1 {
            parts.insert(0, self.view().title.clone());
        }
        let title = parts.join(" - ");
        if title != self.title {
            self.frame.set_title(&title);
            self.title = title;
        }
    }

    fn say(&self, text: &str) {
        let text = crate::ui::without_urls(text.to_owned());
        self.announcer.set_label(&text);
        announce_with_priority(self.announcer, &text, Priority::Medium);
    }

    fn take_notes(&mut self) {
        let mut queue = false;
        for note in std::mem::take(&mut self.player.notes) {
            match note {
                Note::Started(t) => {
                    let song = song_by(&t);
                    if self.settings.announce {
                        self.say(&song);
                    }
                }
                Note::Say(text) => self.say(&text),
                Note::Queue => queue = true,
            }
        }
        if queue {
            self.unsaved = true;
            self.show_queue();
        }
    }

    /// What was chosen in the Settings dialog, from now on.
    fn choose(&mut self, new: Choices) {
        let old = std::mem::replace(&mut self.choices, new.clone());
        if new.device != old.device {
            self.audio.send(crate::audio::AudioCmd::SetDestination(crate::destination::Destination::parse(&new.device)));
        }
        if new.even_volume != old.even_volume {
            self.audio.set_normalize(new.normalize(&self.original));
        }
        self.backend.set_high_quality(new.high_quality);
        self.backend.set_hide_explicit(new.hide_explicit, self.original.on("restricted_mode", false));
        if new.autoplay != old.autoplay {
            self.player.set_autoplay(new.autoplay);
        }
        if new.hide_explicit != old.hide_explicit {
            self.player.set_hide_explicit(new.hide_explicit);
            for tab in Tab::ALL {
                self.show(tab, Select::Keep);
            }
        }
        self.settings.chosen = Some(new);
        self.settings.save(self.backend.data_dir());
        self.take_notes();
    }

    fn use_keys(&mut self, keys: Keys) {
        self.settings.keys = keys;
        self.settings.save(self.backend.data_dir());
        let Some(bar) = self.frame.get_menu_bar() else { return };
        let keys = &self.settings.keys;
        for cmd in Keys::commands() {
            // Some have no item.
            if let Some(item) = bar.find_item(id_of(cmd)) {
                item.set_label(&match cmd {
                    Cmd::Repeat => keys.text(cmd, repeat_label(self.player.repeat)),
                    Cmd::Keep => keys.text(cmd, self.keep_label()),
                    _ => keys.item(cmd),
                });
            }
        }
    }

    fn hides(&self, t: &Track) -> bool {
        self.choices.hide_explicit && t.explicit
    }

    fn shown(&self, rows: Vec<Row>) -> Vec<Row> {
        if self.choices.hide_explicit { rows::without_explicit(&rows) } else { rows }
    }

    // What's shown

    fn view(&self) -> &View {
        self.pages[self.tab as usize].views.last().expect("a tab always has its own list")
    }

    fn selected_index(&self) -> Option<usize> {
        self.pages[self.tab as usize].list.selected_index()
    }

    fn selected_row(&self) -> Option<&Row> {
        self.view().rows.get(self.selected_index()?)
    }

    fn selected_track(&self) -> Option<Track> {
        self.selected_row()?.track()
    }

    /// The selected album or playlist, with its name.
    fn selected_list(&self) -> Option<(Target, String)> {
        let (target, title) = self.selected_row()?.opens()?;
        matches!(target, Target::Album(_) | Target::Playlist(_)).then(|| (target.clone(), title.to_owned()))
    }

    fn selected_kind(&self) -> &'static str {
        self.selected_row().map_or("other", Row::kind)
    }

    /// Shows a tab's newest page as its rows are now.
    fn show(&mut self, tab: Tab, select: Select<u64>) {
        let (playing, hide) = (self.player.index, self.choices.hide_explicit);
        let page = &mut self.pages[tab as usize];
        let Some(view) = page.views.last_mut() else { return };
        // The queue has its own way with explicit songs: the one playing stays in it.
        view.rows = if hide && tab != Tab::Queue { rows::without_explicit(&view.all) } else { view.all.clone() };
        if view.rows.is_empty() {
            view.rows.push(Row::Info(crate::tr!("wx-nothing-here").to_owned()));
        }
        // The queue's rows have keys of their own (`show_queue`).
        if tab != Tab::Queue || view.keys.len() != view.rows.len() {
            view.keys = rows::keys(view.id, &view.rows);
        }
        let label = |(i, row): (usize, &Row)| match row {
            Row::Song { track, .. } if tab == Tab::Queue && playing == Some(i) => crate::tr!("wx-queue-playing", song = rows::song_label(track)),
            row => row.label(),
        };
        let labels = view.keys.iter().copied().zip(view.rows.iter().enumerate().map(label)).collect();
        page.list.set_name(&view.title);
        #[cfg(target_os = "linux")]
        super::gtk::name_list(&*page.list, &view.title);
        page.list.update_labelled(labels, select);
    }

    /// Changes a tab's own list, showing it unless a page is open over it.
    fn set_root(&mut self, tab: Tab, rows: Vec<Row>, select: Select<u64>) {
        let page = &mut self.pages[tab as usize];
        page.views[0].all = rows;
        if page.views.len() == 1 {
            self.show(tab, select);
        }
    }

    fn show_queue(&mut self) {
        let (rows, keys): (Vec<_>, Vec<_>) = self.player.queue.iter().map(|e| (Row::Song { track: e.track.clone(), run: true }, e.uid)).unzip();
        if rows.is_empty() {
            return;
        }
        self.pages[Tab::Queue as usize].views[0].keys = keys;
        self.set_root(Tab::Queue, rows, Select::Keep);
    }

    fn push(&mut self, tab: Tab, title: String, rows: Vec<Row>, load: u64, artist: Option<ArtistPage>) {
        self.ids += 1;
        let page = &mut self.pages[tab as usize];
        let selected = page.list.selected();
        if let Some(under) = page.views.last_mut() {
            under.selected = selected;
        }
        page.views.push(View { id: self.ids, title, all: rows, rows: Vec::new(), keys: Vec::new(), selected: None, load, artist, list: None, whole: true, album: None });
        self.show(tab, Select::Start);
    }

    fn back(&mut self) {
        let tab = self.tab;
        // Something still opening here isn't wanted any more.
        self.loads.retain(|_, l| l.tab() != Some(tab) || matches!(l, Load::Search(_)));
        let page = &mut self.pages[tab as usize];
        if page.views.len() < 2 {
            return;
        }
        page.views.pop();
        let select = page.views.last().and_then(|v| v.selected).map_or(Select::Start, Select::Key);
        self.show(tab, select);
        let title = self.view().title.clone();
        self.say(&title);
    }

    // Loading

    fn new_load(&mut self, load: Load) -> u64 {
        // Opening something else in a tab gives up on what was opening there.
        if let Some(tab) = load.tab() {
            self.loads.retain(|_, l| l.tab() != Some(tab));
        }
        self.ids += 1;
        self.loads.insert(self.ids, load);
        self.ids
    }

    /// Whether `load` was still wanted, which it then isn't any more.
    fn finish(&mut self, load: &Load) -> bool {
        let before = self.loads.len();
        self.loads.retain(|_, l| l != load);
        self.loads.len() != before
    }

    /// Asks for what fills some tabs, once.
    fn load(&mut self, source: Source) {
        if source == Source::None || self.asked.contains(&source) {
            return;
        }
        self.asked.push(source);
        if !self.logged_in && matches!(source, Source::Library | Source::History) {
            for tab in Tab::ALL.into_iter().filter(|t| t.source() == source) {
                self.set_root(tab, vec![Row::SignIn], Select::Keep);
            }
            return;
        }
        let load = self.new_load(Load::Source(source));
        let req = match source {
            Source::Home => {
                self.home_pages = 0;
                Req::Home(None, self.home_videos)
            }
            Source::Explore => Req::Explore(Vec::new(), None),
            Source::Library => Req::Library,
            Source::History => Req::History,
            Source::None => return,
        };
        self.backend.request_load(req, load);
    }

    fn refresh(&mut self) {
        if self.view().list.is_some() {
            self.say(crate::tr!("wx-loading"));
            let id = self.view().id;
            return self.load_again(id);
        }
        let source = self.tab.source();
        if source == Source::None {
            return;
        }
        self.asked.retain(|s| *s != source);
        self.say(crate::tr!("wx-loading"));
        self.load(source);
    }

    fn search(&mut self) {
        let query = self.field.get_value().trim().to_owned();
        if query.is_empty() {
            return;
        }
        if let Some(link) = crate::link::parse(&query) {
            return self.open_link(link);
        }
        // The results take the place of anything opened from the last ones.
        self.pages[Tab::Search as usize].views.truncate(1);
        self.results = None;
        self.set_root(Tab::Search, vec![Row::Info(crate::tr!("wx-loading").to_owned())], Select::Start);
        let load = self.new_load(Load::Search(query.clone()));
        self.backend.request_load(Req::Search(query), load);
    }

    fn open_row(&mut self) {
        let Some(at) = self.selected_index() else { return };
        if self.tab == Tab::Queue {
            return self.player.play_index(at);
        }
        let Some(row) = self.selected_row().cloned() else { return };
        match row.opens() {
            Some((target @ (Target::Album(_) | Target::Playlist(_)), title)) => {
                self.say(&crate::tr!("wx-starting", title = title));
                return self.backend.request(Req::PlayCollection { target: target.clone() });
            }
            Some((target, title)) => return self.open_target(target, title),
            None => {}
        }
        match row {
            Row::Song { .. } | Row::Card(_) => {
                if let Some((tracks, at)) = rows::run_from(&self.view().rows, at) {
                    self.player.play(tracks, at);
                }
            }
            Row::Mood { title, params } => {
                self.say(&crate::tr!("wx-opening", title = title.as_str()));
                let load = self.new_load(Load::Mood(self.tab, params.clone()));
                self.backend.request_load(Req::Mood(params), load);
            }
            Row::More { section, token } => {
                if let Some(r) = &self.results {
                    self.say(crate::tr!("wx-loading"));
                    self.backend.request(Req::SearchMore { query: r.query.clone(), scope: r.scope, section, token });
                }
            }
            Row::SignIn => self.sign_in(),
            Row::Retry if self.tab == Tab::Search => self.search(),
            Row::Retry => self.refresh(),
            Row::Heading(_) | Row::Info(_) => {}
        }
    }

    fn open_target(&mut self, target: &Target, title: &str) {
        self.say(&crate::tr!("wx-opening", title = title));
        self.load_target(target.clone());
    }

    fn load_target(&mut self, target: Target) {
        let tab = self.tab;
        match target {
            Target::Album(id) => {
                let load = self.new_load(Load::Collection(tab));
                self.backend.request_load(Req::Album { id, load }, load);
            }
            Target::Playlist(id) => {
                let load = self.new_load(Load::Collection(tab));
                self.backend.request_load(Req::Playlist { id, load, stream: true }, load);
            }
            Target::Artist(id) => {
                let load = self.new_load(Load::Artist(tab, id.clone()));
                self.backend.request_load(Req::Artist(id), load);
            }
            Target::Song(t) => self.player.play(vec![t], 0),
        }
    }

    /// Plays the song a link is to, or opens its page.
    fn open_link(&mut self, link: crate::link::Link) {
        use crate::link::Link as To;
        // Only the last one is wanted.
        self.link = None;
        match &link {
            To::Page(target) => return self.open_linked(target.clone()),
            To::Jam(_) | To::Theme(_) => return self.say(crate::tr!("wx-link-not-here")),
            To::SpotifyPlaylist(_) => return self.say(crate::tr!("wx-link-spotify-playlist")),
            // Asking the other service and searching takes a few seconds.
            To::Elsewhere(item) if item.album() => self.say(crate::tr!("link-finding-album")),
            To::Elsewhere(_) => self.say(crate::tr!("link-finding-song")),
            To::Song { .. } | To::Resolve(_) | To::SongArtist { .. } => self.say(crate::tr!("wx-opening-link")),
        }
        self.link = Some(link.clone());
        self.backend.request(Req::Link { link, to: LinkUse::Open });
    }

    fn on_link(&mut self, link: &crate::link::Link, found: Result<LinkTo, String>) {
        if self.link.take_if(|l| l == link).is_none() {
            return;
        }
        let from = match link {
            crate::link::Link::Song { start: Some(s), .. } => Duration::from_secs((*s).into()),
            _ => Duration::ZERO,
        };
        match found {
            Err(e) => self.say(&e),
            Ok(LinkTo::Page(target)) => self.open_linked(target),
            Ok(LinkTo::Song(t)) => self.player.play_from(vec![t], 0, from),
            Ok(LinkTo::InList(_, tracks, at)) => self.player.play_from(tracks, at, from),
            Ok(LinkTo::Search(query)) => {
                self.show_search();
                self.field.set_value(&query);
                self.search();
                self.say(crate::tr!("link-search-instead"));
            }
            Ok(LinkTo::Transfer(_)) => self.say(crate::tr!("wx-link-spotify-playlist")),
        }
    }

    /// Opens a link's page in the Search tab, as something looked for.
    fn open_linked(&mut self, target: Target) {
        self.say(crate::tr!("wx-opening-link"));
        self.show_search();
        self.load_target(target);
    }

    fn show_search(&mut self) {
        self.notebook.set_selection(Tab::Search as usize);
        self.tab = Tab::Search;
        self.pages[Tab::Search as usize].list.set_focus();
    }

    /// Shows the selected album's or playlist's songs, which Enter plays; on a song, plays
    /// all of the list it's in.
    fn open_list(&mut self) {
        let Some(row) = self.selected_row().cloned() else { return };
        if let Some((target, title)) = row.opens() {
            return self.open_target(target, title);
        }
        if row.track().is_none() {
            return self.open_row();
        }
        if self.tab == Tab::Queue {
            return;
        }
        let run = self.selected_index().and_then(|at| rows::run_from(&self.view().rows, at));
        if let Some((tracks, _)) = run {
            self.player.play_all(tracks);
        }
    }

    // Playlists

    fn ask(&mut self, ask: Ask) {
        self.asks.push_back(ask);
        wxdragon::call_after(Box::new(self::ask));
        wxdragon::wake_up_idle();
    }

    /// The library's playlists that take songs, as id and name.
    fn playlists_to_add_to(&self) -> Vec<(String, String)> {
        let cards = self.library[0].iter().flatten();
        cards
            .filter_map(|c| match &c.target {
                Target::Playlist(id) if playlists::made_by_people(id) => Some((id.clone(), c.title.clone())),
                _ => None,
            })
            .collect()
    }

    /// The name of one of those.
    fn playlist_title(&self, id: &str) -> Option<String> {
        self.playlists_to_add_to().into_iter().find(|(p, _)| p == id).map(|(_, title)| title)
    }

    /// The selected row's playlist, as id and name, if it's one people make.
    fn selected_playlist(&self) -> Option<(String, String)> {
        match self.selected_row()?.opens()? {
            (Target::Playlist(id), title) if playlists::made_by_people(id) => Some((id.clone(), title.to_owned())),
            _ => None,
        }
    }

    fn reload_library(&mut self) {
        self.asked.retain(|s| *s != Source::Library);
        self.load(Source::Library);
    }

    /// Shows the library as it is after a change here.
    fn show_library(&mut self) {
        let kinds: [fn(&Target) -> bool; 3] = [|t| matches!(t, Target::Playlist(_)), |t| matches!(t, Target::Album(_)), |t| matches!(t, Target::Artist(_))];
        for (i, tab) in Tab::LIBRARY.into_iter().enumerate() {
            let Some(mut cards) = self.library[i].take() else { continue };
            self.edits.correct_saved(&mut cards, kinds[i]);
            if tab == Tab::Playlists {
                self.edits.correct_library(&mut cards);
            }
            self.set_root(tab, cards.iter().cloned().map(Row::Card).collect(), Select::Keep);
            self.library[i] = Some(cards);
        }
    }

    /// The album, playlist or artist to save or take out: the selected one, or the one
    /// that's open around a song.
    fn keepable(&self) -> Option<(Target, String)> {
        let view = self.view();
        let (target, title) = match self.selected_row().and_then(Row::opens) {
            Some((target, title)) => (target.clone(), title.to_owned()),
            None => {
                let playlist = view.list.as_ref().filter(|c| !c.owned).map(|c| Target::Playlist(c.id.clone()));
                let target = playlist.or_else(|| view.album.clone().map(Target::Album)).or_else(|| view.artist.as_ref().map(|a| Target::Artist(a.id.clone())))?;
                (target, view.title.clone())
            }
        };
        // The account's own lists are always there.
        let fixed = matches!(&target, Target::Playlist(id) if matches!(id.as_str(), playlists::LIKED | "SE") || crate::ytm::library_artist(id));
        (!fixed).then_some((target, title))
    }

    /// Whether it's in the library, once that's known.
    fn in_library(&self, target: &Target) -> Option<bool> {
        let open = self.view().artist.as_ref().filter(|a| matches!(target, Target::Artist(id) if *id == a.id));
        if let Some(a) = open {
            return Some(a.subscribed);
        }
        let cards = match target {
            Target::Playlist(_) => &self.library[0],
            Target::Album(_) => &self.library[1],
            Target::Artist(_) => &self.library[2],
            Target::Song(_) => return None,
        };
        cards.as_ref().map(|cards| cards.iter().any(|c| c.target == *target))
    }

    fn keep_label(&self) -> &'static str {
        let Some((target, _)) = self.keepable() else { return crate::tr!("wx-save") };
        match (&target, self.in_library(&target) == Some(true)) {
            (Target::Artist(_), false) => crate::tr!("wx-subscribe"),
            (Target::Artist(_), true) => crate::tr!("wx-unsubscribe"),
            (_, false) => crate::tr!("wx-save"),
            (_, true) => crate::tr!("wx-unsave"),
        }
    }

    fn keep(&mut self) {
        if !self.logged_in {
            return self.say(crate::tr!("status-sign-in-save"));
        }
        let Some((target, title)) = self.keepable() else { return self.say(crate::tr!("wx-select-keepable")) };
        let Some(kept) = self.in_library(&target) else {
            // Without it there's no saying which way this goes.
            if !self.loads.values().any(|l| *l == Load::Source(Source::Library)) {
                self.reload_library();
            }
            return self.say(crate::tr!("wx-library-loading"));
        };
        match target {
            Target::Artist(id) => {
                let page = self.view().artist.as_ref().filter(|a| a.id == id).map(|a| a.channel_id.clone());
                if let Some(channel) = page {
                    return self.subscribe(id, title, channel, !kept);
                }
                // Its page says what subscribing takes.
                self.say(crate::tr!("wx-loading"));
                self.loads.retain(|_, l| !matches!(l, Load::Subscribe(..)));
                let load = self.new_load(Load::Subscribe(id.clone(), !kept));
                self.backend.request_load(Req::Artist(id), load);
            }
            // The library has the listener's own too, which only deleting takes out.
            Target::Playlist(id) if kept && playlists::made_by_people(&id) => self.ask_whose(id, OwnUse::Unsave),
            target => self.save(target, &title, !kept),
        }
    }

    fn save(&mut self, target: Target, title: &str, on: bool) {
        let what = Load::Save(target.clone(), title.to_owned());
        // Asked already.
        if self.loads.values().any(|l| *l == what) {
            return;
        }
        let load = self.new_load(what);
        self.backend.request_load(Req::SaveToLibrary { target, save: on }, load);
    }

    /// YouTube Music took it: it's in the library now, or out of it.
    fn on_saved(&mut self, target: &Target, on: bool) {
        let found = self.loads.iter().find_map(|(load, l)| match l {
            Load::Save(t, title) if t == target => Some((*load, title.clone())),
            _ => None,
        });
        let Some((load, title)) = found else { return };
        self.loads.remove(&load);
        self.edits.kept(target.clone(), &title, on);
        self.show_library();
        self.reload_library();
        self.say(&if on { crate::tr!("wx-saved", title = title) } else { crate::tr!("wx-unsaved", title = title) });
    }

    fn subscribe(&mut self, id: String, title: String, channel: Option<String>, on: bool) {
        let Some(channel_id) = channel else { return self.say(crate::tr!("wx-no-subscribing")) };
        if !self.subscribing.contains_key(&channel_id) {
            self.subscribing.insert(channel_id.clone(), (id, title));
            self.backend.request(Req::Subscribe { channel_id, on });
        }
    }

    fn on_subscribed(&mut self, channel_id: &str, on: bool, ok: bool) {
        let Some((id, title)) = self.subscribing.remove(channel_id) else { return };
        if !ok {
            return self.say(if on { crate::tr!("status-subscribe-failed") } else { crate::tr!("status-unsubscribe-failed") });
        }
        for view in self.pages.iter_mut().flat_map(|p| &mut p.views) {
            if let Some(a) = view.artist.as_mut().filter(|a| a.id == id) {
                a.subscribed = on;
            }
        }
        self.edits.kept(Target::Artist(id), &title, on);
        self.show_library();
        self.reload_library();
        self.say(&if on { crate::tr!("wx-subscribed", name = title) } else { crate::tr!("wx-unsubscribed", name = title) });
    }

    /// Takes these songs out of Liked Music where it's open.
    fn on_unliked(&mut self, video_ids: impl IntoIterator<Item = String>) {
        let ids: Vec<String> = video_ids.into_iter().collect();
        // None of them went.
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            self.note_rating(id.clone(), SongRating::Indifferent);
        }
        self.listed.remove(&ids);
        self.edits.unliked(ids);
        self.correct_liked_music();
    }

    fn on_liked(&mut self, video_id: String) {
        if let Some(at) = self.liking.iter().position(|t| t.stands_for.as_ref().unwrap_or(&t.id) == &video_id) {
            let track = self.liking.remove(at);
            self.listed.add(&track);
            for id in self.edits.liked(track) {
                // Its other version may have the like back too: that's asked again.
                self.rated.remove(&id);
            }
            self.correct_liked_music();
        }
        self.note_rating(video_id, SongRating::Like);
    }

    /// Shows Liked Music, where it's open, with the likes changed here.
    fn correct_liked_music(&mut self) {
        let mut edits = std::mem::take(&mut self.edits);
        let mut tabs = Vec::new();
        for (tab, top, view) in self.open_lists(playlists::LIKED) {
            if let Some(c) = &mut view.list {
                edits.correct_songs(c, view.whole);
                view.all = rows::tracks(&c.tracks);
            }
            if top {
                tabs.push(tab);
            }
        }
        self.edits = edits;
        for tab in tabs {
            self.show(tab, Select::Keep);
        }
    }

    /// Likes a song or takes its like away, whichever it doesn't have yet; the same with
    /// `like` off for its dislike.
    fn rate(&mut self, t: Option<Track>, like: bool) {
        let Some(mut t) = self.ratable(t) else { return };
        // Played from elsewhere, a song doesn't say that its like is a video's.
        if t.stands_for.is_none() {
            t.stands_for = self.listed.stands_for(&t.id);
        }
        // The like is the video's the song stands in for.
        let id = if like { t.stands_for.as_ref().unwrap_or(&t.id) } else { &t.id }.clone();
        self.rated.retain(|_, (_, at)| at.elapsed() < playlists::LAG);
        match self.rated.get(&id) {
            Some((now, _)) => self.rate_from(t, like, Some(*now), false),
            None => {
                self.ids += 1;
                self.rating = Some((self.ids, t, like));
                self.backend.request(Req::SongRating { video_id: id, round: self.ids });
            }
        }
    }

    /// The song's rating as YouTube has it, for `rate` to go by.
    fn on_rating(&mut self, round: u64, now: Option<SongRating>) {
        let Some((_, t, like)) = self.rating.take_if(|(asked, ..)| *asked == round) else { return };
        let listed = self.listed.has(&t.id);
        // Not which song: people post their logs.
        log::info!("rating read: {now:?}, in Liked Music: {listed}, for a video: {}", t.stands_for.is_some());
        self.rate_from(t, like, now, listed);
    }

    fn rate_from(&mut self, t: Track, like: bool, now: Option<SongRating>, listed: bool) {
        let name = song_by(&t);
        let Some(on) = turns_on(like, now, listed) else { return self.say(&crate::tr!("wx-rating-unknown", song = name)) };
        for id in std::iter::once(&t.id).chain(&t.stands_for) {
            self.rating_names.insert(id.clone(), name.clone());
        }
        self.backend.request(match (like, on) {
            (true, false) => match t.stands_for {
                Some(video) => {
                    // Its answer may name the song alone.
                    self.rated.remove(&video);
                    Req::UnlikeBoth { song: t.id, video }
                }
                None => Req::Like { video_id: t.id, like: false },
            },
            (true, true) => {
                self.liking.push(t.clone());
                Req::Like { video_id: t.stands_for.unwrap_or(t.id), like: true }
            }
            (false, false) => Req::RemoveRating { video_id: t.id, was_disliked: true },
            (false, true) => Req::Dislike { video_id: t.id, skip_generation: None },
        });
    }

    /// Says how rating a song went, once: a song and its video are answered for apart.
    fn say_rated(&mut self, video_id: &str, text: impl FnOnce(String) -> String) {
        if let Some(name) = self.rating_names.remove(video_id) {
            self.rating_names.retain(|_, n| *n != name);
            self.say(&text(name));
        }
    }

    /// Takes note of the songs in Liked Music as they load, whatever they load for.
    fn note_liked_music(&mut self, resp: &Resp) {
        let tracks = match resp {
            Resp::Collection { load, c, .. } if c.id == playlists::LIKED => {
                self.listed.loads.push(*load);
                &c.tracks
            }
            Resp::CollectionMore { load, tracks, .. } if self.listed.loads.contains(load) => tracks,
            _ => return,
        };
        for t in tracks {
            // It goes on listing a song for a while after its like was taken away here.
            let gone = [Some(&t.id), t.stands_for.as_ref()].into_iter().flatten().any(|id| self.rated.get(id).is_some_and(|(r, at)| *r != SongRating::Like && at.elapsed() < playlists::LAG));
            if !gone {
                self.listed.add(t);
            }
        }
    }

    fn note_rating(&mut self, video_id: String, rating: SongRating) {
        self.rated.insert(video_id, (rating, Instant::now()));
    }

    fn ratable(&self, t: Option<Track>) -> Option<Track> {
        if t.is_none() {
            self.say(crate::tr!("wx-no-song"));
        } else if !self.logged_in {
            self.say(crate::tr!("status-sign-in-rate"));
            return None;
        }
        t
    }

    fn start_adding(&mut self) {
        if !self.logged_in {
            return self.say(crate::tr!("status-sign-in-edit"));
        }
        let what = self.selected_list().map(|(target, title)| Adding::All(target, title)).or_else(|| self.selected_track().map(Adding::Song));
        let Some(what) = what else {
            return self.say(&crate::tr!("wx-only-songs-playlist", kind = self.selected_kind()));
        };
        if self.library[0].is_some() {
            return self.ask(Ask::Add(what));
        }
        self.adding = Some(what);
        self.say(crate::tr!("wx-loading"));
        if !self.loads.values().any(|l| *l == Load::Source(Source::Library)) {
            self.reload_library();
        }
    }

    /// Asks for all the songs of an album or playlist.
    fn load_songs(&mut self, target: Target, to: SongsFor) {
        self.say(crate::tr!("wx-loading"));
        let load = self.new_load(Load::Songs(to));
        self.backend.request_load(Req::SongsOf { target, load }, load);
    }

    fn on_songs(&mut self, to: SongsFor, title: String, mut tracks: Vec<Track>) {
        if tracks.is_empty() {
            return self.say(&crate::tr!("wx-no-songs-add", title = title.as_str()));
        }
        // Those its page shows.
        tracks.retain(|t| !self.hides(t));
        if tracks.is_empty() {
            return self.say(&crate::tr!("wx-only-explicit", title = title.as_str()));
        }
        match to {
            SongsFor::Queue { next } => {
                let count = self.player.enqueue_all(tracks, next);
                self.say(&if next { crate::tr!("wx-queued-all-next", title = title.as_str(), count = count) } else { crate::tr!("wx-queued-all", title = title.as_str(), count = count) });
            }
            SongsFor::Playlist(id) => self.send_songs(id, tracks, Some(title), Duplicates::Skip),
            SongsFor::NewPlaylist(d) => self.send_playlist(d, tracks),
        }
    }

    fn create_playlist(&mut self, d: Details, what: Option<Adding>) {
        match what {
            None => self.send_playlist(d, Vec::new()),
            Some(Adding::Song(track)) => self.send_playlist(d, vec![track]),
            Some(Adding::All(target, _)) => self.load_songs(target, SongsFor::NewPlaylist(d)),
        }
    }

    fn send_playlist(&mut self, d: Details, tracks: Vec<Track>) {
        let video_ids = tracks.into_iter().map(|t| t.id).collect();
        self.backend.request(Req::CreateDescribedPlaylist { title: d.title, description: d.description, privacy: d.privacy.unwrap_or("PRIVATE"), video_ids });
    }

    fn add_to_playlist(&mut self, id: String, what: Adding) {
        match what {
            Adding::Song(track) => self.send_songs(id, vec![track], None, Duplicates::Ask),
            Adding::All(target, _) => {
                self.last_playlist = Some(id.clone());
                self.load_songs(target, SongsFor::Playlist(id));
            }
        }
    }

    fn send_songs(&mut self, id: String, tracks: Vec<Track>, from: Option<String>, duplicates: Duplicates) {
        self.last_playlist = Some(id.clone());
        self.sent.push(Sent { playlist: id.clone(), tracks: tracks.clone(), from });
        self.backend.request(Req::AddToPlaylist { playlist_id: id, tracks, duplicates, done: false });
    }

    /// An add was answered: what it was for.
    fn answered(&mut self, id: &str, video_ids: &[String]) -> Option<Sent> {
        let at = self.sent.iter().position(|s| s.playlist == id && s.tracks.iter().map(|t| &t.id).eq(video_ids))?;
        Some(self.sent.remove(at))
    }

    fn change_playlist(&mut self, id: String, d: Details) {
        self.backend.request(Req::EditPlaylist { id: id.clone(), title: d.title.clone(), description: d.description.clone(), privacy: d.privacy.map(str::to_owned), cover: None });
        self.changing.insert(id, d);
    }

    /// Asks YouTube Music about the selected playlist first: the library doesn't say which
    /// ones are the listener's own.
    fn own_playlist(&mut self, what: OwnUse) {
        if !self.logged_in {
            return self.say(crate::tr!("status-sign-in-edit"));
        }
        let Some((id, _)) = self.selected_playlist() else { return self.say(crate::tr!("wx-select-playlist")) };
        self.ask_whose(id, what);
    }

    fn ask_whose(&mut self, id: String, what: OwnUse) {
        self.loads.retain(|_, l| !matches!(l, Load::Own(_)));
        self.say(crate::tr!("wx-loading"));
        let load = self.new_load(Load::Own(what));
        self.backend.request_load(Req::Playlist { id, load, stream: true }, load);
    }

    fn on_own_playlist(&mut self, c: Collection, what: OwnUse) {
        if what == OwnUse::Unsave {
            return match c.owned {
                true => self.say(crate::tr!("wx-yours")),
                false => self.save(Target::Playlist(c.id), &c.title, false),
            };
        }
        if !c.owned {
            return self.say(&crate::tr!("wx-not-yours", title = c.title.as_str()));
        }
        self.ask(match what {
            OwnUse::Delete => Ask::Delete { id: c.id, title: c.title },
            _ => Ask::Edit { id: c.id, now: Details { title: c.title, description: c.description.unwrap_or_default(), privacy: None } },
        });
    }

    /// The open playlist and the place in it of the selected song, or why there's none.
    fn selected_entry(&mut self) -> Option<(&mut View, usize)> {
        let (tab, at, hide) = (self.tab, self.selected_index()?, self.choices.hide_explicit);
        if self.view().list.as_ref().is_none_or(|c| !c.owned || !playlists::made_by_people(&c.id)) {
            self.say(crate::tr!("wx-not-in-yours"));
            return None;
        }
        let view = self.pages[tab as usize].views.last_mut()?;
        let at = playlists::place(&view.own_list()?.tracks, hide, at)?;
        Some((view, at))
    }

    /// Takes the selected song out of the playlist it's in.
    fn take_out(&mut self) {
        let Some((view, at)) = self.selected_entry() else { return };
        let Some(c) = view.own_list() else { return };
        let (id, video_id) = (c.id.clone(), c.tracks[at].id.clone());
        let entry = c.set_ids.get(at).cloned().flatten().unwrap_or_default();
        // Without knowing which entry it is, every copy of the song would go.
        if entry.is_empty() && c.tracks.iter().filter(|t| t.id == video_id).count() > 1 {
            return self.say(crate::tr!("wx-reload-first"));
        }
        c.remove_rows(&[at]);
        view.all = rows::tracks(&c.tracks);
        self.edits.removed(&id, &video_id, &entry);
        self.backend.request(Req::RemoveFromPlaylist { playlist_id: id, items: vec![(video_id, entry)] });
        self.show(self.tab, Select::Keep);
        self.say(crate::tr!("status-removed-playlist"));
    }

    /// Moves the selected song past the one shown above or below it.
    fn move_song(&mut self, up: bool) {
        let (hide, row) = (self.choices.hide_explicit, self.selected_index());
        let Some((view, at)) = self.selected_entry() else { return };
        let (view_id, whole) = (view.id, view.whole);
        let Some(c) = view.own_list() else { return };
        if !whole {
            return self.say(crate::tr!("status-playlist-loading"));
        }
        if c.sorts.iter().any(|s| s.on && !s.manual) {
            return self.say(crate::tr!("wx-sorted"));
        }
        let to = row.and_then(|r| if up { r.checked_sub(1) } else { Some(r + 1) });
        let Some((to, past)) = to.and_then(|to| Some((to, playlists::place(&c.tracks, hide, to)?))) else {
            return self.say(if up { crate::tr!("wx-first") } else { crate::tr!("wx-last") });
        };
        let id = c.id.clone();
        let Some((set_id, before)) = c.move_row(at, if up { past } else { past + 1 }) else {
            return self.say(crate::tr!("wx-reload-first"));
        };
        let count = c.tracks.iter().filter(|t| !(hide && t.explicit)).count();
        view.all = rows::tracks(&c.tracks);
        let shown = if hide { rows::without_explicit(&view.all) } else { view.all.clone() };
        let key = rows::keys(view_id, &shown)[to];
        self.ids += 1;
        self.backend.request(Req::MoveInPlaylist { playlist_id: id, move_id: self.ids, set_id, before });
        self.show(self.tab, Select::Key(key));
        self.say(&crate::tr!("wx-moved", position = to + 1, count = count));
    }

    /// Every open page of a playlist, with its tab and whether it's on top there.
    fn open_lists(&mut self, id: &str) -> impl Iterator<Item = (Tab, bool, &mut View)> {
        Tab::ALL.into_iter().zip(&mut self.pages).flat_map(move |(tab, page)| {
            let top = page.views.len() - 1;
            page.views.iter_mut().enumerate().filter(move |(_, v)| v.shows_list(id)).map(move |(i, v)| (tab, i == top, v))
        })
    }

    /// Loads an open playlist's songs again.
    fn load_again(&mut self, view: u64) {
        let Some(id) = self.pages.iter().flat_map(|p| &p.views).find(|v| v.id == view).and_then(|v| Some(v.list.as_ref()?.id.clone())) else { return };
        self.loads.retain(|_, l| *l != Load::Again(view));
        let load = self.new_load(Load::Again(view));
        self.backend.request_load(Req::Playlist { id, load, stream: true }, load);
    }

    fn load_lists_again(&mut self, id: &str) {
        let views: Vec<u64> = self.open_lists(id).map(|(.., v)| v.id).collect();
        for view in views {
            self.load_again(view);
        }
    }

    fn on_loaded_again(&mut self, view: u64, load: u64, c: Collection, whole: bool) {
        for tab in Tab::ALL {
            let views = &mut self.pages[tab as usize].views;
            let top = views.len() - 1;
            let Some(at) = views.iter().position(|v| v.id == view) else { continue };
            views[at].all = rows::tracks(&c.tracks);
            (views[at].title, views[at].load, views[at].whole, views[at].list) = (c.title.clone(), load, whole, Some(c));
            if at == top {
                self.show(tab, Select::Keep);
            }
            return;
        }
    }

    fn on_added(&mut self, id: &str, video_ids: &[String]) {
        let title = self.playlist_title(id).unwrap_or_default();
        let mut told = crate::tr!("wx-added-to", title = title.as_str());
        if let Some(sent) = self.answered(id, video_ids) {
            if let Some(from) = &sent.from {
                told = crate::tr!("wx-added-all", title = title.as_str(), from = from.as_str(), count = sent.tracks.len());
            }
            for track in &sent.tracks {
                self.edits.added(id, track.clone());
            }
            let mut tabs = Vec::new();
            // One that's still coming in gets it at its end.
            for (tab, top, view) in self.open_lists(id).filter(|(.., v)| v.whole) {
                if let Some(c) = &mut view.list {
                    for track in &sent.tracks {
                        // Of a whole list, those it had weren't added again.
                        if sent.from.is_none() || !c.tracks.iter().any(|t| t.id == track.id) {
                            playlists::append(c, track.clone());
                        }
                    }
                    view.all = rows::tracks(&c.tracks);
                }
                if top {
                    tabs.push(tab);
                }
            }
            for tab in tabs {
                self.show(tab, Select::Keep);
            }
        }
        // It counts the songs.
        self.reload_library();
        self.say(&told);
    }

    fn on_playlist_changed(&mut self, id: &str, change: PlaylistChange) {
        match change {
            PlaylistChange::Updated => {
                if let Some(d) = self.changing.remove(id) {
                    self.edits.renamed(id, &d.title);
                    let mut tabs = Vec::new();
                    for (tab, top, view) in self.open_lists(id) {
                        view.title.clone_from(&d.title);
                        if let Some(c) = &mut view.list {
                            (c.title, c.description) = (d.title.clone(), Some(d.description.clone()));
                        }
                        if top {
                            tabs.push(tab);
                        }
                    }
                    for tab in tabs {
                        self.show(tab, Select::Keep);
                    }
                    self.show_library();
                }
                self.say(crate::tr!("status-playlist-updated"));
            }
            PlaylistChange::Deleted => {
                self.edits.deleted(id);
                for tab in Tab::ALL {
                    let views = &mut self.pages[tab as usize].views;
                    if let Some(at) = views.iter().position(|v| v.shows_list(id)) {
                        views.truncate(at);
                        let select = views.last().and_then(|v| v.selected).map_or(Select::Start, Select::Key);
                        self.show(tab, select);
                    }
                }
                self.show_library();
                self.say(crate::tr!("status-playlist-deleted"));
            }
            PlaylistChange::Removed => self.reload_library(),
            _ => {}
        }
    }

    fn ask_lyrics(&mut self) {
        let Some(track) = self.player.heard().cloned() else { return self.say(crate::tr!("wx-nothing-playing")) };
        self.say(crate::tr!("player-loading-lyrics"));
        self.lyrics_for = Some(track.clone());
        // Nothing here edits lyrics, so there's no edit to tell answers apart by.
        self.backend.request(Req::Lyrics { track, edit: 0 });
    }

    fn on_lyrics(&mut self, id: &str, set: &LyricsSet, custom: bool) {
        let Some(song) = self.lyrics_for.take_if(|t| t.id == id) else { return };
        let chosen = self.lyric_prefs.choose(id, set).and_then(|p| set.get(p)).or_else(|| set.sources.first().filter(|_| custom));
        let Some(found) = chosen else {
            return self.say(if set.incomplete { crate::tr!("wx-lyrics-failed") } else { crate::tr!("player-no-lyrics") });
        };
        log::info!("lyrics: showing {} of {}", found.provider.key(), set.sources.len());
        let offset = self.lyric_prefs.offset(id, found.provider, found.sync == Sync::Word);
        self.sheet = Some(Sheet::new(song, found, offset));
        wxdragon::call_after(Box::new(show_lyrics));
        wxdragon::wake_up_idle();
    }

    /// Where `sheet`'s song is by its lyrics' clock, in milliseconds, if it's still the one
    /// playing: as heard, which is a little after the player hands it over.
    fn lyrics_time(&self, sheet: &Sheet) -> Option<i32> {
        self.player.heard().filter(|t| t.id == sheet.song.id)?;
        let status = &self.audio.status;
        let at = status.position_smooth().as_secs_f64() - status.lyric_latency().as_secs_f64() - sheet.offset;
        Some((at * 1000.0) as i32)
    }

    /// The Accounts menu goes by who is signed in, so it's made anew when that changes.
    fn show_accounts(&mut self) {
        // Not under the listener's hands: the next tick does it, once the menu is closed.
        self.accounts_stale = menu_open();
        if self.accounts_stale {
            return;
        }
        if let Some(bar) = self.frame.get_menu_bar() {
            drop(bar.replace(ACCOUNTS_AT, self.accounts_menu(), crate::tr!("wx-menu-accounts")));
        }
    }

    fn accounts_menu(&self) -> Menu {
        // A menu takes a lone & for the letter to press.
        let plain = |name: &str| name.replace('&', "&&");
        let google = Menu::builder().build();
        let add = |cmd, label: &str| google.append(id_of(cmd), label, "", ItemKind::Normal);
        add(Cmd::SignIn, if self.logged_in { crate::tr!("wx-switch-account") } else { crate::tr!("wx-sign-in") });
        if self.logged_in {
            if let Some(c) = self.channels.as_ref().filter(|c| c.list.len() > 1) {
                let channels = Menu::builder().build();
                for (i, channel) in c.list.iter().enumerate() {
                    let id = FIRST_CHANNEL_ID + i as Id;
                    channels.append(id, &plain(&channel_label(channel)), "", ItemKind::Radio);
                    if channel.page_id == c.current {
                        channels.check_item(id, true);
                    }
                }
                google.append_submenu(channels, crate::tr!("wx-channels"), "");
            }
            add(Cmd::SignOut, crate::tr!("wx-sign-out-menu"));
        }
        let title = match &self.account {
            _ if !self.logged_in => crate::tr!("wx-google-signed-out").to_owned(),
            Some(name) => crate::tr!("wx-google-account", name = plain(name)),
            None => crate::tr!("wx-google-signed-in").to_owned(),
        };
        let menu = Menu::builder().build();
        menu.append_submenu(google, &title, "");
        for service in [Service::LastFm, Service::ListenBrainz] {
            // Without an API key in it, this copy can't use Last.fm.
            if service == Service::LastFm && !crate::lastfm::available() {
                continue;
            }
            let user = service.user();
            let own = Menu::builder().build();
            let (cmd, label) = match user {
                Some(_) => (Cmd::Disconnect(service), crate::tr!("wx-disconnect")),
                None => (Cmd::Connect(service), crate::tr!("wx-connect")),
            };
            own.append(id_of(cmd), label, "", ItemKind::Normal);
            let title = match (service, user) {
                (Service::LastFm, Some(name)) => crate::tr!("wx-lastfm-account", name = plain(&name)),
                (Service::LastFm, None) => crate::tr!("wx-lastfm-none").to_owned(),
                (Service::ListenBrainz, Some(name)) => crate::tr!("wx-listenbrainz-account", name = plain(&name)),
                (Service::ListenBrainz, None) => crate::tr!("wx-listenbrainz-none").to_owned(),
            };
            menu.append_submenu(own, &title, "");
        }
        menu
    }

    fn switch_channel(&mut self, at: usize) {
        let Some(c) = &self.channels else { return };
        let Some(channel) = c.list.get(at).filter(|to| to.page_id != c.current && self.switching_to.is_none()) else { return };
        self.switching_to = Some(channel_label(channel));
        self.backend.request(Req::SwitchChannel { page_id: channel.page_id.clone(), epoch: c.epoch });
    }

    fn on_switched_channel(&mut self, page_id: Option<String>, epoch: u64, error: Option<String>) {
        let name = self.switching_to.take().unwrap_or_else(|| crate::tr!("status-another-channel").to_owned());
        if let Some(e) = error {
            // The menu has the one picked checked already.
            self.show_accounts();
            return self.say(&e);
        }
        // It's the same sign-in, with the same channels.
        let channels = self.channels.take().map(|c| Channels { current: page_id, epoch, ..c });
        self.start_over(true);
        self.channels = channels;
        self.show_accounts();
        self.say(&crate::tr!("status-switched-channel", name = name));
    }

    fn sign_in(&self) {
        if self.signing_in.swap(true, Ordering::Relaxed) {
            return;
        }
        self.say(crate::tr!("wx-signing-in"));
        let (backend, busy) = (self.backend.clone(), self.signing_in.clone());
        crate::login::spawn(crate::login::Site::Google, self.backend.login_profile(), move |outcome| {
            match outcome {
                crate::login::Outcome::Cookie(c) => backend.request(Req::SetCookie(c)),
                crate::login::Outcome::Cancelled => {}
                crate::login::Outcome::Failed(e) => backend.report_error(crate::tr!("login-failed", error = e.as_str())),
            }
            busy.store(false, Ordering::Relaxed);
        });
    }

    // What comes back

    fn pump(&mut self) {
        while let Ok(ev) = self.events.try_recv() {
            self.player.on_audio(ev);
        }
        while let Ok(ev) = self.media.try_recv() {
            self.on_media(&ev);
        }
        while let Ok(resp) = self.responses.try_recv() {
            self.note_liked_music(&resp);
            if let Some(resp) = self.player.on_resp(resp) {
                self.on_resp(resp);
            }
        }
        let links = crate::deeplink::take();
        if crate::deeplink::take_show() || !links.is_empty() {
            self.frame.iconize(false);
            self.frame.raise();
        }
        for link in links {
            self.open_link(link);
        }
    }

    fn on_media(&mut self, ev: &MediaControlEvent) {
        let playing = self.player.playing();
        match ev {
            MediaControlEvent::Toggle => drop(self.player.toggle()),
            MediaControlEvent::Play if !playing => drop(self.player.toggle()),
            MediaControlEvent::Pause | MediaControlEvent::Stop if playing => drop(self.player.toggle()),
            MediaControlEvent::Next => self.player.next(),
            MediaControlEvent::Previous => self.player.prev(),
            MediaControlEvent::SetPosition(at) => self.player.seek(at.0),
            _ => {}
        }
    }

    fn save_queue(&self) {
        if let Some(saved) = self.player.saved() {
            saved.save(self.backend.data_dir());
        }
    }

    fn tick(&mut self) {
        if self.accounts_stale {
            self.show_accounts();
        }
        if self.expired && !menu_open() && !dialog_open(&self.frame) {
            self.expired = false;
            self.ask(Ask::SignIn { expired: true });
        }
        // Closing saves it too, with how far into the song it is; this is for when the app
        // doesn't get to.
        if std::mem::take(&mut self.unsaved) {
            self.save_queue();
        }
        self.player.sync_media();
        let news = self.scrobbles.news();
        if !news.is_empty() {
            self.show_accounts();
            self.say(&news.join(". "));
        }
        self.scrobbles.sync(&self.backend, &self.player);
        // Where NVDA+End reads it.
        let status = self.playing_text().unwrap_or_else(|| crate::tr!("wx-nothing-playing").to_owned());
        if status != self.status {
            self.frame.set_status_text(&status, 0);
            self.status = status;
        }
    }

    fn playing_text(&self) -> Option<String> {
        let song = song_by(self.player.current()?);
        let time = |d: Duration| rows::time(d.as_secs());
        let (position, length) = (time(self.player.position()), time(self.player.duration().unwrap_or_default()));
        Some(if self.player.playing() || self.player.loading() {
            crate::tr!("wx-playing-status", song = song, position = position, length = length)
        } else {
            crate::tr!("wx-paused-status", song = song, position = position, length = length)
        })
    }

    fn on_resp(&mut self, resp: Resp) {
        match resp {
            Resp::Home(page) => {
                self.finish(&Load::Source(Source::Home));
                self.home = page.shelves;
                self.on_home(page.continuation);
            }
            Resp::HomeMore(page) => {
                self.home.extend(page.shelves);
                self.on_home(page.continuation);
            }
            Resp::Explore(e) => {
                self.finish(&Load::Source(Source::Explore));
                self.set_root(Tab::Explore, rows::explore(&e), Select::Keep);
                self.set_root(Tab::Moods, rows::moods(&e.moods), Select::Keep);
            }
            Resp::Library(l) => {
                self.finish(&Load::Source(Source::Library));
                for (i, (cards, failed)) in [(l.playlists, l.playlists_failed), (l.albums, l.albums_failed), (l.artists, l.artists_failed)].into_iter().enumerate() {
                    if !failed {
                        self.library[i] = Some(cards);
                    } else if self.library[i].is_none() {
                        self.set_root(Tab::LIBRARY[i], vec![Row::Retry], Select::Keep);
                    }
                }
                self.show_library();
                if let Some(what) = self.adding.take() {
                    if self.library[0].is_some() {
                        self.ask(Ask::Add(what));
                    } else {
                        self.say(crate::tr!("wx-playlists-failed"));
                    }
                }
            }
            Resp::History(tracks) => {
                self.finish(&Load::Source(Source::History));
                self.set_root(Tab::History, rows::tracks(&tracks), Select::Keep);
            }
            Resp::Search(results) => self.on_search(results),
            Resp::SearchMore { query, scope: Scope::Everywhere, section, token, tracks, continuation } => {
                self.on_search_more(&query, section, &token, tracks, continuation);
            }
            Resp::Collection { load, mut c, more } => {
                let what = self.loads.remove(&load);
                self.edits.correct_songs(&mut c, !more);
                if let Some(Load::Own(what)) = what {
                    self.on_own_playlist(c, what);
                } else if let Some(Load::Again(view)) = what {
                    self.on_loaded_again(view, load, c, !more);
                } else if let Some(Load::Collection(tab)) = what {
                    let hidden = c.tracks.iter().filter(|t| self.hides(t)).count();
                    let count = c.count.unwrap_or(0).max(c.tracks.len() as u64) as usize - hidden;
                    self.push(tab, c.title.clone(), rows::tracks(&c.tracks), load, None);
                    if tab == self.tab {
                        self.say(&crate::tr!("wx-opened", title = c.title.as_str(), count = count));
                    }
                    if let Some(view) = self.pages[tab as usize].views.last_mut() {
                        if c.is_album {
                            view.album = Some(c.id);
                        } else {
                            (view.list, view.whole) = (Some(c), !more);
                        }
                    }
                }
            }
            Resp::CollectionMore { load, tracks, set_ids, more, failed, .. } => {
                for tab in Tab::ALL {
                    let page = &mut self.pages[tab as usize];
                    let top = page.views.len() - 1;
                    if let Some(at) = page.views.iter().position(|v| v.load == load && v.load != 0) {
                        let view = &mut page.views[at];
                        if let Some(c) = &mut view.list {
                            c.tracks.extend(tracks.iter().cloned());
                            c.set_ids.extend(set_ids.iter().cloned());
                            view.whole = !more && !failed;
                            self.edits.correct_songs(c, view.whole);
                            view.all = rows::tracks(&c.tracks);
                        } else {
                            view.all.extend(rows::tracks(&tracks));
                        }
                        if at == top {
                            self.show(tab, Select::Keep);
                        }
                    }
                }
            }
            Resp::Artist(a) => self.on_artist(a),
            Resp::ArtistReleases { id, asked, shelf, page: found } => {
                let mut changed = None;
                for tab in Tab::ALL {
                    let views = &mut self.pages[tab as usize].views;
                    let top = views.len() - 1;
                    for (i, view) in views.iter_mut().enumerate() {
                        if let Some(a) = view.artist.as_mut().filter(|a| a.id == id && a.asked == asked)
                            && let Some(shelf) = a.releases.get_mut(shelf)
                        {
                            shelf.finish(found.clone(), &Link { name: a.name.clone(), id: Some(id.clone()) });
                            view.all = rows::artist(a);
                            if i == top {
                                changed = Some(tab);
                            }
                        }
                    }
                }
                if let Some(tab) = changed {
                    self.show(tab, Select::Keep);
                }
            }
            Resp::Mood(m) => {
                if let Some(tab) = Tab::ALL.into_iter().find(|t| self.finish(&Load::Mood(*t, m.params.clone()))) {
                    if tab == self.tab {
                        self.say(&m.title);
                    }
                    self.push(tab, m.title, rows::shelves(&m.shelves), 0, None);
                }
            }
            Resp::PlayQueue { tracks, title, .. } if tracks.is_empty() => self.say(&crate::tr!("wx-no-songs", title = title.as_str())),
            Resp::PlayQueue { tracks, .. } => self.player.play_all(tracks),
            Resp::SongsOf { load, title, tracks } => {
                if let Some(Load::Songs(to)) = self.loads.remove(&load) {
                    self.on_songs(to, title, tracks);
                }
            }
            Resp::PlaylistCreated { id, title, songs } => {
                self.edits.made(&id, &title);
                self.last_playlist = Some(id);
                self.show_library();
                self.reload_library();
                self.say(&if songs == 0 { crate::tr!("wx-created", title = title.as_str()) } else { crate::tr!("wx-created-with", title = title.as_str(), count = songs) });
            }
            Resp::AddedToPlaylist { id, video_ids, error: None, .. } => self.on_added(&id, &video_ids),
            Resp::AddedToPlaylist { id, video_ids, error: Some(e), .. } => {
                // Some of a long list may be in.
                if self.answered(&id, &video_ids).is_some_and(|s| s.from.is_some()) {
                    self.load_lists_again(&id);
                    self.reload_library();
                }
                self.say(&e);
            }
            Resp::AlreadyInPlaylist { id, tracks, .. } => {
                let video_ids: Vec<String> = tracks.iter().map(|t| t.id.clone()).collect();
                if let Some(track) = self.answered(&id, &video_ids).and_then(|s| s.tracks.into_iter().next()) {
                    let title = self.playlist_title(&id).unwrap_or_default();
                    self.ask(Ask::Twice { id, title, track });
                }
            }
            Resp::PlaylistChanged { id, change } if change != PlaylistChange::SavedToLibrary => self.on_playlist_changed(&id, change),
            Resp::RemoveFailed { id, error, .. } => {
                self.edits.removal_failed(&id);
                self.load_lists_again(&id);
                self.say(&error);
            }
            Resp::DeleteFailed { error } => self.say(&error),
            Resp::PlaylistMoved { id, ok: false, .. } => {
                self.load_lists_again(&id);
                self.say(crate::tr!("status-playlist-move-failed"));
            }
            Resp::Liked { like: true, video_id, .. } => {
                self.on_liked(video_id.clone());
                self.say_rated(&video_id, |song| crate::tr!("wx-liked", song = song));
            }
            Resp::Liked { like: false, video_id, other } => {
                self.on_unliked([video_id.clone()].into_iter().chain(other));
                self.say_rated(&video_id, |song| crate::tr!("wx-unliked", song = song));
            }
            // One that was refused, or a song and its video that weren't both taken.
            Resp::LikedMany { like: true, failed, .. } if !failed.is_empty() => {
                self.liking.retain(|t| !failed.contains(t.stands_for.as_ref().unwrap_or(&t.id)));
                self.say(crate::tr!("wx-like-failed"));
            }
            Resp::LikedMany { like: false, video_ids, others, .. } => {
                self.on_unliked(video_ids.into_iter().chain(others));
                self.say(crate::tr!("status-unlike-failed"));
            }
            Resp::Disliked { video_id, ok, .. } => {
                if ok {
                    self.on_unliked([video_id.clone()]);
                    self.note_rating(video_id.clone(), SongRating::Dislike);
                    self.say_rated(&video_id, |song| crate::tr!("wx-disliked", song = song));
                } else {
                    self.say(crate::tr!("status-dislike-failed"));
                }
            }
            Resp::RatingRemoved { video_id, ok, .. } => {
                if ok {
                    self.note_rating(video_id.clone(), SongRating::Indifferent);
                    self.say_rated(&video_id, |song| crate::tr!("wx-undisliked", song = song));
                } else {
                    self.say(crate::tr!("status-undislike-failed"));
                }
            }
            Resp::Link { link, found, .. } => self.on_link(&link, found),
            Resp::SongRating { round, rating, .. } => self.on_rating(round, rating),
            Resp::Subscribed { channel_id, on, ok } => self.on_subscribed(&channel_id, on, ok),
            Resp::PlaylistChanged { id, .. } => {
                // An album's answer goes by its playlist's id, so the one asked first is it.
                let playlist = Target::Playlist(id);
                let mut asked: Vec<_> = self.loads.iter().filter_map(|(load, l)| if let Load::Save(t, _) = l { Some((*load, t.clone())) } else { None }).collect();
                asked.sort_by_key(|(load, _)| *load);
                let target = asked.iter().find(|(_, t)| *t == playlist).or_else(|| asked.iter().find(|(_, t)| matches!(t, Target::Album(_))));
                if let Some((_, target)) = target.cloned() {
                    self.on_saved(&target, true);
                }
            }
            Resp::RemovedFromLibrary { target, result: Ok(_) } => self.on_saved(&target, false),
            Resp::RemovedFromLibrary { target, result: Err(e) } => {
                self.loads.retain(|_, l| !matches!(l, Load::Save(t, _) if *t == target));
                self.say(&e);
            }
            Resp::LoggedIn(on) => self.on_logged_in(on),
            Resp::Channels(c) => {
                self.channels = Some(c);
                self.show_accounts();
            }
            Resp::SwitchedChannel { page_id, epoch, error } => self.on_switched_channel(page_id, epoch, error),
            Resp::Account { name, .. } => {
                if std::mem::take(&mut self.name_account) && let Some(name) = &name {
                    self.say(&crate::tr!("wx-account", name = name.as_str()));
                }
                self.account = name;
                self.show_accounts();
            }
            Resp::Lyrics { video_id, lyrics, custom, .. } => self.on_lyrics(&video_id, &lyrics, custom),
            Resp::LoadFailed { load, failed } => {
                if let Some(what) = self.loads.remove(&load) {
                    self.on_load_failed(&what);
                    self.on_resp(*failed);
                }
            }
            Resp::Error(e) => self.say(&e),
            Resp::Offline { .. } => self.say(crate::tr!("wx-offline")),
            _ => {}
        }
    }

    fn on_home(&mut self, continuation: Option<String>) {
        let home = rows::home(&self.home, self.hl);
        self.home_pages += 1;
        log::debug!("home page {}: {:?}", self.home_pages, self.home.iter().map(|s| (&s.title, s.own, s.speed_dial)).collect::<Vec<_>>());
        let more = continuation.filter(|_| self.home_pages < HOME_PAGES);
        for (tab, mut rows) in Tab::HOME.into_iter().zip([home.for_you, home.mixes, home.suggestions]) {
            // The page that has them may be still to come.
            if rows.is_empty() && more.is_some() {
                rows.push(Row::Info(crate::tr!("wx-loading").to_owned()));
            }
            // Quick picks and Listen again are an account's.
            if rows.is_empty() && !self.logged_in {
                rows.push(Row::SignIn);
            }
            self.set_root(tab, rows, Select::Keep);
        }
        if let Some(token) = more {
            self.backend.request(Req::HomeMore(token, self.home_videos));
        }
    }

    fn on_search(&mut self, results: SearchResults) {
        if !self.finish(&Load::Search(results.query.clone())) {
            return;
        }
        let all = rows::search(&results);
        let count = self.shown(all.clone()).iter().filter(|r| !matches!(r, Row::Heading(_) | Row::More { .. })).count();
        let told = if count == 0 { crate::tr!("wx-no-results", query = results.query.as_str()) } else { crate::tr!("wx-found", count = count) };
        self.results = Some(results);
        let all = if all.is_empty() { vec![Row::Info(told.clone())] } else { all };
        self.set_root(Tab::Search, all, Select::Start);
        // From the field to what it found, unless the listener has gone elsewhere.
        if self.tab == Tab::Search && self.field.has_focus() && count > 0 {
            self.pages[Tab::Search as usize].list.set_focus();
        }
        self.say(&told);
    }

    fn on_search_more(&mut self, query: &str, section: SearchSection, token: &str, tracks: Vec<Track>, continuation: Option<String>) {
        let Some(r) = self.results.as_mut().filter(|r| r.query == query) else { return };
        let (list, more) = match section {
            SearchSection::Songs => (&mut r.tracks, &mut r.tracks_more),
            SearchSection::Videos => (&mut r.videos, &mut r.videos_more),
            _ => return,
        };
        // Answered already.
        if more.as_deref() != Some(token) {
            return;
        }
        // The first new song takes the selection from the row that asked for them.
        let first = list.len();
        list.extend(tracks);
        *more = continuation;
        let hide = self.choices.hide_explicit;
        let id = list[first..].iter().find(|t| !(hide && t.explicit)).map(|t| t.id.clone());
        let all = rows::search(r);
        let rows = self.shown(all.clone());
        let to = id.and_then(|id| rows.iter().rposition(|row| matches!(row, Row::Song { track, .. } if track.id == id)));
        let root = &self.pages[Tab::Search as usize].views[0];
        let select = to.map_or(Select::Keep, |i| Select::Key(rows::keys(root.id, &rows)[i]));
        self.set_root(Tab::Search, all, select);
    }

    fn on_artist(&mut self, mut a: ArtistPage) {
        for on in [true, false] {
            if self.finish(&Load::Subscribe(a.id.clone(), on)) {
                // Done already, elsewhere: the library here only didn't know.
                if a.subscribed == on {
                    self.edits.kept(Target::Artist(a.id), &a.name, on);
                    self.show_library();
                    return self.say(&if on { crate::tr!("wx-subscribed", name = a.name) } else { crate::tr!("wx-unsubscribed", name = a.name) });
                }
                return self.subscribe(a.id, a.name, a.channel_id, on);
            }
        }
        let Some(tab) = Tab::ALL.into_iter().find(|t| self.finish(&Load::Artist(*t, a.id.clone()))) else { return };
        for (shelf, releases) in a.releases.iter_mut().enumerate() {
            if let Some(source) = releases.start() {
                self.backend.request(Req::ArtistReleases { id: a.id.clone(), asked: a.asked, shelf, source });
            }
        }
        if tab == self.tab {
            self.say(&a.name);
        }
        self.push(tab, a.name.clone(), rows::artist(&a), 0, Some(a));
    }

    fn on_load_failed(&mut self, what: &Load) {
        match what {
            Load::Source(source) => {
                self.asked.retain(|s| s != source);
                if *source == Source::Library {
                    self.adding = None;
                }
                for tab in Tab::ALL.into_iter().filter(|t| t.source() == *source) {
                    // One loaded before keeps what it has.
                    if matches!(self.pages[tab as usize].views[0].all[..], [Row::Info(_)]) {
                        self.set_root(tab, vec![Row::Retry], Select::Keep);
                    }
                }
            }
            Load::Search(_) => self.set_root(Tab::Search, vec![Row::Retry], Select::Start),
            _ => {}
        }
    }

    fn on_logged_in(&mut self, on: bool) {
        self.start_over(on);
        self.name_account = on;
        self.expired = !on && !std::mem::take(&mut self.signing_out);
        if on {
            self.backend.request(Req::Channels);
        }
        self.say(if on { crate::tr!("wx-signed-in") } else { crate::tr!("wx-signed-out") });
    }

    /// Everything shown was the last account's, or its last channel's.
    fn start_over(&mut self, signed_in: bool) {
        self.logged_in = signed_in;
        self.account = None;
        self.channels = None;
        if signed_in {
            self.backend.request(Req::Account);
        }
        self.show_accounts();
        self.asked.clear();
        self.loads.clear();
        (self.adding, self.last_playlist) = (None, None);
        self.library = [None, None, None];
        self.subscribing.clear();
        self.rated.clear();
        self.rating = None;
        self.rating_names.clear();
        self.listed = Listed::default();
        self.liking.clear();
        self.link = None;
        self.sent.clear();
        self.changing.clear();
        self.asks.clear();
        self.edits = Edits::default();
        for tab in Tab::ALL.into_iter().filter(|t| t.source() != Source::None) {
            self.pages[tab as usize].views.truncate(1);
            self.set_root(tab, vec![Row::Info(crate::tr!("wx-loading").to_owned())], Select::Start);
        }
        self.load(Source::Home);
        self.load(self.tab.source());
        if signed_in {
            self.load(Source::Library);
        }
    }
}

/// The songs in Liked Music by id, each with the video it stands in for.
#[derive(Default)]
struct Listed {
    songs: HashMap<String, Option<String>>,
    /// The numbers they load under.
    loads: Vec<u64>,
}

impl Listed {
    fn add(&mut self, t: &Track) {
        self.songs.insert(t.id.clone(), t.stands_for.clone());
        // The video itself, played from elsewhere.
        if let Some(video) = &t.stands_for {
            self.songs.insert(video.clone(), None);
        }
    }

    fn remove(&mut self, ids: &[String]) {
        self.songs.retain(|id, video| !ids.contains(id) && !video.as_ref().is_some_and(|v| ids.contains(v)));
    }

    fn has(&self, id: &str) -> bool {
        self.songs.contains_key(id)
    }

    fn stands_for(&self, id: &str) -> Option<String> {
        self.songs.get(id).cloned().flatten()
    }
}

/// Whether to like the song (`like` off: dislike it), or take that away again. `now` is its
/// rating as YouTube gives it. A song listed in Liked Music is liked even when that says
/// nothing, or that it's unrated: the like can be its other version's. `None`: there's no
/// telling, and liking a song that's liked already would only sound like a change.
fn turns_on(like: bool, now: Option<SongRating>, listed: bool) -> Option<bool> {
    match (like, now) {
        (true, Some(SongRating::Like)) | (false, Some(SongRating::Dislike)) => Some(false),
        (true, Some(SongRating::Dislike)) | (false, Some(_)) => Some(true),
        (true, Some(SongRating::Indifferent)) => Some(!listed),
        (true, None) => listed.then_some(false),
        (false, None) => listed.then_some(true),
    }
}

/// A brand channel often has the account's name: the handle, or that there's no channel,
/// tells them apart.
fn channel_label(c: &crate::ytm::Channel) -> String {
    match &c.handle {
        Some(handle) => format!("{} ({handle})", c.name),
        None if c.has_channel => c.name.clone(),
        None => crate::tr!("settings-no-channel", name = c.name.as_str()),
    }
}

/// Whether one of the app's menus is open.
#[cfg(windows)]
fn menu_open() -> bool {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{GUI_INMENUMODE, GUITHREADINFO, GetGUIThreadInfo};
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: a struct of the size it says, filled in for this thread.
    unsafe { GetGUIThreadInfo(GetCurrentThreadId(), &mut info) }.is_ok() && info.flags.contains(GUI_INMENUMODE)
}

#[cfg(not(windows))]
fn menu_open() -> bool {
    false
}

/// Whether a dialog keeps the window from being used.
#[cfg(windows)]
fn dialog_open(frame: &Frame) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    // SAFETY: the window is there for as long as the app's state is.
    !unsafe { IsWindowEnabled(HWND(frame.get_handle().cast())) }.as_bool()
}

#[cfg(not(windows))]
fn dialog_open(frame: &Frame) -> bool {
    !frame.is_enabled()
}

fn song_by(t: &Track) -> String {
    let artist = t.artist_line();
    if artist.is_empty() { t.title.clone() } else { crate::tr!("wx-song-by", title = t.title.as_str(), artist = artist) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_in_liked_music_loses_its_like_whatever_youtube_says_of_it() {
        for now in [Some(SongRating::Like), Some(SongRating::Indifferent), None] {
            assert_eq!(turns_on(true, now, true), Some(false), "{now:?}");
        }
        assert_eq!(turns_on(true, Some(SongRating::Dislike), true), Some(true));
        assert_eq!(turns_on(false, None, true), Some(true));
    }

    #[test]
    fn a_song_not_known_to_be_rated_goes_by_what_youtube_says() {
        assert_eq!(turns_on(true, Some(SongRating::Indifferent), false), Some(true));
        assert_eq!(turns_on(true, Some(SongRating::Like), false), Some(false));
        assert_eq!(turns_on(false, Some(SongRating::Dislike), false), Some(false));
        assert_eq!(turns_on(false, Some(SongRating::Like), false), Some(true));
        assert_eq!((turns_on(true, None, false), turns_on(false, None, false)), (None, None));
    }

    #[test]
    fn a_liked_video_and_the_song_it_shows_as_are_one() {
        let mut listed = Listed::default();
        let song = Track { id: "song".into(), stands_for: Some("video".into()), ..Default::default() };
        listed.add(&song);
        assert!(listed.has("song") && listed.has("video"));
        assert_eq!((listed.stands_for("song"), listed.stands_for("video")), (Some("video".into()), None));
        listed.remove(&["video".into()]);
        assert!(!listed.has("song") && !listed.has("video"));
        listed.add(&song);
        listed.remove(&["song".into(), "video".into()]);
        assert!(listed.songs.is_empty());
    }
}
