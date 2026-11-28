# Changelog

All notable changes to this project are documented here.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.5.2] - 2026-11-28

### Fixed
- Mute and the volume slider now work for browser players (e.g. YouTube in Brave).
  Browsers ignore MPRIS volume, so the applet controls the browser's audio stream
  through the sound server instead, and follows changes made elsewhere
  ([#29](https://github.com/craig-sparks/cosmic-spotify-applet/issues/29)).

## [0.5.1] - 2026-11-28

### Changed
- README describes the applet as working with Spotify, YouTube in a browser and other
  MPRIS players, and lists the popup's features. The applet's description in COSMIC's
  applet list says the same.

## [0.5.0] - 2026-11-28

### Added
- The applet's version is shown at the bottom of the settings page
  ([#10](https://github.com/craig-sparks/cosmic-spotify-applet/issues/10)).
- Other media players are supported, not just Spotify: YouTube (or any site) in a
  browser, VLC, mpv and anything else that speaks MPRIS. If several are open, the
  one playing is shown (the first to start, if more than one is playing), otherwise
  the one played most recently. The logo shows the active player's icon
  ([#24](https://github.com/craig-sparks/cosmic-spotify-applet/issues/24)).

### Changed
- With no player running (or nothing loaded), the panel shows a generic greyed-out
  music icon instead of the Spotify logo. Clicking it still starts Spotify
  ([#24](https://github.com/craig-sparks/cosmic-spotify-applet/issues/24)).

## [0.4.0] - 2026-11-27

### Added
- Seek bar in the popup: elapsed / total time, drag to jump within the track
  ([#5](https://github.com/craig-sparks/cosmic-spotify-applet/issues/5)).
- Volume slider in the popup, next to the mute button ([#5](https://github.com/craig-sparks/cosmic-spotify-applet/issues/5)).
- Settings page in the popup (⚙ next to the volume slider): toggles for each panel item,
  sliders for title width, scroll speed and pill height, pill on/off, and reset to
  defaults. Slider changes preview live in the panel ([#18](https://github.com/craig-sparks/cosmic-spotify-applet/issues/18)).

### Fixed
- Unmuting after an applet restart no longer jumps to 100%: the pre-mute volume is now
  remembered across restarts, and unmuting with nothing saved goes to 50%
  ([#8](https://github.com/craig-sparks/cosmic-spotify-applet/issues/8)).
- Panel icons are no longer squashed or clipped when the pill height is reduced: they
  keep the panel's usual size and shrink cleanly only when the pill is too short
  ([#21](https://github.com/craig-sparks/cosmic-spotify-applet/pull/21)).

## [0.3.0] - 2026-11-27

### Added
- Appearance settings: show or hide each panel item, title width, scroll speed, and the
  pill and its height. Stored with COSMIC's config system and applied live, no panel
  restart needed. See the README ([#6](https://github.com/craig-sparks/cosmic-spotify-applet/issues/6)).
- While Spotify isn't running, the logo is greyed out and clicking it starts Spotify
  (Flatpak, distro package or Snap) ([#15](https://github.com/craig-sparks/cosmic-spotify-applet/issues/15)).

### Changed
- More compact defaults for regular-width monitors: previous and mute are hidden in the
  panel (still in the popup), the title is up to 140 px wide (was 200 px), and the pill is
  75% of the panel height (was 90%) ([#6](https://github.com/craig-sparks/cosmic-spotify-applet/issues/6)).
- Long titles now scroll smoothly, pixel by pixel, instead of jumping one character
  at a time; the scroll pauses while playback is paused ([#4](https://github.com/craig-sparks/cosmic-spotify-applet/issues/4)).

## [0.2.0] - 2026-11-27

### Added
- Album art in the popup, next to the title and artist; the Spotify logo is shown
  while it loads or if it is unavailable ([#3](https://github.com/craig-sparks/cosmic-spotify-applet/issues/3)).
- `justfile` with `build`, `test`, `install`, `reload` and `uninstall` recipes
  ([#2](https://github.com/craig-sparks/cosmic-spotify-applet/issues/2)).

## [0.1.0] - 2026-11-27

First release.

### Added
- COSMIC panel applet that controls Spotify over MPRIS (D-Bus).
- Horizontal panels: Spotify logo, previous / play-pause / next buttons, the current
  "Title — Artist" and a mute toggle, grouped in a rounded, theme-coloured pill.
- Long titles (over 30 characters) scroll in a fixed-width window while playing;
  the full title is always available in the tooltip.
- Popup (click the logo or the title) with track info and the same controls.
- Vertical panels, or Spotify not running: a single icon that opens the popup.
- Mute sets Spotify's own volume to 0 and restores the previous level.
- Event-driven updates from D-Bus signals; follows Spotify starting and quitting.

[Unreleased]: https://github.com/craig-sparks/cosmic-spotify-applet/compare/v0.5.2...HEAD
[0.5.2]: https://github.com/craig-sparks/cosmic-spotify-applet/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/craig-sparks/cosmic-spotify-applet/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/craig-sparks/cosmic-spotify-applet/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/craig-sparks/cosmic-spotify-applet/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/craig-sparks/cosmic-spotify-applet/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/craig-sparks/cosmic-spotify-applet/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/craig-sparks/cosmic-spotify-applet/releases/tag/v0.1.0
