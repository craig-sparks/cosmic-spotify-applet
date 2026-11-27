# COSMIC Spotify Applet

A panel applet for the [COSMIC](https://system76.com/cosmic) desktop that shows what
Spotify is playing and lets you control it from the panel.

```
╭──────────────────────────────────────────────╮
│ ● ⏮  ⏯  ⏭   Song Title — Artist   🔊 │
╰──────────────────────────────────────────────╯
```

- Previous / play-pause / next and mute, right in the panel
- Current song and artist, scrolling when it's too long to fit
- Click the logo or the song for a popup with track details
- Updates instantly when Spotify changes track, pauses, starts or quits

It talks to Spotify over [MPRIS](https://specifications.freedesktop.org/mpris-spec/latest/)
(D-Bus), so it works with the regular, Flatpak and Snap Spotify clients.

## Building

Requires a recent stable Rust toolchain (edition 2024) and the usual libcosmic build
dependencies (on Pop!_OS / Ubuntu: `libxkbcommon-dev`).

```sh
cargo build --release
```

## Installing (current user)

```sh
install -Dm755 target/release/cosmic-applet-spotify ~/.local/bin/cosmic-applet-spotify
sed "s|^Exec=.*|Exec=$HOME/.local/bin/cosmic-applet-spotify|" resources/app.desktop \
  > ~/.local/share/applications/com.github.craigsparks.CosmicAppletSpotify.desktop
```

Then add **Spotify Applet** in *COSMIC Settings → Desktop → Panel → Configure applets*.

After installing a new build, restart the panel to load it: `pkill cosmic-panel`.

## Uninstalling

```sh
rm ~/.local/bin/cosmic-applet-spotify \
   ~/.local/share/applications/com.github.craigsparks.CosmicAppletSpotify.desktop
```

## Development

Branching: `main` (releases) ← `develop` ← `feature/*` / `bugfix/*`, merged via pull request.
See [CHANGELOG.md](CHANGELOG.md) for release history.
