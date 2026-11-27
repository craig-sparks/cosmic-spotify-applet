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

## Building and installing

Requires a recent stable Rust toolchain (edition 2024), the usual libcosmic build
dependencies (on Pop!_OS / Ubuntu: `libxkbcommon-dev`) and [`just`](https://github.com/casey/just)
(`sudo apt install just`).

```sh
just install    # build, then install for the current user (~/.local)
just reload     # install, then restart the panel to load the new build
just uninstall  # remove what `just install` added
just            # list all recipes
```

After the first install, add **Spotify Applet** in
*COSMIC Settings → Desktop → Panel → Configure applets*.

<details>
<summary>Without <code>just</code></summary>

```sh
cargo build --release
install -Dm755 target/release/cosmic-applet-spotify ~/.local/bin/cosmic-applet-spotify
sed "s|^Exec=.*|Exec=$HOME/.local/bin/cosmic-applet-spotify|" resources/app.desktop \
  > ~/.local/share/applications/com.github.craigsparks.CosmicAppletSpotify.desktop
pkill cosmic-panel   # restart the panel to load the new build
```
</details>

## Development

Branching: `main` (releases) ← `develop` ← `feature/*` / `bugfix/*`, merged via pull request.
See [CHANGELOG.md](CHANGELOG.md) for release history.
