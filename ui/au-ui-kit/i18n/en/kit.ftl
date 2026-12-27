# Texts of the controls themselves.

not-here-title = Not here yet
not-here-help = This part of the app is still being built.
close = Close
more = More
undo = Undo
dropdown-search = Search
page-first = First page
page-previous = Previous page
page-next = Next page
page-last = Last page
page-position = Page { $current } of { $count }

# Languages by their tag. The list is in `strings.rs`.
language = { $tag ->
    [ar] Arabic
    [bn] Bengali
    [ca] Catalan
    [cs] Czech
    [da] Danish
    [de] German
    [el] Greek
    [en] English
    [es] Spanish
    [fa] Persian
    [fi] Finnish
    [fr] French
    [gu] Gujarati
    [he] Hebrew
    [hi] Hindi
    [hu] Hungarian
    [id] Indonesian
    [it] Italian
    [ja] Japanese
    [kn] Kannada
    [ko] Korean
    [ml] Malayalam
    [mr] Marathi
    [ms] Malay
    [nl] Dutch
    [no] Norwegian
    [pa] Punjabi
    [pl] Polish
    [pt] Portuguese
    [pt-BR] Portuguese (Brazil)
    [ro] Romanian
    [ru] Russian
    [sv] Swedish
    [ta] Tamil
    [te] Telugu
    [th] Thai
    [tr] Turkish
    [uk] Ukrainian
    [ur] Urdu
    [vi] Vietnamese
    [zh] Chinese
    [zh-TW] Chinese (traditional)
   *[other] { $tag }
}

# What several screens say.
songs = { $count ->
    [one] { $count } song
   *[other] { $count } songs
}
albums = { $count ->
    [one] { $count } album
   *[other] { $count } albums
}

# Lists of songs and covers.
track-list = Songs
cover-grid = Covers
column-number = #
column-title = Title
column-artist = Artist
column-album = Album
column-duration = Length
column-added = Added
column-plays = Plays
column-rating = Rating
column-like = Liked
unknown-artist = Unknown artist
liked = Liked
not-liked = Not liked
rating-of = { $value } of 5 stars
selection-incomplete = Could not load the full selection. Select the songs again and retry.
no-tracks-title = No songs here
no-tracks-help = Songs appear here as soon as there are some.
drag-count = { $count ->
    [one] { $count } song
   *[other] { $count } songs
}

# The menu of one or more songs.
menu-play = Play
menu-play-next = Play next
menu-add-to-queue = Add to queue
menu-like = Like
menu-add-to-playlist = Add to playlist
menu-new-playlist = New playlist…
menu-playlist-name = Playlist name
menu-playlist-source = Keep on this device or choose one server to sync with.
menu-no-writable-server = Connect a server that supports playlist edits to enable sync.
menu-source-local = Local
menu-source-multiple = Multiple servers
menu-source-local-help = Save on this device without syncing.
menu-source-multiple-help = Combine songs from different servers and local folders. The playlist stays on this device and won’t sync.
menu-source-server-help = Sync with this server. Songs unavailable there stay on this device. Playlists with songs from multiple servers are unsynced.
menu-create = Create
menu-cancel = Cancel
menu-go-to-album = Go to album
menu-go-to-artist = Go to artist
menu-download = Download
menu-loading = Loading…
menu-no-playlists = No playlists yet

pack-installed = Installed
pack-busy = Installing…
pack-retry = Retry · { $size } MB
pack-install = Install · { $size } MB
pack-download = Download · { $size } MB
pack-install-animation = Install animation · { $size } MB
pack-download-animation = Download animation · { $size } MB

select-all = Select all songs
select-song = Select song { $number }
select-cover = Select { $name }
