# The accessible interface (src/wx).
wx-app-name = YamJam
wx-title-search = Search results for { $query }
wx-title-other-running = Close the original first
wx-other-running = The original Aeri is running with the same account. Two copies running together can sign you out of Google, so close it first, from its tray icon too, and then open YamJam again.

# Tabs
wx-tab-for-you = For you
wx-tab-mixes = Mixes
wx-tab-suggestions = Suggestions
wx-tab-explore = New and charts
wx-tab-moods = Moods and genres
wx-tab-playlists = Playlists
wx-tab-albums = Albums
wx-tab-artists = Artists
wx-tab-history = History
wx-tab-queue = Queue
wx-tab-search = Search

# Menus
wx-menu-file = &File
wx-menu-playback = &Playback
wx-menu-item = &Selected
wx-menu-go = &Go
wx-menu-accounts = &Accounts
wx-menu-help = &Help
wx-sign-in = &Sign in to Google…
wx-switch-account = S&witch Google account…
wx-sign-out-menu = Sign &out…
wx-google-account = &Google: { $name }
wx-google-signed-in = &Google: signed in
wx-google-signed-out = &Google: not signed in
wx-channels = &Channel
wx-lastfm-account = &Last.fm: { $name }
wx-lastfm-none = &Last.fm: not connected
wx-listenbrainz-account = Listen&Brainz: { $name }
wx-listenbrainz-none = Listen&Brainz: not connected
wx-connect = &Connect…
wx-disconnect = &Disconnect
# $service: Last.fm or ListenBrainz.
wx-title-connect = Connect { $service }
wx-connected = { $service } connected as { $name }
wx-disconnected = { $service } disconnected
wx-disconnected-by = { $service } no longer accepts your sign-in. Connect it again from the Accounts menu
wx-lastfm-allow = Opening Last.fm in your browser. Allow YamJam there
wx-listenbrainz-token = User token:
wx-listenbrainz-page = &Get your token on listenbrainz.org
wx-listenbrainz-server = Server address, only if it isn't listenbrainz.org:
wx-title-token-needed = Token needed
wx-token-needed = Paste your ListenBrainz user token first.
wx-title-sign-in = Sign in to Google
wx-sign-in-body = YamJam plays music from YouTube Music. Sign in to Google to get your playlists, likes and suggestions.
wx-sign-in-now = Sign in
wx-not-now = Not now
wx-title-sign-out = Sign out?
wx-sign-out-body = Your library, likes and suggestions won't show until you sign in again.
wx-sign-out = Sign out
wx-cancel = Cancel
wx-open-link = &Open link…
wx-title-open-link = Open link
wx-link-field = Link from YouTube, Spotify, Apple Music, Shazam or TikTok:
wx-open-link-button = Open
wx-title-link-needed = Not a link YamJam can open
wx-link-needed = Paste a link to a song, album, artist or playlist. Spotify and Apple Music links can be to songs or albums.
wx-opening-link = Opening link
wx-link-spotify-playlist = Spotify playlists can't be opened here, only songs and albums
wx-link-not-here = YamJam doesn't have listen together or themes, so this link can't be opened
wx-refresh = &Refresh this tab
wx-settings = Se&ttings…
wx-keys = &Keyboard shortcuts…
wx-exit = E&xit
wx-play-pause = &Pause or resume
wx-next = &Next song
wx-previous = Pre&vious song
wx-volume-up = Volume &up
wx-volume-down = Volume &down
wx-now-playing = &What's playing
wx-show-lyrics = L&yrics for playing song…
wx-like-playing = &Like or unlike playing song
wx-dislike-playing = D&islike playing song, or remove dislike
wx-shuffle = &Shuffle
# In the Keyboard shortcuts dialog, for commands without a menu item that says it.
wx-repeat-change = Change what repeats
wx-seek-forward = Skip forward 10 seconds
wx-seek-back = Skip back 10 seconds
wx-next-section = Next section of a list
wx-previous-section = Previous section of a list
wx-repeat-off = &Repeat: off
wx-repeat-all = &Repeat: all songs
wx-repeat-one = &Repeat: playing song
wx-announce = &Announce songs as they start
wx-play-or-open = Play or &open
wx-open-list = Open son&g list, or play whole list
wx-play = &Play
wx-open = &Open
wx-open-songs = Open son&g list
wx-play-list = Play &whole list
wx-play-next = Play &next
wx-add-queue = Add to &queue
wx-remove-queue = Re&move from queue
wx-remove-playlist = Re&move from playlist
wx-remove-either = Re&move from queue or playlist
wx-add-playlist = Add to pla&ylist…
wx-move-up = Move &up in playlist
wx-move-down = Move &down in playlist
wx-new-playlist = &New playlist…
wx-edit-playlist = &Edit playlist…
wx-delete-playlist = Dele&te playlist…
wx-start-radio = Start &radio
wx-like = &Like or unlike selected song
wx-dislike = D&islike selected song, or remove dislike
wx-save = Sa&ve to library
wx-unsave = Remo&ve from library
wx-subscribe = Subs&cribe to artist
wx-unsubscribe = Unsubs&cribe from artist
wx-go-artist = Go to a&rtist
wx-go-album = Go to al&bum
wx-back = &Back
wx-search = &Search

# Playlists
wx-title-add = Add { $song } to a playlist
wx-add-to = Playlist:
wx-new-playlist-row = New playlist…
wx-add = Add
wx-title-new-playlist = New playlist
wx-title-edit-playlist = Edit { $title }
wx-playlist-name = &Name:
wx-playlist-description = &Description (optional):
wx-playlist-visibility = &Visibility:
wx-private = Private: only you can see it
wx-unlisted = Unlisted: anyone with the link can see it
wx-public = Public: anyone can find it
wx-visibility-same = Don't change
wx-create = Create
wx-save-changes = Save
wx-title-name-needed = Name needed
wx-name-needed = Type a name for the playlist.
wx-title-delete-playlist = Delete playlist?
wx-delete-playlist-body = “{ $title }” will be deleted from your YouTube Music account. This can't be undone.
wx-delete = Delete
wx-title-twice = Already in the playlist
wx-twice-body = “{ $song }” is already in “{ $title }”. Add it again?
wx-add-anyway = Add again
# For a command that takes a song, used on something else. $kind: album, playlist, artist or other.
wx-only-songs-playlist = { $kind ->
    [artist] Artists can't be added to a playlist, only songs, albums and playlists
   *[other] Select a song first
}
wx-only-songs-queue = { $kind ->
    [artist] Artists can't be added to the queue, only songs, albums and playlists
   *[other] Select a song first
}
wx-only-songs-radio = { $kind ->
    [album] You can't start a radio station from an album, only from a song
    [playlist] You can't start a radio station from a playlist, only from a song
    [artist] You can't start a radio station from an artist, only from a song
   *[other] Select a song first
}
wx-only-songs-rate = { $kind ->
    [album] Albums can't be liked or disliked, only songs
    [playlist] Playlists can't be liked or disliked, only songs
    [artist] Artists can't be liked or disliked, only songs
   *[other] Select a song first
}
wx-select-playlist = Select one of your playlists first
wx-not-yours = { $title } belongs to someone else, so it can't be changed
wx-not-in-yours = This only works on songs in a playlist you made
wx-playlists-failed = Your playlists didn't load. Try again.
wx-reload-first = Press F5 to refresh this playlist, then try again
wx-sorted = This playlist is sorted automatically, so its songs can't be moved
wx-first = Already first
wx-last = Already last
wx-moved = { $position } of { $count }
wx-added-to = Added to { $title }
# $from: the album or playlist the songs are all of. Those the playlist had already aren't added twice.
wx-added-all = { $title } now has { $count ->
    [one] { $count } song
   *[other] { $count } songs
} from { $from }
wx-no-songs-add = { $title } has no songs to add
wx-only-explicit = { $title } only has explicit songs, and those are hidden
wx-created = Created { $title }
wx-created-with = Created { $title } with { $count ->
    [one] the song
   *[other] { $count } songs
} in it

# Settings
wx-title-settings = Settings
wx-set-device = Output &device:
wx-set-even-volume = &Even out volume between songs
wx-set-high-quality = High audio &quality
wx-set-autoplay = &Keep playing similar songs when the queue ends
wx-set-hide-explicit = &Hide explicit songs
wx-set-check-updates = &Check for updates when the app opens
wx-ok = OK

# Updates
wx-check-updates = Check for &updates…
wx-title-updates = Updates
wx-report-problem = &Report a problem on GitHub
wx-about = &About YamJam…
wx-title-about = About
wx-title-startup-error = YamJam couldn't open
wx-about-label = About this app:
wx-about-text =
    YamJam { $version }
    A YouTube Music player for screen reader users.

    YamJam is built on Aeri (also called ytm-rs) by grapedjuice and its contributors, whose work makes everything here possible. It's a separate app: please report problems with YamJam to YamJam, not to Aeri.

    YamJam: { $home }
    Aeri: { $original }

    This is free software under the GNU General Public License, version 3 (GPL-3.0), and comes with no warranty. The source code is at the YamJam address above.

    YamJam isn't made or endorsed by YouTube or Google.
wx-about-home = &YamJam on GitHub
wx-about-original = Ae&ri on GitHub
wx-about-close = &Close
wx-cant-update = This copy can't update itself. Get the newest version from github.com/mehgcap/YamJam/releases.

# Lyrics
wx-title-lyrics = Lyrics for { $song }
wx-lyrics = Lyrics
wx-lyrics-jump = &Jump to line being sung
wx-dismiss = &Dismiss
wx-lyrics-not-playing = That song isn't playing any more
wx-lyrics-failed = No lyrics found, but some lyrics services didn't answer. Try again later.

# Lists
wx-search-field = Search for:
wx-results = Results
wx-section = { $title }, section
wx-loading = Loading…
wx-load-failed = This didn't load. Press Enter to try again.
wx-nothing-here = Nothing here
wx-sign-in-row = Sign in to Google to see this. Press Enter to sign in.
wx-queue-empty = The queue is empty
wx-search-start = Type a search above and press Enter
wx-no-results = No results for { $query }
wx-more-songs = More songs
wx-more-videos = More videos
wx-all-songs = All songs
wx-kind-song = song
wx-kind-video = video
wx-kind-album = album
wx-kind-playlist = playlist
wx-kind-artist = artist
wx-explicit = explicit
wx-top-result = Top result
wx-songs = Songs
wx-videos = Videos
wx-albums = Albums
wx-artists = Artists
wx-playlists = Playlists
wx-top-songs = Top songs
wx-new-albums = New albums and singles
wx-charts = Charts
wx-from-library = From your library
wx-similar = Similar artists
wx-queue-playing = Playing: { $song }

# Announcements
wx-opening = Opening { $title }
wx-starting = Starting { $title }
wx-no-songs = { $title } has no songs to play
wx-opened = { $title }, { $count ->
    [one] { $count } song
   *[other] { $count } songs
}
wx-found = { $count ->
    [one] { $count } result
   *[other] { $count } results
}
wx-playing-status = { $song }, { $position } of { $length }
wx-paused-status = Paused: { $song }, { $position } of { $length }
wx-song-by = { $title } by { $artist }
wx-nothing-playing = Nothing is playing
wx-paused = Paused
wx-volume = Volume { $percent }%
wx-queued = Added to the queue
wx-queued-next = Plays next
wx-queued-all = Added { $count ->
    [one] { $count } song
   *[other] { $count } songs
} from { $title } to the queue
wx-queued-all-next = { $count ->
    [one] { $count } song from { $title } plays next
   *[other] { $count } songs from { $title } play next
}
wx-removed = Removed from the queue
# $song: its title and artist.
wx-liked = Liked { $song }
wx-like-failed = Couldn't like that song
wx-unliked = Like removed from { $song }
wx-disliked = Disliked { $song }
wx-undisliked = Dislike removed from { $song }
wx-rating-unknown = Couldn't tell whether you've liked or disliked { $song }, so nothing was changed. Try again in a moment
wx-no-song = No song to rate
wx-select-keepable = Select an album, playlist or artist first
wx-library-loading = Your library is still loading. Try again in a moment.
wx-saved = Saved { $title } to your library
wx-unsaved = Removed { $title } from your library
wx-yours = You made this playlist. Use Delete playlist to remove it.
wx-subscribed = Subscribed to { $name }
wx-unsubscribed = Unsubscribed from { $name }
wx-no-subscribing = This artist can't be subscribed to
wx-shuffle-on = Shuffle on
wx-shuffle-off = Shuffle off
wx-repeats-off = Repeat off
wx-repeats-all = Repeat all songs
wx-repeats-one = Repeat playing song
wx-signed-in = Signed in
wx-account = Account: { $name }
wx-signed-out = Signed out
wx-signing-in = Opening the Google sign-in window
wx-offline = Can't reach YouTube Music
wx-queue-end = End of the queue
