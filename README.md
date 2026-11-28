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

### Other players (YouTube in a browser, VLC, …)

Any app that publishes an MPRIS player is picked up too. That includes browsers
(Brave, Chrome, Chromium, Firefox, …) for YouTube and other sites, and players like
VLC or mpv. The logo switches to that app's icon while it's shown.

If several players are open, the applet shows:

- the one that's **playing**. If more than one is playing, the one that **started
  first** keeps the panel, so an autoplaying video elsewhere doesn't take over;
- if nothing is playing, the one that **was playing most recently**, so you can
  resume what you just paused;
- if nothing has played yet, Spotify.

Some browsers ignore volume changes over MPRIS, so the volume slider and mute may
have no effect on them.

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

## Configuration

Open the popup and click the **⚙ gear** (next to the volume slider) for the settings
page: choose which items appear in the panel, the title width, scroll speed and the
background pill. Changes apply immediately; **Reset to defaults** clears them all.

Under the hood, the options live in `~/.config/cosmic/com.github.craigsparks.CosmicAppletSpotify/v1/`,
one small file per option, named after the option. Changes take effect immediately. You
don't need to restart the panel. Delete a file to go back to the default.

| Option | Default | Meaning |
|---|---|---|
| `show_logo` | `true` | Player logo: Spotify, or e.g. the browser's icon (also opens the popup) |
| `show_previous` | `false` | ⏮ button |
| `show_play_pause` | `true` | ⏯ button |
| `show_next` | `true` | ⏭ button |
| `show_title` | `true` | "Title — Artist" (also opens the popup) |
| `show_mute` | `false` | 🔊 mute toggle |
| `title_max_width` | `140.0` | Max title width in pixels (40–600); longer titles scroll |
| `scroll_speed` | `30.0` | Scroll speed for long titles, in pixels per second |
| `pill` | `true` | Rounded background behind the applet |
| `pill_height` | `0.75` | Pill height as a fraction of the panel height (0.5–1.0) |

Every control is always available in the popup, whatever is shown in the panel.

```sh
cfg=~/.config/cosmic/com.github.craigsparks.CosmicAppletSpotify/v1
mkdir -p $cfg
echo true  > $cfg/show_previous    # show ⏮ in the panel
echo true  > $cfg/show_mute        # show 🔊 in the panel
echo 200.0 > $cfg/title_max_width  # wider title
rm $cfg/show_mute                  # back to the default
```

## Development

Branching: `main` (releases) ← `develop` ← `feature/*` / `bugfix/*`, merged via pull request.
See [CHANGELOG.md](CHANGELOG.md) for release history.
