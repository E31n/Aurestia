# au-provider-jellyfin

Music from a Jellyfin 10.11 server. Scans the user's **music** libraries, maps tracks into the library, resolves direct
or transcoded streams, fetches covers, favourites, playlists, lyrics, similar tracks and sends playback reports.
`capabilities()` promises `INDEXABLE`, `LIVE_SEARCH`, `LIKES`, `PLAYLISTS_READ`, `PLAYLISTS_WRITE`, `LYRICS`,
`WORD_LYRICS`, `SIMILAR`, `REPORT` and `TRANSCODE`. `RATINGS` stays off: Jellyfin has no star rating for music, so
`set_rating` is `Unsupported` and `RemoteTrack.rating` is always `None`.

## Configuration

`SourceConfig` for `SourceKind::Jellyfin`:

- `base_url`: server address (`http://` or `https://`), with or without a path prefix and trailing slash.
- `username`: user name, used for the login.
- `options.userId`: Jellyfin user id, written after the login (or discovered through `GET /Users/Me` when only a token
  is supplied).
- `options.deviceName`: the `Device` in the authorization header. Defaults to `SourceConfig.name`, then `Aurestia`.
- `options.deviceId`: the stable `DeviceId`. Defaults to `aurestia-<source id>`. Never taken from the PC.

## Login and the token

`JellyfinProvider::new(cfg, secret, net, rt)` takes the user's password in `secret`. It logs in once, on the first
request, and afterwards keeps only the token (dropping the password).

The provider contract has no way to return a new token to whoever owns the secret store. This crate therefore offers:

```rust
pub struct Login { pub token: Secret, pub user_id: String }
impl JellyfinProvider {
    pub async fn login(cfg: &SourceConfig, password: &Secret, net: &Net) -> Result<Login, CoreError>;
    pub fn with_token(cfg: SourceConfig, token: Secret, net: Arc<Net>, rt: Arc<dyn Runtime>) -> Result<Self, CoreError>;
}
```

The caller keeps `Login.token` under `source:<id>` and `Login.user_id` in `options.userId`, and builds later providers
with `with_token`. Passwords and tokens stay in `Secret`/`Private`; only the stream endpoint on the web needs the token
in its address (`api_key`), because a media element cannot send an `Authorization` header. Native playback keeps it in
the header.

## Endpoints and fields [verify]

Checked against the Jellyfin **10.11.11** OpenAPI file (`https://api.jellyfin.org/openapi/stable/jellyfin-openapi-10.11.11.json`).
Minimum accepted server version is 10.11.0; older servers are `Unsupported`.

| Request | Fields / parameters read | Use |
| --- | --- | --- |
| `GET /System/Info/Public` | `ServerName`, `Version`, `ProductName` | health: Jellyfin, version >= 10.11 |
| `POST /Users/AuthenticateByName` | body `Username`, `Pw`; response `AccessToken`, `User.Id` | one login per provider |
| `GET /Users/Me` | `Id` | validate token, discover user id |
| `GET /UserViews?userId=…` | `Items[].Id`, `Items[].CollectionType == "music"` | music libraries only |
| `GET /Items?userId=…&parentId=…&recursive=true&includeItemTypes=Audio&startIndex=…&limit=500&sortBy=SortName&fields=MediaSources,Path,ProviderIds,Genres&enableUserData=true` | see below | full scan, changed items, search |
| `GET /Items?...&minDateLastSaved=<cursor>` | same fields | incremental metadata changes |
| `GET /Items?...&minDateLastSavedForUser=<cursor>` | same fields | incremental user-data changes (likes, play counts) |
| `GET /Items?...&searchTerm=…&limit=…` | same fields | live search |
| `GET /Items?...&enableUserData=false&enableImages=false` (no `fields`) | `Items[].Id`, `TotalRecordCount` | current ids for removal detection |
| `GET /Items/{itemId}?userId=…&fields=MediaSources` | `MediaSources[].Id/Size/Bitrate/MediaStreams/SupportsDirectPlay/SupportsDirectStream/SupportsTranscoding` | `resolve` |
| `GET /Audio/{itemId}/stream` | direct: `static=true`, `mediaSourceId`, `deviceId`; transcode: `container`, `audioCodec`, `audioBitRate`, `startTimeTicks`, `enableAutoStreamCopy=false`, `mediaSourceId`, `deviceId` | stream |
| `GET /Items/{itemId}/Images/Primary` | `maxWidth`, `maxHeight` | cover bytes |
| `POST /UserFavoriteItems/{itemId}?userId=…` / `DELETE /UserFavoriteItems/{itemId}?userId=…` | none | like / unlike (`set_liked`) |
| `GET /Audio/{itemId}/Lyrics` | `Lyrics[].Text/Start/Cues[].Start/End/Position/EndPosition`, `Metadata.Offset` | lyrics; 404 or empty `Lyrics` means none |
| `GET /Items?userId=…&recursive=true&includeItemTypes=Playlist&fields=Etag,CanDelete&startIndex=…&limit=500` | `Items[].Id/Name/Etag/CanDelete`, `TotalRecordCount` | playlist summaries |
| `GET /Items/{itemId}?userId=…&fields=Etag,CanDelete` | `Name`, `Etag`, `CanDelete` | playlist name and revision |
| `GET /Playlists/{playlistId}` | `Shares[].UserId/CanEdit` | playlist edit rights |
| `GET /Playlists/{playlistId}/Items?userId=…&startIndex=…&limit=500&enableImages=false&enableUserData=false` | `Items[].Id`, `Items[].PlaylistItemId` | playlist entries |
| `POST /Playlists` | body `Name`, `Ids`, `UserId`, `MediaType=Audio`; response `Id` | create playlist |
| `POST /Playlists/{playlistId}` | body `Name` | rename playlist |
| `DELETE /Items/{itemId}` | none | delete playlist |
| `POST /Playlists/{playlistId}/Items?ids=…&userId=…` | none | append playlist entries |
| `DELETE /Playlists/{playlistId}/Items?entryIds=…` | none | remove playlist entries by `PlaylistItemId` |
| `POST /Playlists/{playlistId}/Items/{itemId}/Move/{newIndex}` | none | move a playlist entry (`itemId` is its `PlaylistItemId`) |
| `GET /Items/{itemId}/Similar?userId=…&limit=…` | `Items[].Id` | similar tracks, score `0.0` |
| `POST /Sessions/Playing/Progress` | body `ItemId`, `PlaySessionId`, `PositionTicks`, `IsPaused`, `PlayMethod=DirectPlay` | start, progress, pause |
| `POST /Sessions/Playing/Stopped` | body `ItemId`, `PlaySessionId`, `PositionTicks` | stop |
| `POST /UserPlayedItems/{itemId}?userId=…&datePlayed=…` | none | `Scrobble`: the one call that counts a play |

Item fields read by `map`: `Id`, `Name`, `Artists`, `ArtistItems[].Name`, `AlbumArtists[].Name`, `AlbumArtist`, `Album`,
`AlbumId`, `AlbumPrimaryImageTag`, `ImageTags.Primary`, `ParentIndexNumber` (disc), `IndexNumber` (track),
`ProductionYear`, `Genres`, `RunTimeTicks`, `Container`, `Path`, `DateCreated`, `ProviderIds.MusicBrainzTrack`,
`ProviderIds.MusicBrainzAlbum`, `NormalizationGain`, `MediaSources[].Size`, `MediaSources[].Bitrate`,
`MediaSources[].RunTimeTicks`, `MediaSources[].MediaStreams[].Type/Codec/BitRate/SampleRate/BitDepth/Channels`,
`UserData.IsFavorite`, `UserData.PlayCount`, `UserData.LastPlayedDate`.

Notes:

- Jellyfin ticks are 100 ns (`10_000` ticks per millisecond) for `RunTimeTicks`, lyric `Start`/`End`, progress
  `PositionTicks` and `startTimeTicks`.
- `DateCreated` becomes `RemoteTrack.added_at`. Jellyfin 10.11 does not expose `DateLastSaved` on `BaseItemDto`, so
  `modified_at` stays `None`; the scan cursor is the scan start in RFC 3339.
- `NormalizationGain` is the track gain in dB (`ReplayGain.track_db`). Album gain/peaks are not exposed by 10.11.
- `rating` is always `None` (Jellyfin has no star rating for music). `liked: Some(false)`, `play_count: Some(0)` and
  `last_played_at: None` are sent as such when `UserData` has them; `None` means the server did not include `UserData`.
- Stream auth header: `Authorization: MediaBrowser Client="Aurestia", Device="…", DeviceId="…", Version="…", Token="…"`.

## Incremental scan and likes

A like made on the server changes the item's `UserData` (`IsFavorite`) and does not move `BaseItem.DateLastSaved`.
`GET /Items` accepts both `minDateLastSaved` and `minDateLastSavedForUser`, but the server applies both as an AND, not
an OR. The incremental scan therefore sends two detailed requests per view with the cursor, one with
`minDateLastSaved` and one with `minDateLastSavedForUser`, and merges their items by id before reporting upserts.
Anything still current that neither request returned is reported with `unchanged`; anything no longer current is
removed.

## Playlists and revisions

Playlists are listed with `GET /Items?userId=…&recursive=true&includeItemTypes=Playlist&fields=Etag,CanDelete`.
Each playlist's revision is the playlist item's `Etag` (computed from `DateLastSaved`, which changes on every playlist
save). Its name and `CanDelete` come from `GET /Items/{playlistId}?userId=…&fields=Etag,CanDelete`; `writable` is
`CanDelete`, or a matching entry in `GET /Playlists/{playlistId}`'s `Shares` with `CanEdit: true`. A `base` that is not
the current `Etag` is `ErrorCode::Conflict` before any change is sent.

Entries come from `GET /Playlists/{playlistId}/Items`, which returns both the song `Id` and a per-entry
`PlaylistItemId`. Jellyfin playlists can contain the same song more than once, so `Replace` matches wanted items to
current entries by item id, removes unmatched entries with `DELETE .../Items?entryIds=…` (using `PlaylistItemId`, not
the song id), appends missing items with `POST .../Items?ids=…&userId=…`, fetches the entries again when new ones were
added, and then moves entries with `POST .../Items/{PlaylistItemId}/Move/{newIndex}` from left to right. `Rename` posts
`UpdatePlaylistDto.Name`; `Delete` removes the playlist with `DELETE /Items/{id}`.

## Playback reports

The app decides when a listen counts and reports that once with `ReportState::Scrobble`, also later for plays made
offline. Jellyfin 10.11 (checked against the `v10.11.11` source) raises `UserData.PlayCount` in these cases:

- `POST /Sessions/Playing` (`SessionManager.OnPlaybackStart`) increments `PlayCount` on every call.
- `POST /Sessions/Playing/Stopped` (`SessionManager.OnPlaybackStopped`) increments `PlayCount` only when
  `PositionTicks` is missing; with ticks it only updates play state.
- `POST /UserPlayedItems/{itemId}` (`BaseItem.MarkPlayed`) increments `PlayCount` when `datePlayed` is supplied; without
  it, it only raises a zero count to one.

So the provider never calls `/Sessions/Playing`. `Started`, `Progress` and `Paused` all post to
`/Sessions/Playing/Progress` (which updates the session's now-playing item and position without touching
`PlayCount`), with `IsPaused: true` for a pause. `Stopped` always sends `PositionTicks`, so it only updates play
state. Only `Scrobble` calls `POST /UserPlayedItems/{itemId}?userId=…&datePlayed=<started_at RFC 3339>`, which raises
`PlayCount` by exactly one and sets `LastPlayedDate` to the listen's start — for online listens and for offline ones
reported later. One `PlaySessionId` is generated per playback session and sent with every start, progress, pause and
stop event until the stop.

## Lyrics

`GET /Audio/{itemId}/Lyrics` answers a `LyricDto` (`Metadata` and `Lyrics[].Text/Start/Cues`). The provider returns it
as one `RawLyrics` with `LyricsFormat::Structured` and `LyricsLayer::Main`; `au-lyrics` reads it, converts ticks to
milliseconds, turns `Cues` into word timing (`Capabilities::WORD_LYRICS`) and reports `SyncLevel::None` when lines
have no `Start`. A 404 or an empty `Lyrics` list returns no raw lyrics. `set_liked` toggles favourites through
`/UserFavoriteItems/{itemId}`; `set_rating` is `Unsupported`.
