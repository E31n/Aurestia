# 09 · External source plugins (HTTP)

Anything Aurestia does not support itself connects as a small HTTP service. The app knows only this protocol. It works on every platform, including the browser. Foreign code runs inside the app only in a sandbox (ADR-75).

The service runs somewhere already, and its address is entered in Sources. Or, on computers, it is a plugin: a folder that the app finds, with a script or a program.

## The plugin folder

`<config>/plugins/<any name>/plugin.json` (Windows: `%APPDATA%\Aurestia\config\plugins`). Settings, Plugins lists what is there. Everything is off until the user switches it on.

```json
{ "id": "example-radio", "name": "Example Radio", "version": "1.0.0", "author": "Somebody",
  "description": "Songs of a radio station", "icon": "music-note", "main": "main.js", "hosts": ["api.example.com"], "page": "/setup",
  "settings": [{ "key": "quality", "label": "Quality", "help": "…", "kind": "choice", "options": ["low", "high"], "default": "high" }] }
```

- `id`: letters, digits, dots, dashes, at most 64. `icon`: the name of one of the app's icons. `kind`: `text`, `secret`, `switch` (`true`, `false`) or `choice`.
- `main`: the script, see below. `hosts`: the only hosts it reaches, always with HTTPS. `*.example.com` means everything below that name.
- `run` instead of `main`: a program and its arguments, started in the folder of the plugin. `./name` is a program of its own, anything else is looked for by the system.
- It gets `AURESTIA_PLUGIN_PORT` (listen there, on `127.0.0.1` only), `AURESTIA_PLUGIN_TOKEN` (every call except `/manifest` brings it), `AURESTIA_PLUGIN_DATA` (a folder for its files) and `AURESTIA_PLUGIN_SETTINGS` (a JSON object with a text for every setting).
- `page`: a page for the browser, to sign in for example. The app opens it without the token, so it gives nothing away.
- While it runs it is a source with `options.plugin` = its `id`. Switched off, the source is off too and its songs are hidden, not lost. The port stays the same when it is free.
- A program that ends by itself is not started again until the user asks. The last line it printed is shown. Its output is in `<logs>/plugins/<id>.log`.
- Everything a plugin started ends with it, and with the app, also after a crash: a job object on Windows, a process group elsewhere.
- `plugins.json` beside the plugins keeps what is on, the ports and the settings. Secrets are in the keychain as `plugin:<id>:<key>`.
- A program may do what the user may do. Settings says so beside it. The app cannot check a program.

**YouTube Music is such a plugin.** It lives in its own repository. Aurestia never bundles it, links to it, or lists it. Nothing in this repository may contain YouTube-specific code.

## Scripts

`main.js` is a JavaScript module without imports. Its default export is an object with any of these functions; what is missing is what the plugin cannot do. They may be `async`, and give what the calls of the protocol below return in `items`, or the item itself.

`search({ query, limit })`, `track({ id })`, `album({ id })`, `artist({ id })`, `stream({ id, maxKbps, accept })`, `lyrics({ id })`, `similar({ id, limit })`, `playlists()`, `playlist({ id })`, `changes({ cursor })`, `health()`, `page({ path, query, address })` with HTML, `{ status, html }` or `{ to }`, and `refresh()`, which runs at the start, every hour and after a page sent the browser on: the place to fetch a slow catalogue.

| `aurestia` | |
|---|---|
| `http(url, { method, headers, body, timeoutMs, secondAfterMs, keepMs })` | Waits for the answer: `status`, `ok`, `header(name)`, `text()`, `json()`. An object as `body` becomes JSON. `secondAfterMs` asks once more when the site is slow and takes the first good answer; `keepMs` remembers it. 8 s unless `timeoutMs` says otherwise, at most 60 s and 8 MiB |
| `store.get(key)`, `.set(key, value)`, `.delete(key)` | JSON on disk, 32 MB together |
| `secrets.get(key)`, `.set(key, text)`, `.delete(key)` | In the keychain |
| `settings`, `address` | The user's choices, and where its pages are |
| `error(code, message, retryAfterMs)` | Throw it for an answer the app understands. Anything else is logged and becomes `unavailable` |
| `sha256(text)`, `random(count)`, `sleep(ms)` | Bytes as numbers; at most 10 s |

`console` writes to the app's log. There is no `fetch`, no timer, no file and no `eval`. Up to four instances of a script run at once, so what has to last belongs in the store. One call may work for 5 s, without the time it waits, and use 64 MiB. Who breaks a limit starts anew.

`crates/au-engine/src/compose/script/tests.rs` has `try_a_plugin`, which runs a folder against the real internet.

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
- Each plugin gets its own token, made by the app and stored in the system keychain. It never sees other sources, their addresses or their tokens.
