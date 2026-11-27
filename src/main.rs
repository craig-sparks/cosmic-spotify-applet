mod art;
mod config;
mod launch;
mod marquee;
mod mpris;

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

use config::Config;
use mpris::{Command, NowPlaying};

const APP_ID: &str = "com.github.craigsparks.CosmicAppletSpotify";
/// Pause at the start of each scroll loop, so the beginning can be read.
const SCROLL_HOLD: Duration = Duration::from_secs(2);
/// Blank space between the end of the text and its repeat while scrolling.
const SCROLL_GAP: f32 = 48.0;
/// Opacity of the greyed-out logo shown while Spotify isn't running.
const STOPPED_LOGO_OPACITY: f32 = 0.45;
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

#[derive(Default)]
struct SpotifyApplet {
    core: Core,
    /// User appearance settings; updated live when the config files change.
    config: Config,
    popup: Option<Id>,
    /// `None` when Spotify isn't running / not reachable over D-Bus.
    now_playing: Option<NowPlaying>,
    /// Volume to restore when unmuting.
    volume_before_mute: Option<f64>,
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

/// A number that changes whenever the label does; restarts the scroll on a new track.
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
    fn spotify_logo(&self) -> icon::Handle {
        let mut named = icon::from_name("com.spotify.Client");
        named.fallback = Some(icon::IconFallback::Names(vec![
            "spotify-client".into(),
            "spotify".into(),
            "multimedia-player".into(),
        ]));
        named.size = Some(self.core.applet.suggested_size(true).0);
        named.into()
    }

    /// Logo button, sized like the symbolic control icons rather than the larger
    /// size the panel uses for full-colour icons.
    fn logo_button(&self) -> cosmic::widget::Button<'static, Message> {
        let (w, h) = self.core.applet.suggested_size(true);
        let logo = icon(self.spotify_logo())
            .width(Length::Fixed(w as f32))
            .height(Length::Fixed(h as f32));
        self.core.applet.button_from_element(logo, true)
    }

    /// Greyed-out Spotify logo for when Spotify isn't running: the monochrome logo,
    /// tinted with the panel's text colour at reduced opacity, so it fits any theme.
    fn stopped_logo_button(&self) -> cosmic::widget::Button<'static, Message> {
        let (w, h) = self.core.applet.suggested_size(true);
        let mut named = icon::from_name("com.spotify.Client-symbolic");
        named.fallback = Some(icon::IconFallback::Names(vec![
            "spotify-client-symbolic".into(),
            "spotify-symbolic".into(),
            "multimedia-player-symbolic".into(),
        ]));
        named.symbolic = true;
        named.size = Some(w);
        let logo = icon(named.into())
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

    /// Narrow a standard applet button: half the usual side padding, since the
    /// default is meant for a standalone applet, not a row of controls.
    /// Also sized to the pill height, so buttons fit inside the shorter pill.
    fn compact<'a>(&self, btn: cosmic::widget::Button<'a, Message>) -> cosmic::widget::Button<'a, Message> {
        let (w, _) = self.core.applet.suggested_size(true);
        let (side_padding, _) = self.core.applet.suggested_padding(true);
        btn.width(Length::Fixed((w + side_padding) as f32))
            .height(Length::Fixed(self.pill_height()))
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
        let fraction = if self.config.pill { self.config.pill_height() } else { 1.0 };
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

    /// Album art, or the Spotify logo as a placeholder while loading / if unavailable.
    fn art_view(&self) -> Element<'_, Message> {
        let size = Length::Fixed(POPUP_ART_SIZE);
        match self.current_art() {
            Some(handle) => image(handle.clone())
                .width(size)
                .height(size)
                .border_radius([8.0; 4])
                .into(),
            None => cosmic::widget::container(
                icon(self.spotify_logo())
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

    fn popup_content(&self) -> Element<'_, Message> {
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
                    )
                    .push(button::icon(icon::from_name(self.mute_icon())).on_press(Message::ToggleMute));

                let details = Column::new()
                    .spacing(8)
                    .width(Length::Fill)
                    .push(text::title4(np.title.clone()))
                    .push(text::body(np.artist.clone()))
                    .push(controls);

                Row::new()
                    .spacing(16)
                    .align_y(Alignment::Center)
                    .push(self.art_view())
                    .push(details)
                    .into()
            }
            Some(_) => text::body("Nothing playing").into(),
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
        let app = SpotifyApplet { core, config: Config::load(APP_ID), ..Default::default() };
        (app, Task::none())
    }

    fn on_close_requested(&self, id: Id) -> Option<Message> {
        Some(Message::PopupClosed(id))
    }

    fn subscription(&self) -> Subscription<Message> {
        // Initial state + every change Spotify signals over D-Bus.
        let watch = Subscription::run(mpris::watch).map(Message::Updated);

        // Re-read appearance settings whenever their files change.
        let config = self.core.watch_config::<Config>(APP_ID).map(|update| {
            Config::log_errors(&update.errors);
            Message::ConfigChanged(update.config)
        });

        let mut subscriptions = vec![watch, config];

        // Retry failed art on a timer, so it recovers even if Spotify sends no new signals.
        if matches!(self.current_art_state(), Some(ArtState::Failed { .. })) {
            subscriptions.push(cosmic::iced::time::every(ART_RETRY_AFTER).map(|_| Message::RetryArt));
        }

        Subscription::batch(subscriptions)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Updated(np) => {
                self.now_playing = np;
                return self.request_art();
            }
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
            Message::LaunchSpotify => {
                // Spawning is quick but does a fork/exec; keep it off the UI thread.
                // Once Spotify is up, the D-Bus watcher switches us to the controls.
                std::thread::spawn(launch::spotify);
            }
            Message::Control(cmd) => {
                // No refresh needed: Spotify signals the resulting change and `watch` picks it up.
                return cosmic::iced::Task::future(mpris::command(cmd)).discard();
            }
            Message::ToggleMute => {
                let Some(np) = &self.now_playing else { return Task::none() };
                let target = if np.volume > 0.0 {
                    self.volume_before_mute = Some(np.volume);
                    0.0
                } else {
                    self.volume_before_mute.take().unwrap_or(1.0)
                };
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

        // Spotify isn't running: a greyed-out logo that launches it when clicked.
        if self.now_playing.is_none() {
            let btn = self.stopped_logo_button().on_press(Message::LaunchSpotify);
            return Element::from(applet.applet_tooltip::<Message>(
                btn,
                "Spotify is not running — click to open",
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
            let tip = self.song_label().unwrap_or_else(|| "Spotify".into());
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
            self.config.title_max_width(),
        )
        .speed(self.config.scroll_speed)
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
            .compact(self.logo_button())
            .on_press_with_rectangle(move |o, b| Self::toggle_popup(have_popup, o, b));

        // Only the items enabled in the config; hidden ones are still in the popup.
        let config = &self.config;
        let mut row = Row::new().align_y(Alignment::Center);
        if config.show_logo || !config.shows_anything() {
            row = row.push(logo);
        }
        if config.show_previous {
            row = row.push(self.compact(applet.icon_button("media-skip-backward-symbolic")).on_press(Message::Control(Command::Previous)));
        }
        if config.show_play_pause {
            row = row.push(self.compact(applet.icon_button(self.play_pause_icon())).on_press(Message::Control(Command::PlayPause)));
        }
        if config.show_next {
            row = row.push(self.compact(applet.icon_button("media-skip-forward-symbolic")).on_press(Message::Control(Command::Next)));
        }
        if config.show_title {
            row = row.push(song);
        }
        if config.show_mute {
            row = row.push(self.compact(applet.icon_button(self.mute_icon())).on_press(Message::ToggleMute));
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
