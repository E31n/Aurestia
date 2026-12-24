# 09 · External source plugins (HTTP)

Anything Aurestia does not support itself connects as a small HTTP service the user runs. The app knows only this protocol. It works on every platform, including the browser, and no foreign code runs inside the app.

**YouTube Music is such a plugin.** It lives in its own repository. Aurestia never bundles it, links to it, or lists it. Nothing in this repository may contain YouTube-specific code.

## Protocol v1

Base URL + optional token, exactly like adding a Navidrome server. JSON, UTF-8, `camelCase`. `Authorization: Bearer <token>` on every call when the manifest asks for it.

| Call | Purpose |
|---|---|
| `GET /manifest` | Who it is and what it can do. No auth |
| `GET /health` | `{ "ok": true, "message": null }`. Used by the connection test |
| `GET /search?q=&limit=&cursor=` | `{ "items": [Track], "cursor": null }` |
| `GET /tracks/{id}`, `/albums/{id}`, `/artists/{id}` | One item; albums and artists include `tracks` |
| `GET /playlists`, `/playlists/{id}` | `{ "items": [...] }` |
| `PUT /playlists/{id}`, `POST /playlists`, `DELETE /playlists/{id}` | Only with `playlistsWrite`. `If-Match: <revision>`; 412 when it changed |
| `POST /stream/{id}` | Body `{ "maxKbps": 256, "accept": ["opus","mp3"] }` → `Stream` |
| `GET /lyrics/{id}` | `{ "items": [{ "format": "lrc", "lang": "ja", "layer": "main", "body": "…" }] }` |
| `GET /similar/{id}?limit=` | `{ "items": [{ "id": "…", "score": 0.91 }] }` |
| `PUT /likes/{id}`, `DELETE /likes/{id}` | Only with `likes` |
| `POST /report` | `{ "id", "state", "positionMs", "startedAt" }` |
| `GET /changes?cursor=` | Only with `indexable`: `{ "upserts": [Track], "removed": ["id"], "cursor": "…", "more": false }` |

```json
{ "asp": 1, "id": "org.example.radio", "name": "Example Radio", "version": "1.2.0", "auth": "bearer",
  "capabilities": ["search", "stream", "lyrics"], "indexable": false }
```
```json
{ "id": "abc", "title": "Song", "artists": ["Artist"], "album": "Album", "albumArtist": null, "discNo": 1, "trackNo": 3, "year": 2024, "genres": [], "durationMs": 201000,
  "coverUrl": "https://…", "codec": "opus", "bitrateKbps": 160, "mbidRecording": null, "liked": null }
```
```json
{ "url": "https://…", "headers": { "X-Key": "…" }, "mime": "audio/webm; codecs=opus", "codec": "opus", "bitrateKbps": 160, "supportsRange": true, "contentLength": 4012345, "expiresAt": 1798112400000 }
```

- Errors: status code plus `{ "code": "notFound", "message": "…", "retryAfterMs": null }`. Codes: `unauthorized`, `notFound`, `unsupported`, `rateLimited`, `unavailable`, `invalid`.
- Unknown fields are ignored on both sides. A missing optional field equals `null`.
- For the browser app the service must send `Access-Control-Allow-Origin`, or be reached through the relay.

## Host rules

- Timeouts: 10 s; `stream` 20 s. Response bodies at most 8 MiB.
- Stream and cover URLs must be `https`, or `http` on the same host as the plugin.
- Plugin text is untrusted: length-limited, never rendered as markup.
- A plugin's tracks merge with the library through the normal match keys. Its versions rank below local and self-hosted ones by default.
- Each plugin gets its own token, stored in the system keychain. It never sees other sources, their addresses or their tokens.
