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

sort-albums-label = Sort albums
albums-sort-title = Title
albums-sort-artist = Artist
albums-sort-year = Year
albums-sort-added-newest = Newest first
albums-sort-added-oldest = Oldest first
albums-sort-reverse = Reverse

filter-albums-label = Filter albums
albums-filter-all = All albums
albums-filter-compilations = Compilations
albums-filter-source = One source
albums-filter-empty-title = No matching albums
albums-filter-empty-help = No albums match this filter.
albums-show-all = Show all albums

albums-layout-grid = Grid view
albums-layout-list = List view

filter-songs-label = Filter songs
songs-filter-all = All songs
songs-filter-liked = Liked songs
songs-filter-source = One source

artist-overview = Overview
artist-bio = Biography
artist-no-bio = No biography is available from your music servers.
no-artists-title = No artists yet
no-artists-help = Artists appear here when your songs have artist credits.
play-disc = Play disc { $number }
filter-songs = Filter songs
no-matching-songs = No matching songs
