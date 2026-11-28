# COSMIC Spotify Applet

A panel applet for the [COSMIC](https://system76.com/cosmic) desktop that shows what's
playing and lets you control it from the panel. It's built around **Spotify**, but it
also works with **YouTube in a browser**, VLC, mpv and any other media player that
supports MPRIS.

```
╭──────────────────────────────────────────────╮
│ ● ⏮  ⏯  ⏭   Song Title — Artist   🔊 │
╰──────────────────────────────────────────────╯
```

(Every item can be switched on or off; ⏮ and 🔊 are hidden by default.)

### In the panel
- Previous / play-pause / next and mute buttons
- Current title and artist (or video and channel), scrolling smoothly when too long to fit
- The active player's icon: the Spotify logo, or e.g. your browser's icon while YouTube plays
- With no player running, a greyed-out music note; click it to start Spotify

### In the popup
Click the logo or the title to open it:
- Album art or video thumbnail, title and artist, with playback controls
- Seek bar with elapsed / total time; drag to jump within the track
- Volume slider and mute. Unmuting restores your previous level, even after a restart
- ⚙ settings page for what appears in the panel and how it looks (see [Configuration](#configuration))

Updates are instant: the applet reacts as soon as a player changes track, pauses,
starts or quits.

## Supported players

The applet talks to players over [MPRIS](https://specifications.freedesktop.org/mpris-spec/latest/),
the standard Linux media-player interface on D-Bus.

- **Spotify:** the regular, Flatpak and Snap clients.
- **Browsers:** Brave, Chrome, Chromium, Firefox and others publish a player for each
  tab playing media, so YouTube, YouTube Music and other sites show up.
- **Other apps:** VLC, mpv, Rhythmbox, podcast apps and anything else that supports MPRIS.

If several players are open, the applet shows:

- the one that's **playing**. If more than one is playing, the one that **started
  first** keeps the panel, so an autoplaying video elsewhere doesn't take over;
- if nothing is playing, the one that **was playing most recently**, so you can
  resume what you just paused;
- if nothing has played yet, Spotify.

Browsers ignore volume changes over MPRIS, so for them the volume slider and mute
control the browser's audio stream in the sound server instead (via `pactl`, which
works with PipeWire and PulseAudio).

### Limitations
- A browser plays all its tabs through one audio stream, so muting a YouTube tab
  mutes the whole browser.
- Browsers don't report which website is playing, so the panel shows the browser's
  icon rather than the site's.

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
Every pull request references an issue (`Closes #N`); new PRs are pre-filled from
[the PR template](.github/pull_request_template.md). See [RELEASING.md](RELEASING.md)
for the full workflow and release steps, and [CHANGELOG.md](CHANGELOG.md) for release history.
