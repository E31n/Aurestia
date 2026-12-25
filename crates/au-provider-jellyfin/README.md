# au-provider-jellyfin

Music from a Jellyfin 10.11 server. Scans the user's **music** libraries, maps tracks into the library, resolves direct
or transcoded streams and fetches covers. Likes, ratings, playlists, lyrics, reports and similar tracks are routed to
small modules that answer `Unsupported` until SRC-08 fills them; `capabilities()` promises only `INDEXABLE`,
`LIVE_SEARCH` and `TRANSCODE`.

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
| `GET /Items?...&minDateLastSaved=<cursor>` | same fields | incremental changes |
| `GET /Items?...&searchTerm=…&limit=…` | same fields | live search |
| `GET /Items?...&enableUserData=false&enableImages=false` (no `fields`) | `Items[].Id`, `TotalRecordCount` | current ids for removal detection |
| `GET /Items/{itemId}?userId=…&fields=MediaSources` | `MediaSources[].Id/Size/Bitrate/MediaStreams/SupportsDirectPlay/SupportsDirectStream/SupportsTranscoding` | `resolve` |
| `GET /Audio/{itemId}/stream` | direct: `static=true`, `mediaSourceId`, `deviceId`; transcode: `container`, `audioCodec`, `audioBitRate`, `startTimeTicks`, `enableAutoStreamCopy=false`, `mediaSourceId`, `deviceId` | stream |
| `GET /Items/{itemId}/Images/Primary` | `maxWidth`, `maxHeight` | cover bytes |

Item fields read by `map`: `Id`, `Name`, `Artists`, `ArtistItems[].Name`, `AlbumArtists[].Name`, `AlbumArtist`, `Album`,
`AlbumId`, `AlbumPrimaryImageTag`, `ImageTags.Primary`, `ParentIndexNumber` (disc), `IndexNumber` (track),
`ProductionYear`, `Genres`, `RunTimeTicks`, `Container`, `Path`, `DateCreated`, `ProviderIds.MusicBrainzTrack`,
`ProviderIds.MusicBrainzAlbum`, `NormalizationGain`, `MediaSources[].Size`, `MediaSources[].Bitrate`,
`MediaSources[].RunTimeTicks`, `MediaSources[].MediaStreams[].Type/Codec/BitRate/SampleRate/BitDepth/Channels`,
`UserData.IsFavorite`, `UserData.PlayCount`, `UserData.LastPlayedDate`.

Notes:

- Jellyfin ticks are 100 ns (`10_000` ticks per millisecond) for `RunTimeTicks` and `startTimeTicks`.
- `DateCreated` becomes `RemoteTrack.added_at`. Jellyfin 10.11 does not expose `DateLastSaved` on `BaseItemDto`, so
  `modified_at` stays `None`; the scan cursor is the scan start in RFC 3339, sent as `minDateLastSaved`.
- `NormalizationGain` is the track gain in dB (`ReplayGain.track_db`). Album gain/peaks are not exposed by 10.11.
- `rating` is always `None` (Jellyfin has no star rating for music).
- Stream auth header: `Authorization: MediaBrowser Client="Aurestia", Device="…", DeviceId="…", Version="…", Token="…"`.
