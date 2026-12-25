# Songs, albums and artists.

songs-title = Songs
albums-title = Albums
artists-title = Artists
album-page-title = Album
artist-page-title = Artist

artists = { $count ->
    [one] { $count } artist
   *[other] { $count } artists
}

play = Play
shuffle = Shuffle

empty-title = Your library is empty
empty-help = Add a folder or connect a server to bring your music here.
empty-action = Add music
arriving = Reading { $source }. The songs appear here as soon as they are known.
arriving-of = Reading { $source }: { $done } of { $total } songs

album-not-found-title = Album not found
album-not-found-help = It may have been removed from your library.
artist-not-found-title = Artist not found
artist-not-found-help = They may have been removed from your library.

various-artists = Various artists

disc = Disc { $number }

top-songs = Top songs
appears-on = Appears on
no-top-songs = No top songs yet
no-albums = No albums yet
no-appearances = No appearances yet
