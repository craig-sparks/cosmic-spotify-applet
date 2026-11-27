mod mpris;

use std::time::Duration;

use cosmic::app::{Core, Task};
use cosmic::iced::widget::{Column, Row};
use cosmic::iced::window::Id;
use cosmic::iced::{Alignment, Length, Rectangle, Subscription};
use cosmic::surface::action::{app_popup, destroy_popup};
use cosmic::widget::{button, icon, text};
use cosmic::Element;

use mpris::{Command, NowPlaying};

const APP_ID: &str = "com.github.craigsparks.CosmicAppletSpotify";
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Max characters of "Title — Artist" shown in the panel before truncating.
const PANEL_TEXT_MAX_CHARS: usize = 40;

fn main() -> cosmic::iced::Result {
    cosmic::applet::run::<SpotifyApplet>(())
}

#[derive(Default)]
struct SpotifyApplet {
    core: Core,
    popup: Option<Id>,
    /// `None` when Spotify isn't running / not reachable over D-Bus.
    now_playing: Option<NowPlaying>,
    /// Volume to restore when unmuting.
    volume_before_mute: Option<f64>,
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    Updated(Option<NowPlaying>),
    Control(Command),
    ToggleMute,
    PopupClosed(Id),
    Surface(cosmic::surface::Action<Message>),
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

impl SpotifyApplet {
    fn refresh() -> Task<Message> {
        Task::perform(mpris::fetch(), |np| cosmic::Action::App(Message::Updated(np)))
    }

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

    fn mute_icon(&self) -> &'static str {
        if self.is_muted() {
            "audio-volume-muted-symbolic"
        } else {
            "audio-volume-high-symbolic"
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

                Column::new()
                    .spacing(8)
                    .align_x(Alignment::Center)
                    .push(text::title4(np.title.clone()))
                    .push(text::body(np.artist.clone()))
                    .push(controls)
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
        let app = SpotifyApplet { core, ..Default::default() };
        (app, Self::refresh())
    }

    fn on_close_requested(&self, id: Id) -> Option<Message> {
        Some(Message::PopupClosed(id))
    }

    fn subscription(&self) -> Subscription<Message> {
        cosmic::iced::time::every(POLL_INTERVAL).map(|_| Message::Tick)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => return Self::refresh(),
            Message::Updated(np) => self.now_playing = np,
            Message::Control(cmd) => {
                // Send the command, then refresh immediately so the UI feels responsive.
                return Task::perform(mpris::command(cmd), |_| cosmic::Action::App(Message::Tick));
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

        // Vertical panels have no room for text: show a single icon that opens the popup.
        if !applet.is_horizontal() || self.now_playing.is_none() {
            let icon_name = if self.now_playing.is_some() {
                self.play_pause_icon()
            } else {
                "multimedia-player-symbolic"
            };
            let btn = applet
                .icon_button(icon_name)
                .on_press_with_rectangle(move |o, b| Self::toggle_popup(have_popup, o, b));
            let tip = self.song_label().unwrap_or_else(|| "Spotify is not running".into());
            return Element::from(applet.applet_tooltip::<Message>(
                btn,
                tip,
                self.popup.is_some(),
                Message::Surface,
                None,
            ));
        }

        let label = self.song_label().unwrap_or_else(|| "Nothing playing".into());
        // text_button needs an initial message; it's replaced by the popup toggle below.
        let song = applet
            .text_button(applet.text(truncate(&label, PANEL_TEXT_MAX_CHARS)), Message::Tick)
            .on_press_with_rectangle(move |o, b| Self::toggle_popup(have_popup, o, b));

        let content = Row::new()
            .align_y(Alignment::Center)
            .push(applet.icon_button("media-skip-backward-symbolic").on_press(Message::Control(Command::Previous)))
            .push(applet.icon_button(self.play_pause_icon()).on_press(Message::Control(Command::PlayPause)))
            .push(applet.icon_button("media-skip-forward-symbolic").on_press(Message::Control(Command::Next)))
            .push(song)
            .push(applet.icon_button(self.mute_icon()).on_press(Message::ToggleMute));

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
