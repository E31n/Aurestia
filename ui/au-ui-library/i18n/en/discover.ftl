# Mixes, recent listening and statistics.

tab-mixes = Mixes
tab-recent = Recent
tab-stats = Statistics
tabs-label = Discover pages

# Mixes.
mixes-title = Mixes
mixes-subtitle = Quick ways back into your music
mixes-count = { $count ->
    [one] { $count } mix
   *[other] { $count } mixes
}
mixes-empty-title = No mixes yet
mixes-empty-help = As you add and play songs, mixes made from your own listening will appear here.
mix-play = Play { $name }
because-you-like = Because you like { $name }

mix-for-you = For you
mix-for-you-why = A daily selection from your library
mix-song-radio = Song radio
mix-song-radio-why = Songs that feel like this one
mix-vibe-radio = Vibe radio
mix-vibe-radio-why = More with a matching mood
mix-forgotten-favorites = Forgotten favorites
mix-forgotten-favorites-why = Songs you loved a while ago
mix-recently-added = Recently added
mix-recently-added-why = New arrivals in your library
mix-on-this-day = On this day
mix-on-this-day-why = Songs from this date in past years
mix-most-played = Most played
mix-most-played-why = The songs you return to most
mix-fallback = Mix
mix-fallback-why = Picked from your library

# Recent.
recent-title = Recent
recent-subtitle = What arrived, what played, and past years
recent-added = Added
recent-played = Played
recent-on-this-day = On this day
recent-empty-title = Nothing recent yet
recent-empty-help = Newly added albums, played songs, and past memories on this date will appear here.
recent-added-empty = Albums and songs you add will show up here.
recent-played-empty = Songs you listen to will show up here.
recent-on-this-day-empty = Once you have listened over a year, songs from this date will return here.
recent-unknown-item = Saved item

# Statistics.
stats-title = Statistics
stats-subtitle = Your listening over time
stats-local-note = Listening history on this device
stats-range-label = Time range
range-week = Week
range-month = Month
range-year = Year
range-all = All time

stats-empty-title = No listening history yet
stats-empty-help = Play a few songs and your top picks, streak, and listening times will appear here.

stat-total-time = Total time
stat-plays = Plays
stat-streak = Streak
stat-discovered = Discovered
streak-days = { $count ->
    [one] { $count } day
   *[other] { $count } days
}

top-songs = Top songs
top-artists = Top artists
top-albums = Top albums
top-empty = Nothing ranked in this range yet.
play-count = { $count ->
    [one] { $count } play
   *[other] { $count } plays
}

heatmap-title = Listening by day and hour
heatmap-by-day = By day
heatmap-by-hour = By hour
heatmap-empty = Listening activity by day and hour will appear here after you play a few songs.
heatmap-hour-summary = Busiest hour · { $peak_hour }
heatmap-summary = Activity spans { $days } active days. Busiest day: { $peak_day }. Busiest hour: { $peak_hour }.
heatmap-day-cell = { $day }: { $time }
heatmap-hour-cell = { $hour }:00: { $time }
heatmap-legend-low = Less
heatmap-legend-high = More

day-mon = Mon
day-tue = Tue
day-wed = Wed
day-thu = Thu
day-fri = Fri
day-sat = Sat
day-sun = Sun

share-button = Share picture
share-close = Close preview
share-title = Your listening summary
share-footer = Made locally in Aurestia
share-note = Contains only your listening summary. No server addresses or source names are included.
share-top-songs = Top songs
share-top-artists = Top artists

time-hours-minutes = { $hours }h { $minutes }m
time-minutes = { $minutes }m
time-seconds = { $seconds }s
time-none = 0m

week-artists = Top artists this week
load-failed = Couldn’t load this page
load-help = Try again in a moment.
