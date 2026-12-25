<img src="assets/brand/aurestia.svg" alt="" width="120">

# Aurestia

A music player people open for fun.

- **One library** from local files and your own servers (Navidrome and other OpenSubsonic servers, Jellyfin).
- **A home screen you can rebuild completely:** background, character, look, every single tile, and widgets you build yourself from anything the app knows or can do.
- **Word-by-word lyrics**, visualisers, an equaliser, mixes from your own listening.
- **Desktop, web and Android** with one core in Rust. No telemetry, no account, no server of ours.

![Wireframe of the home screen](plan/design/lobby-landscape.svg)

## Status

Under construction. There is nothing to install yet. The [plan](plan/README.md) says what is being built, in which order, and why.

## Build it

You need [Rust](https://rustup.rs) and, on Windows, Visual Studio with C++. Then prepare the shell once per session:

```powershell
& ./tools/enter.ps1 -Tools     # Windows; -Tools only the first time
```

```sh
. tools/enter.sh --tools       # Linux and macOS
```

[tools/README.md](tools/README.md) explains what that does.

## Licence

GPL-3.0-only, see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md).
