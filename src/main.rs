mod art;
mod audio;
mod config;
mod launch;
mod marquee;
mod mpris;
mod volume_memory;

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use cosmic::app::{Core, Task};
use cosmic::iced::widget::{Column, Row};
use cosmic::iced::window::Id;
use cosmic::iced::{Alignment, Length, Rectangle, Subscription};
use cosmic::surface::action::{app_popup, destroy_popup};
use cosmic::widget::{button, icon, image, text};
use cosmic::Element;

use config::{Change, Config};
use mpris::{Command, NowPlaying};

const APP_ID: &str = "com.github.craigsparks.CosmicAppletSpotify";
/// Pause at the start of each scroll loop, so the beginning can be read.
const SCROLL_HOLD: Duration = Duration::from_secs(2);
/// Blank space between the end of the text and its repeat while scrolling.
const SCROLL_GAP: f32 = 48.0;
/// Volume to unmute to when no pre-mute level was saved (instead of jumping to 100%).
const UNMUTE_FALLBACK_VOLUME: f64 = 0.5;
/// How often the playback position is read while the popup is open.
const POSITION_POLL: Duration = Duration::from_secs(1);
/// Generic "media" icon for when there's nothing to show a player's logo for,
/// best first: a music note in the COSMIC theme, then Adwaita equivalents.
const GENERIC_MEDIA_ICONS: &[&str] = &["audio-x-generic-symbolic", "multimedia-player-symbolic", "emblem-music-symbolic"];
/// Opacity of the greyed-out icon shown while no player is running.
const STOPPED_LOGO_OPACITY: f32 = 0.45;
/// Minimum gap (px) between a panel icon and the top/bottom of the pill.
const PILL_ICON_MARGIN: f32 = 2.0;
/// Opacity of small print such as the version line on the settings page.
const DIMMED_TEXT_OPACITY: f32 = 0.75;
/// Size of the album art in the popup, in logical pixels.
const POPUP_ART_SIZE: f32 = 96.0;
/// Forget cached album art once this many covers are stored.
const ART_CACHE_MAX: usize = 20;
/// After a failed download, wait this long before trying the same URL again.
const ART_RETRY_AFTER: Duration = Duration::from_secs(30);

fn main() -> cosmic::iced::Result {
    cosmic::applet::run::<SpotifyApplet>(())
}

/// What we know about the album art at one URL.
#[derive(Debug)]
enum ArtState {
    Loaded(image::Handle),
    /// Download or decoding failed at this time; retried after `ART_RETRY_AFTER`.
    Failed { at: Instant },
}

/// Which page the popup is showing.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum PopupPage {
    #[default]
    NowPlaying,
    Settings,
}

#[derive(Default)]
struct SpotifyApplet {
    core: Core,
    /// User appearance settings; updated live when the config files change.
    config: Config,
    /// Where `config` is saved; `None` if the config directory is unavailable.
    config_store: Option<cosmic::cosmic_config::Config>,
    /// A settings slider being dragged: previewed live, saved on release.
    settings_drag: Option<Change>,
    popup_page: PopupPage,
    popup: Option<Id>,
    /// `None` when no media player (Spotify, a browser, ...) is running.
    now_playing: Option<NowPlaying>,
    /// Volume to restore when unmuting; persisted, so it survives restarts.
    volume_before_mute: Option<f64>,
    /// Last playback position read from the player (only polled while the popup is open).
    position: Option<Duration>,
    /// Seek bar position (seconds) while it's being dragged; `None` when not dragging.
    seek_drag: Option<f64>,
    /// Volume slider value while it's being dragged; `None` when not dragging.
    volume_drag: Option<f64>,
    /// Album art by URL. A missing key means we haven't tried that URL yet.
    art_cache: HashMap<String, ArtState>,
    /// URL currently being downloaded, to avoid starting the same download twice.
    art_loading: Option<String>,
}

#[derive(Debug, Clone)]
enum Message {
    Updated(Option<NowPlaying>),
    Control(Command),
    ToggleMute,
    /// Time to read the playback position (popup open).
    PollPosition,
    PositionRead(Option<Duration>),
    /// Seek bar moved / released.
    SeekDrag(f64),
    SeekRelease,
    /// Volume slider moved / released.
    VolumeDrag(f64),
    VolumeRelease,
    /// Switch the popup between now-playing and settings.
    ShowPage(PopupPage),
    /// A settings toggle was flipped (saved immediately).
    SettingToggled(Change),
    /// A settings slider moved / was released (saved on release).
    SettingDragged(Change),
    SettingReleased,
    /// Delete all saved settings, going back to the defaults.
    ResetSettings,
    /// Periodic retry while the current track's art has failed to load.
    RetryArt,
    /// The appearance config changed on disk.
    ConfigChanged(Config),
    /// Start Spotify (clicked the greyed-out logo while it isn't running).
    LaunchSpotify,
    /// Album art download finished: (url, image or `None` on failure).
    ArtLoaded(String, Option<image::Handle>),
    PopupClosed(Id),
    Surface(cosmic::surface::Action<Message>),
}

/// Style for small print (the version line): the normal text colour, faded.
/// A plain `fn`, not a closure, because `Text::Custom` takes a function pointer.
fn dimmed_text(theme: &cosmic::Theme) -> cosmic::iced::widget::text::Style {
    let mut color: cosmic::iced::Color = theme.cosmic().background(theme.transparent).on.into();
    color.a = DIMMED_TEXT_OPACITY;
    // Only the colour changes; the selection colours keep their defaults
    // (this text isn't selectable anyway).
    cosmic::iced::widget::text::Style { color: Some(color), ..Default::default() }
}

/// A number that changes whenever the label does; restarts the scroll on a new track.
/// What pressing mute should do, given the current volume and the saved pre-mute level:
/// returns `(new volume, new saved level)`.
fn toggle_mute(volume: f64, saved: Option<f64>) -> (f64, Option<f64>) {
    if volume > 0.0 {
        (0.0, Some(volume)) // mute: remember the level
    } else {
        (saved.unwrap_or(UNMUTE_FALLBACK_VOLUME), None) // unmute: restore it
    }
}

/// Whether the volume went from 0 (muted) to audible, i.e. something unmuted it.
fn was_unmuted(old: Option<f64>, new: Option<f64>) -> bool {
    old.is_some_and(|v| v <= 0.0) && new.is_some_and(|v| v > 0.0)
}

/// `m:ss`, or `h:mm:ss` for an hour or more.
fn format_time(time: Duration) -> String {
    let total = time.as_secs();
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

fn label_key(label: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    label.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An applet whose current track has art at `url`, with `state` already cached for it.
    fn applet_with_art(url: &str, state: ArtState) -> SpotifyApplet {
        let mut applet = SpotifyApplet {
            now_playing: Some(NowPlaying { art_url: Some(url.into()), ..Default::default() }),
            ..Default::default()
        };
        applet.art_cache.insert(url.into(), state);
        applet
    }

    #[test]
    fn recent_art_failure_is_not_retried() {
        let mut applet = applet_with_art("https://x/a", ArtState::Failed { at: Instant::now() });
        let _ = applet.request_art();
        assert_eq!(applet.art_loading, None);
    }

    #[test]
    fn old_art_failure_is_retried() {
        let long_ago = Instant::now() - ART_RETRY_AFTER - Duration::from_secs(1);
        let mut applet = applet_with_art("https://x/a", ArtState::Failed { at: long_ago });
        let _ = applet.request_art();
        assert_eq!(applet.art_loading.as_deref(), Some("https://x/a"));
    }

    #[test]
    fn mute_saves_the_level_and_unmute_restores_it() {
        assert_eq!(toggle_mute(0.4, None), (0.0, Some(0.4)));
        assert_eq!(toggle_mute(0.0, Some(0.4)), (0.4, None));
    }

    #[test]
    fn unmute_without_a_saved_level_uses_the_fallback() {
        assert_eq!(toggle_mute(0.0, None), (UNMUTE_FALLBACK_VOLUME, None));
    }

    #[test]
    fn detects_unmuting_from_elsewhere() {
        assert!(was_unmuted(Some(0.0), Some(0.3)));
        assert!(!was_unmuted(Some(0.4), Some(0.3))); // just a volume change
        assert!(!was_unmuted(Some(0.4), Some(0.0))); // that's muting
        assert!(!was_unmuted(None, Some(0.3))); // Spotify just started
    }

    #[test]
    fn formats_times() {
        assert_eq!(format_time(Duration::from_secs(5)), "0:05");
        assert_eq!(format_time(Duration::from_secs(258)), "4:18");
        assert_eq!(format_time(Duration::from_secs(3725)), "1:02:05");
    }

    #[test]
    fn label_key_changes_with_the_label() {
        assert_eq!(label_key("Song — Artist"), label_key("Song — Artist"));
        assert_ne!(label_key("Song — Artist"), label_key("Other — Artist"));
    }
}

impl SpotifyApplet {
    fn is_muted(&self) -> bool {
        self.now_playing.as_ref().is_some_and(|np| np.volume <= 0.0)
    }

    fn song_label(&self) -> Option<String> {
        let np = self.now_playing.as_ref().filter(|np| !np.title.is_empty())?;
        Some(if np.artist.is_empty() {
            np.title.clone()
        } else {
            format!("{} — {}", np.title, np.artist)
        })
    }

    fn play_pause_icon(&self) -> &'static str {
        match &self.now_playing {
            Some(np) if np.playing => "media-playback-pause-symbolic",
            _ => "media-playback-start-symbolic",
        }
    }

    /// Full-colour Spotify logo from the icon theme. Name varies by packaging
    /// (Flatpak: `com.spotify.Client`, distro/snap: `spotify-client` / `spotify`).
    /// `size` is the pixel size it will be drawn at, so the theme picks the
    /// sharpest bitmap when the icon isn't an SVG.
    fn spotify_logo(size: u16) -> icon::Handle {
        let mut named = icon::from_name("com.spotify.Client");
        named.fallback = Some(icon::IconFallback::Names(vec![
            "spotify-client".into(),
            "spotify".into(),
            "multimedia-player".into(),
        ]));
        named.size = Some(size);
        named.into()
    }

    /// The generic media icon (see [`GENERIC_MEDIA_ICONS`]), as a symbolic icon.
    fn generic_media_icon(size: u16) -> icon::Handle {
        let mut named = icon::from_name(GENERIC_MEDIA_ICONS[0]);
        named.fallback = Some(icon::IconFallback::Names(
            GENERIC_MEDIA_ICONS[1..].iter().map(|&n| n.into()).collect(),
        ));
        named.symbolic = true;
        named.size = Some(size);
        named.into()
    }

    /// Greyed-out media icon for when no player is running: tinted with the panel's
    /// text colour at reduced opacity, so it fits any theme.
    fn stopped_logo_button(&self) -> cosmic::widget::Button<'static, Message> {
        let (w, h) = self.core.applet.suggested_size(true);
        let logo = icon(Self::generic_media_icon(w))
            .width(Length::Fixed(w as f32))
            .height(Length::Fixed(h as f32))
            .class(cosmic::theme::Svg::Custom(Rc::new(|theme| {
                let mut color: cosmic::iced::Color =
                    theme.cosmic().background(theme.transparent).on.into();
                color.a = STOPPED_LOGO_OPACITY;
                cosmic::iced::widget::svg::Style { color: Some(color) }
            })));
        self.core.applet.button_from_element(logo, true)
    }

    /// Icon size for the panel row: the panel's usual symbolic icon size (so we
    /// match neighbouring applets), shrunk only when the pill is too short to
    /// hold it with `PILL_ICON_MARGIN` above and below.
    fn panel_icon_size(&self) -> u16 {
        let (suggested, _) = self.core.applet.suggested_size(true);
        let fits = (self.pill_height() - 2.0 * PILL_ICON_MARGIN).floor().max(1.0) as u16;
        suggested.min(fits)
    }

    /// A button in the panel row, built here rather than with the applet's
    /// `icon_button`: that one fixes the icon at the full panel size and adds
    /// 5 px of padding, so inside a shorter pill the icon was squashed instead of
    /// resized. Here the icon gets a whole-pixel size that fits, and the button
    /// is exactly the pill's height with half the usual side padding (the
    /// default is meant for a standalone applet, not a row of controls).
    fn panel_button(&self, handle: icon::Handle) -> cosmic::widget::Button<'static, Message> {
        let size = self.panel_icon_size();
        let (side_padding, _) = self.core.applet.suggested_padding(true);
        let symbolic = handle.symbolic;
        let icon = icon(handle).size(size).class(if symbolic {
            // Same tint libcosmic gives symbolic applet icons.
            cosmic::theme::Svg::Custom(Rc::new(|theme| cosmic::iced::widget::svg::Style {
                color: Some(theme.cosmic().background(theme.transparent).on.into()),
            }))
        } else {
            cosmic::theme::Svg::default()
        });
        button::custom(cosmic::widget::container(icon).center(Length::Fill))
            .padding(0)
            .width(Length::Fixed(f32::from(size + side_padding)))
            .height(Length::Fixed(self.pill_height()))
            .class(cosmic::theme::Button::AppletIcon)
    }

    /// Panel button for a symbolic (monochrome) icon from the theme.
    fn panel_icon_button(&self, name: &'static str) -> cosmic::widget::Button<'static, Message> {
        let size = self.panel_icon_size();
        self.panel_button(icon::from_name(name).symbolic(true).size(size).into())
    }

    /// Icon of the player being shown: the Spotify logo, or e.g. the browser's
    /// icon while YouTube is playing in it. A player with no track loaded gets the
    /// generic media icon, since there's nothing of its to show.
    fn player_logo(&self, size: u16) -> icon::Handle {
        let Some(np) = self.now_playing.as_ref().filter(|np| !np.title.is_empty()) else {
            return Self::generic_media_icon(size);
        };
        let source = &np.source;
        if source.is_spotify() {
            return Self::spotify_logo(size);
        }
        let mut names = source.icon_names().into_iter();
        let mut named = icon::from_name(names.next().unwrap_or_else(|| "multimedia-player".into()));
        named.fallback = Some(icon::IconFallback::Names(
            names.map(Into::into).chain(["multimedia-player".into()]).collect(),
        ));
        named.size = Some(size);
        named.into()
    }

    /// Logo button, sized like the symbolic control icons rather than the larger
    /// size the panel uses for full-colour icons.
    fn logo_button(&self) -> cosmic::widget::Button<'static, Message> {
        self.panel_button(self.player_logo(self.panel_icon_size()))
    }

    /// Name of the player being shown, e.g. "Spotify" or "Brave".
    fn player_name(&self) -> String {
        match self.now_playing.as_ref().map(|np| &np.source) {
            Some(source) if !source.identity.is_empty() => source.identity.clone(),
            _ => "Spotify".into(),
        }
    }

    /// Bus name of the player being shown, which commands are sent to.
    fn active_bus(&self) -> Option<String> {
        self.now_playing.as_ref().map(|np| np.source.bus.clone())
    }

    /// Full applet height the panel expects (icon + vertical padding).
    fn applet_height(&self) -> f32 {
        let (_, icon_height) = self.core.applet.suggested_size(true);
        let (_, vertical_padding) = self.core.applet.suggested_padding(true);
        (icon_height + 2 * vertical_padding) as f32
    }

    /// Height of the panel content: a fraction of the applet height when the pill is
    /// on (centred vertically), the full height when it's off.
    fn pill_height(&self) -> f32 {
        let config = self.appearance();
        let fraction = if config.pill { config.pill_height() } else { 1.0 };
        (self.applet_height() * fraction).round()
    }

    fn mute_icon(&self) -> &'static str {
        if self.is_muted() {
            "audio-volume-muted-symbolic"
        } else {
            "audio-volume-high-symbolic"
        }
    }

    /// Start downloading the current track's art, unless it's loaded, already loading,
    /// or failed too recently to retry.
    fn request_art(&mut self) -> Task<Message> {
        let Some(url) = self.now_playing.as_ref().and_then(|np| np.art_url.clone()) else {
            return Task::none();
        };
        match self.art_cache.get(&url) {
            Some(ArtState::Loaded(_)) => return Task::none(),
            Some(ArtState::Failed { at }) if at.elapsed() < ART_RETRY_AFTER => return Task::none(),
            Some(ArtState::Failed { .. }) | None => {} // never tried, or due a retry
        }
        if self.art_loading.as_ref() == Some(&url) {
            return Task::none();
        }
        self.art_loading = Some(url.clone());
        Task::perform(art::fetch(url.clone()), move |handle| {
            cosmic::Action::App(Message::ArtLoaded(url, handle))
        })
    }

    /// What we know about the current track's art (`None`: no art URL, or not tried yet).
    fn current_art_state(&self) -> Option<&ArtState> {
        let url = self.now_playing.as_ref()?.art_url.as_ref()?;
        self.art_cache.get(url)
    }

    /// The current track's art, if it has finished loading.
    fn current_art(&self) -> Option<&image::Handle> {
        match self.current_art_state()? {
            ArtState::Loaded(handle) => Some(handle),
            ArtState::Failed { .. } => None,
        }
    }

    /// Album art, or the player's logo as a placeholder while loading / if unavailable.
    fn art_view(&self) -> Element<'_, Message> {
        let size = Length::Fixed(POPUP_ART_SIZE);
        match self.current_art() {
            Some(handle) => image(handle.clone())
                .width(size)
                .height(size)
                .border_radius([8.0; 4])
                .into(),
            None => cosmic::widget::container(
                icon(self.player_logo((POPUP_ART_SIZE / 2.0) as u16))
                    .width(Length::Fixed(POPUP_ART_SIZE / 2.0))
                    .height(Length::Fixed(POPUP_ART_SIZE / 2.0)),
            )
            .center(size)
            .into(),
        }
    }

    /// Message that opens the popup anchored to the clicked widget, or closes it if open.
    fn toggle_popup(have_popup: Option<Id>, offset: cosmic::iced::Vector, bounds: Rectangle) -> Message {
        if let Some(id) = have_popup {
            return Message::Surface(destroy_popup(id));
        }
        Message::Surface(app_popup::<SpotifyApplet>(
            |_| Default::default(),
            move |state: &mut SpotifyApplet| {
                let new_id = Id::unique();
                state.popup = Some(new_id);
                state.popup_page = PopupPage::NowPlaying; // always open on the main page
                let mut settings = state.core.applet.get_popup_settings(
                    state.core.main_window_id().unwrap(),
                    new_id,
                    Some((320, 170)),
                    None,
                    None,
                );
                settings.positioner.anchor_rect = Rectangle {
                    x: (bounds.x - offset.x) as i32,
                    y: (bounds.y - offset.y) as i32,
                    width: bounds.width as i32,
                    height: bounds.height as i32,
                };
                settings
            },
            Some(Box::new(|state: &SpotifyApplet| {
                Element::from(state.core.applet.popup_container(state.popup_content()))
                    .map(cosmic::Action::App)
            })),
        ))
    }

    /// `1:23 ━━━●─── 4:18`: elapsed time, draggable seek bar, track length.
    /// `None` if the track length is unknown.
    fn seek_row(&self, np: &NowPlaying) -> Option<Element<'_, Message>> {
        let length = np.length.filter(|l| !l.is_zero())?.as_secs_f64();
        let position = self
            .seek_drag
            .or_else(|| self.position.map(|p| p.as_secs_f64()))
            .unwrap_or(0.0)
            .min(length);
        let row = Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(text::caption(format_time(Duration::from_secs_f64(position))))
            .push(
                cosmic::widget::slider(0.0..=length, position, Message::SeekDrag)
                    .on_release(Message::SeekRelease)
                    .width(Length::Fill),
            )
            .push(text::caption(format_time(Duration::from_secs_f64(length))));
        Some(row.into())
    }

    /// `🔊 ━━━━━●──`: mute toggle and volume slider.
    fn volume_row(&self, np: &NowPlaying) -> Element<'_, Message> {
        Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(button::icon(icon::from_name(self.mute_icon())).on_press(Message::ToggleMute))
            .push(
                cosmic::widget::slider(0.0..=1.0, self.volume_drag.unwrap_or(np.volume), Message::VolumeDrag)
                    .step(0.01)
                    .on_release(Message::VolumeRelease)
                    .width(Length::Fill),
            )
            .push(self.settings_button())
            .into()
    }

    /// The config to draw with: the saved one, plus any slider being dragged on the
    /// settings page, so the panel previews the change live.
    fn appearance(&self) -> Config {
        let mut config = self.config.clone();
        if let Some(change) = self.settings_drag {
            config.apply(change);
        }
        config
    }

    /// Apply a settings change and write it to disk.
    fn save_setting(&mut self, change: Change) {
        match &self.config_store {
            Some(store) => {
                if let Err(err) = self.config.save(store, change) {
                    eprintln!("cosmic-applet-spotify: couldn't save setting: {err}");
                }
            }
            None => self.config.apply(change), // no config dir: at least apply it for now
        }
    }

    /// Settings page: what's shown in the panel, and how it looks.
    fn settings_view(&self) -> Element<'_, Message> {
        use cosmic::widget::{settings, toggler};

        let config = self.appearance();
        let toggle = |label: &'static str, value: bool, change: fn(bool) -> Change| {
            settings::item(label, toggler(value).on_toggle(move |v| Message::SettingToggled(change(v))))
        };
        // A slider plus its current value, e.g. `━━●── 140 px`.
        let slider = |range, value: f32, change: fn(f32) -> Change, step: f32, label: String| {
            Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(
                    cosmic::widget::slider(range, value, move |v| Message::SettingDragged(change(v)))
                        .step(step)
                        .on_release(Message::SettingReleased)
                        .width(Length::Fixed(120.0)),
                )
                .push(text::caption(label).width(Length::Fixed(52.0)))
        };

        let header = Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(
                button::icon(icon::from_name("go-previous-symbolic"))
                    .on_press(Message::ShowPage(PopupPage::NowPlaying)),
            )
            .push(text::title4("Settings"));

        let panel_items = settings::section()
            .title("Show in panel")
            .add(toggle("Player logo", config.show_logo, Change::ShowLogo))
            .add(toggle("Previous", config.show_previous, Change::ShowPrevious))
            .add(toggle("Play / pause", config.show_play_pause, Change::ShowPlayPause))
            .add(toggle("Next", config.show_next, Change::ShowNext))
            .add(toggle("Song title", config.show_title, Change::ShowTitle))
            .add(toggle("Mute", config.show_mute, Change::ShowMute));

        let mut appearance = settings::section()
            .title("Appearance")
            .add(settings::item(
                "Title width",
                slider(
                    40.0..=600.0,
                    config.title_max_width(),
                    Change::TitleMaxWidth,
                    10.0,
                    format!("{:.0} px", config.title_max_width()),
                ),
            ))
            .add(settings::item(
                "Scroll speed",
                slider(
                    10.0..=100.0,
                    config.scroll_speed,
                    Change::ScrollSpeed,
                    5.0,
                    format!("{:.0} px/s", config.scroll_speed),
                ),
            ))
            .add(toggle("Background pill", config.pill, Change::Pill));
        if config.pill {
            // Shown as a percentage, stored as a fraction.
            appearance = appearance.add(settings::item(
                "Pill height",
                slider(
                    50.0..=100.0,
                    config.pill_height() * 100.0,
                    |percent| Change::PillHeight(percent / 100.0),
                    5.0,
                    format!("{:.0}%", config.pill_height() * 100.0),
                ),
            ));
        }

        let reset = button::standard("Reset to defaults").on_press(Message::ResetSettings);

        // Filled in at compile time from Cargo.toml, so it always matches the build.
        let version = text::body(concat!("Version ", env!("CARGO_PKG_VERSION")))
            .class(cosmic::theme::Text::Custom(dimmed_text))
            .width(Length::Fill)
            .align_x(Alignment::Center);

        let content = Column::new()
            .spacing(16)
            .push(panel_items)
            .push(appearance)
            .push(reset)
            .push(version);

        Column::new()
            .spacing(12)
            .push(header)
            // Scroll if the popup can't fit everything (e.g. small screens).
            .push(cosmic::widget::container(cosmic::widget::scrollable(content)).max_height(440.0))
            .into()
    }

    /// Gear button that opens the settings page.
    fn settings_button(&self) -> Element<'static, Message> {
        button::icon(icon::from_name("emblem-system-symbolic"))
            .on_press(Message::ShowPage(PopupPage::Settings))
            .into()
    }

    /// Set the saved pre-mute volume, and persist it if it changed.
    fn set_volume_before_mute(&mut self, volume: Option<f64>) {
        if self.volume_before_mute != volume {
            self.volume_before_mute = volume;
            volume_memory::save(APP_ID, volume);
        }
    }

    fn popup_content(&self) -> Element<'_, Message> {
        if self.popup_page == PopupPage::Settings {
            return cosmic::widget::container(self.settings_view()).padding(16).width(Length::Fill).into();
        }

        let body: Element<_> = match &self.now_playing {
            Some(np) if !np.title.is_empty() => {
                let controls = Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(
                        button::icon(icon::from_name("media-skip-backward-symbolic"))
                            .on_press(Message::Control(Command::Previous)),
                    )
                    .push(
                        button::icon(icon::from_name(self.play_pause_icon()))
                            .on_press(Message::Control(Command::PlayPause)),
                    )
                    .push(
                        button::icon(icon::from_name("media-skip-forward-symbolic"))
                            .on_press(Message::Control(Command::Next)),
                    );

                let details = Column::new()
                    .spacing(8)
                    .width(Length::Fill)
                    .push(text::title4(np.title.clone()))
                    .push(text::body(np.artist.clone()))
                    .push(controls);

                let top = Row::new()
                    .spacing(16)
                    .align_y(Alignment::Center)
                    .push(self.art_view())
                    .push(details);

                let mut column = Column::new().spacing(12).push(top);
                if let Some(seek) = self.seek_row(np) {
                    column = column.push(seek);
                }
                column.push(self.volume_row(np)).into()
            }
            Some(_) => Row::new()
                .align_y(Alignment::Center)
                .push(text::body("Nothing playing").width(Length::Fill))
                .push(self.settings_button())
                .into(),
            None => text::body("Spotify is not running").into(),
        };

        cosmic::widget::container(body)
            .padding(16)
            .width(Length::Fill)
            .center_x(Length::Fill)
            .into()
    }
}

impl cosmic::Application for SpotifyApplet {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = ();
    type Message = Message;
    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, _flags: ()) -> (Self, Task<Message>) {
        let app = SpotifyApplet {
            core,
            config: Config::load(APP_ID),
            config_store: Config::store(APP_ID),
            volume_before_mute: volume_memory::load(APP_ID),
            ..Default::default()
        };
        (app, Task::none())
    }

    fn on_close_requested(&self, id: Id) -> Option<Message> {
        Some(Message::PopupClosed(id))
    }

    fn subscription(&self) -> Subscription<Message> {
        // Initial state + every change a player signals over D-Bus.
        let watch = Subscription::run(mpris::watch).map(Message::Updated);

        // Re-read appearance settings whenever their files change.
        let config = self.core.watch_config::<Config>(APP_ID).map(|update| {
            Config::log_errors(&update.errors);
            Message::ConfigChanged(update.config)
        });

        let mut subscriptions = vec![watch, config];

        // Players don't signal position changes; read it periodically, but only
        // while the popup (the only place it's shown) is open.
        if self.popup.is_some() && self.now_playing.is_some() {
            subscriptions.push(cosmic::iced::time::every(POSITION_POLL).map(|_| Message::PollPosition));
        }

        // Retry failed art on a timer, so it recovers even if the player sends no new signals.
        if matches!(self.current_art_state(), Some(ArtState::Failed { .. })) {
            subscriptions.push(cosmic::iced::time::every(ART_RETRY_AFTER).map(|_| Message::RetryArt));
        }

        Subscription::batch(subscriptions)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Updated(np) => {
                let old_volume = self.now_playing.as_ref().map(|np| np.volume);
                let new_volume = np.as_ref().map(|np| np.volume);
                let old_bus = self.active_bus();
                let old_track = self.now_playing.as_ref().and_then(|np| np.track_id.clone());
                self.now_playing = np;
                let same_player = self.active_bus() == old_bus;

                // Unmuted by other means (the player's own slider, ours): the saved level
                // is stale. Switching to another player isn't an unmute, though.
                if same_player && was_unmuted(old_volume, new_volume) {
                    self.set_volume_before_mute(None);
                }
                // New track or player: the old position no longer applies; read the new one now.
                let new_track = self.now_playing.as_ref().and_then(|np| np.track_id.clone());
                let refresh_position = if (new_track != old_track || !same_player) && self.popup.is_some() {
                    self.position = None;
                    self.update(Message::PollPosition)
                } else {
                    Task::none()
                };
                return Task::batch([self.request_art(), refresh_position]);
            }
            Message::PollPosition => {
                let Some(bus) = self.active_bus() else { return Task::none() };
                return Task::perform(mpris::position(bus), |p| cosmic::Action::App(Message::PositionRead(p)));
            }
            Message::PositionRead(position) => self.position = position,
            Message::SeekDrag(seconds) => self.seek_drag = Some(seconds),
            Message::SeekRelease => {
                let Some(seconds) = self.seek_drag.take() else { return Task::none() };
                let Some(track_id) = self.now_playing.as_ref().and_then(|np| np.track_id.clone()) else {
                    return Task::none();
                };
                let position = Duration::from_secs_f64(seconds);
                self.position = Some(position); // show it right away, before the next poll
                return self.update(Message::Control(Command::SeekTo { track_id, position }));
            }
            Message::VolumeDrag(volume) => {
                self.volume_drag = Some(volume);
                if volume > 0.0 {
                    self.set_volume_before_mute(None); // dragging up is an unmute
                }
                // Apply while dragging, so you hear the change.
                return self.update(Message::Control(Command::SetVolume(volume)));
            }
            Message::VolumeRelease => self.volume_drag = None,
            Message::ArtLoaded(url, handle) => {
                if self.art_loading.as_ref() == Some(&url) {
                    self.art_loading = None;
                }
                // Simple bound on memory: start over rather than track usage order.
                if self.art_cache.len() >= ART_CACHE_MAX {
                    self.art_cache.clear();
                }
                let state = match handle {
                    Some(handle) => ArtState::Loaded(handle),
                    None => ArtState::Failed { at: Instant::now() },
                };
                self.art_cache.insert(url, state);
            }
            Message::RetryArt => return self.request_art(),
            Message::ConfigChanged(config) => self.config = config,
            Message::ShowPage(page) => self.popup_page = page,
            Message::SettingToggled(change) => self.save_setting(change),
            Message::SettingDragged(change) => self.settings_drag = Some(change),
            Message::SettingReleased => {
                if let Some(change) = self.settings_drag.take() {
                    self.save_setting(change);
                }
            }
            Message::ResetSettings => {
                self.settings_drag = None;
                if let Some(store) = &self.config_store
                    && let Err(err) = Config::reset(store)
                {
                    eprintln!("cosmic-applet-spotify: couldn't reset settings: {err}");
                }
                self.config = Config::default();
            }
            Message::LaunchSpotify => {
                // Spawning is quick but does a fork/exec; keep it off the UI thread.
                // Once Spotify is up, the D-Bus watcher switches us to the controls.
                std::thread::spawn(launch::spotify);
            }
            Message::Control(cmd) => {
                // No refresh needed: the player signals the resulting change and `watch` picks it up.
                let Some(source) = self.now_playing.as_ref().map(|np| np.source.clone()) else {
                    return Task::none();
                };
                return cosmic::iced::Task::future(mpris::command(source, cmd)).discard();
            }
            Message::ToggleMute => {
                let Some(volume) = self.now_playing.as_ref().map(|np| np.volume) else {
                    return Task::none();
                };
                let (target, saved) = toggle_mute(volume, self.volume_before_mute);
                self.set_volume_before_mute(saved);
                return self.update(Message::Control(Command::SetVolume(target)));
            }
            Message::PopupClosed(id) => {
                if self.popup == Some(id) {
                    self.popup = None;
                }
            }
            Message::Surface(a) => {
                return cosmic::task::message(cosmic::Action::Surface(a));
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let applet = &self.core.applet;
        let have_popup = self.popup;

        // No player is running: a greyed-out media icon that launches Spotify when clicked.
        if self.now_playing.is_none() {
            let btn = self.stopped_logo_button().on_press(Message::LaunchSpotify);
            return Element::from(applet.applet_tooltip::<Message>(
                btn,
                "Nothing playing — click to open Spotify",
                self.popup.is_some(),
                Message::Surface,
                None,
            ));
        }

        // Vertical panels have no room for text: show a single icon that opens the popup.
        if !applet.is_horizontal() {
            let btn = applet
                .icon_button(self.play_pause_icon())
                .on_press_with_rectangle(move |o, b| Self::toggle_popup(have_popup, o, b));
            let tip = self.song_label().unwrap_or_else(|| self.player_name());
            return Element::from(applet.applet_tooltip::<Message>(
                btn,
                tip,
                self.popup.is_some(),
                Message::Surface,
                None,
            ));
        }

        let label = self.song_label().unwrap_or_else(|| "Nothing playing".into());
        let (side_padding, _) = applet.suggested_padding(true);
        let playing = self.now_playing.as_ref().is_some_and(|np| np.playing);
        // Text that fits is shown as-is; longer text scrolls smoothly within the max width.
        // The width only changes with the label, so the panel never re-lays out mid-scroll.
        let scrolling_text = marquee::Marquee::new(
            applet
                .text(label.clone())
                .wrapping(cosmic::iced::widget::text::Wrapping::None),
            self.appearance().title_max_width(),
        )
        .speed(self.appearance().scroll_speed)
        .hold(SCROLL_HOLD)
        .gap(SCROLL_GAP)
        .animate(playing)
        .reset_key(label_key(&label));
        let song_text = cosmic::widget::container(scrolling_text)
            .center_y(Length::Fixed(self.pill_height()));
        let song = button::custom(song_text)
            .padding([0, side_padding / 2])
            .class(cosmic::theme::Button::AppletIcon)
            .on_press_with_rectangle(move |o, b| Self::toggle_popup(have_popup, o, b));

        // The logo also opens the popup.
        let logo = self
            .logo_button()
            .on_press_with_rectangle(move |o, b| Self::toggle_popup(have_popup, o, b));

        // Only the items enabled in the config; hidden ones are still in the popup.
        let config = &self.appearance();
        let mut row = Row::new().align_y(Alignment::Center);
        if config.show_logo || !config.shows_anything() {
            row = row.push(logo);
        }
        if config.show_previous {
            row = row.push(self.panel_icon_button("media-skip-backward-symbolic").on_press(Message::Control(Command::Previous)));
        }
        if config.show_play_pause {
            row = row.push(self.panel_icon_button(self.play_pause_icon()).on_press(Message::Control(Command::PlayPause)));
        }
        if config.show_next {
            row = row.push(self.panel_icon_button("media-skip-forward-symbolic").on_press(Message::Control(Command::Next)));
        }
        if config.show_title {
            row = row.push(song);
        }
        if config.show_mute {
            row = row.push(self.panel_icon_button(self.mute_icon()).on_press(Message::ToggleMute));
        }

        // Rounded "pill" background so the applet reads as one unit next to other applets.
        let content = if !config.pill {
            cosmic::widget::container(row)
        } else {
            cosmic::widget::container(row)
                .padding([0, 4])
                .class(cosmic::theme::Container::custom(|theme| {
                    let cosmic = theme.cosmic();
                    let bg = cosmic.background(theme.transparent).component.base;
                    cosmic::iced::widget::container::Style {
                        background: Some(cosmic::iced::Color::from(bg).into()),
                        border: cosmic::iced::Border {
                            radius: cosmic.corner_radii.radius_xl.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                }))
        };

        // Centre the shorter pill within the full applet height.
        let inset = ((self.applet_height() - self.pill_height()) / 2.0).max(0.0);
        let content = cosmic::widget::container(content).padding([inset, 0.0]);

        // Full label in the tooltip, in case the panel text is truncated.
        let with_tooltip = applet.applet_tooltip::<Message>(
            content,
            label,
            self.popup.is_some(),
            Message::Surface,
            None,
        );

        // Without autosize the panel gives the applet a single icon's worth of space.
        applet.autosize_window(with_tooltip).into()
    }

    fn view_window(&self, _id: Id) -> Element<'_, Message> {
        "".into()
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        Some(cosmic::applet::style())
    }
}
