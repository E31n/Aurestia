# Playlists and liked songs.

title = Playlists
count = { $count ->
    [one] { $count } playlist
   *[other] { $count } playlists
}
liked-songs = Liked songs
new-playlist = New playlist
import = Import a playlist file
import-partly = Matched { $found } songs. Couldn’t find { $missing } in your library.
import-nothing = None of the songs in this file are in your library.
export = Save as a file
export-done = The playlist was saved.
export-failed = The playlist could not be saved.
more = More
rename = Rename
cover = Playlist cover
cover-auto = Automatic
cover-first = First song
cover-file = Choose image…
delete = Delete
delete-title = Delete “{ $name }”?
delete-help = The songs stay in your library. A deleted playlist does not come back.
name-label = Playlist name
name-placeholder = Name of the playlist
save = Save
cancel = Cancel

no-playlists-title = No playlists yet
no-playlists-help = Pick songs from your library and choose Add to playlist, or start with a smart playlist that updates itself.
load-failed = Couldn’t load playlists
load-help = Check your sources and try again.

liked-empty-title = No liked songs yet
liked-empty-help = Press the heart on a song to keep it here.

not-found-title = Playlist not found
not-found-help = It may have been deleted.

empty-title = No songs here
empty-help = Drag songs here or add them from your library.
smart-empty-title = No songs match these rules
smart-empty-help = Edit the rules to include more songs.
empty-action = Find songs

remove = Remove from playlist
move-up = Move up
move-down = Move down

sort-order = Playlist order
sort-title = Title
sort-artist = Artist
sort-album = Album
sort-length = Length
sorted-hint = Sorted by { $by }. Choose Playlist order to drag songs.

conflict-title = This playlist changed somewhere else
conflict-yours = Your copy: { $name }, { $songs }, { $length }
conflict-theirs = The copy on the server is different.
conflict-keep-mine = Keep mine
conflict-take-theirs = Take theirs

source-local = Local
source-plus-local = { $name } + local
source-many = Multiple servers
source-many-local = Multiple servers + local
source-unknown = Source unavailable
sync-local = Unsynced
sync-synced = Synced
sync-server = Synced · server songs only
sync-waiting = Unsynced · pending
sync-conflict = Unsynced · conflict
sync-unknown = Sync unknown
share = Share
share-copied = Copied the song titles and artists.
share-failed = Couldn’t copy the full track list.

song-source = Source · { $name }
clear-selection = Clear selection
