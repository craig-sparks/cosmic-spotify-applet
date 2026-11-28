//! Media player control and state over MPRIS (D-Bus).
//!
//! Every app that plays media can register an MPRIS player on the session bus:
//! Spotify as `org.mpris.MediaPlayer2.spotify`, browsers once per tab/instance as
//! e.g. `org.mpris.MediaPlayer2.brave.instance2` (that's how YouTube shows up).
//! [`watch`] follows all of them and emits the [`NowPlaying`] state of the one the
//! applet should show (see [`choose`]), or `None` when no player is running.

use std::collections::HashMap;
use std::time::Duration;

use cosmic::iced::futures::{SinkExt, Stream, StreamExt, channel::mpsc::Sender};
use tokio::sync::OnceCell;
use zbus::fdo::DBusProxy;
use zbus::message::Type as MessageType;
use zbus::names::BusName;
use zbus::zvariant::ObjectPath;
use zbus::{Connection, MatchRule, MessageStream, proxy, zvariant::OwnedValue};

/// Every MPRIS player's bus name starts with this.
const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
pub const SPOTIFY_BUS: &str = "org.mpris.MediaPlayer2.spotify";
/// `playerctld` re-publishes whichever player is active, so following it as well
/// would show every player twice.
const IGNORED_BUSES: &[&str] = &["org.mpris.MediaPlayer2.playerctld"];
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
/// Delay before re-establishing the watch after a D-Bus error.
const RECONNECT_DELAY: Duration = Duration::from_secs(2);

/// The playback interface. No `default_service`: each proxy is built for one
/// player's bus name with `.destination(..)`.
#[proxy(interface = "org.mpris.MediaPlayer2.Player", default_path = "/org/mpris/MediaPlayer2")]
trait Player {
    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    fn previous(&self) -> zbus::Result<()>;
    /// Jump to `position` (µs) within the track identified by `track_id`.
    fn set_position(&self, track_id: &ObjectPath<'_>, position: i64) -> zbus::Result<()>;
    /// Move forward (or back, if negative) by `offset` µs.
    fn seek(&self, offset: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedValue>>;
    #[zbus(property)]
    fn volume(&self) -> zbus::Result<f64>;
    /// Playback position in µs. MPRIS doesn't signal changes to this; read it when needed.
    #[zbus(property)]
    fn position(&self) -> zbus::Result<i64>;
    #[zbus(property)]
    fn set_volume(&self, volume: f64) -> zbus::Result<()>;
}

/// The root interface: describes the app behind the player.
#[proxy(interface = "org.mpris.MediaPlayer2", default_path = "/org/mpris/MediaPlayer2")]
trait MediaPlayer2 {
    /// Human-readable app name, e.g. "Brave" or "Spotify".
    #[zbus(property)]
    fn identity(&self) -> zbus::Result<String>;
    /// Desktop file name without `.desktop`, e.g. "firefox". Optional: Brave and
    /// Chrome don't provide it.
    #[zbus(property)]
    fn desktop_entry(&self) -> zbus::Result<String>;
}

/// Which app a [`NowPlaying`] came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Source {
    /// Well-known bus name, e.g. `org.mpris.MediaPlayer2.brave.instance2`.
    pub bus: String,
    /// `Identity`, e.g. "Brave". Empty if the player doesn't say.
    pub identity: String,
    /// `DesktopEntry`, if the player provides it.
    pub desktop_entry: Option<String>,
}

impl Source {
    pub fn is_spotify(&self) -> bool {
        self.bus == SPOTIFY_BUS
    }

    /// Lower-case app part of the bus name: `…MediaPlayer2.brave.instance2` → "brave".
    fn app(&self) -> String {
        self.bus
            .strip_prefix(MPRIS_PREFIX)
            .and_then(|rest| rest.split('.').next())
            .unwrap_or_default()
            .to_lowercase()
    }

    /// Whether this is a web browser. Browsers ignore MPRIS volume, so their volume
    /// and mute go through their audio stream instead (see [`crate::audio`]).
    pub fn is_browser(&self) -> bool {
        !browser_icon_names(&self.app()).is_empty()
    }

    /// Icon theme names to try for this player's app icon, best first.
    ///
    /// The desktop entry is the reliable one. Browsers often leave it out, so we also
    /// guess from the bus name (`…MediaPlayer2.brave.instance2` → "brave") and known
    /// Flatpak/distro icon names for that app.
    pub fn icon_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        let mut add = |name: &str| {
            if !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_owned());
            }
        };
        if let Some(entry) = &self.desktop_entry {
            add(entry);
        }
        let app = self.app();
        for &known in browser_icon_names(&app) {
            add(known);
        }
        add(&app);
        add(&self.identity.to_lowercase().replace(' ', "-"));
        names
    }
}

/// Icon names for browsers, whose MPRIS players often have no `DesktopEntry`, keyed
/// by the app part of the bus name. Flatpak ID first, then the usual distro package
/// names. An empty list means "not a browser we know".
fn browser_icon_names(app: &str) -> &'static [&'static str] {
    match app {
        "brave" => &["com.brave.Browser", "brave-browser", "brave"],
        "chromium" => &["org.chromium.Chromium", "chromium", "chromium-browser"],
        "chrome" => &["com.google.Chrome", "google-chrome"],
        "firefox" => &["org.mozilla.firefox", "firefox"],
        "vivaldi" => &["com.vivaldi.Vivaldi", "vivaldi"],
        "edge" | "msedge" => &["com.microsoft.Edge", "microsoft-edge"],
        _ => &[],
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    /// The player this state belongs to; commands for it go to `source.bus`.
    pub source: Source,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// 0.0..=1.0, as reported by the player.
    pub volume: f64,
    /// Cover image location (`mpris:artUrl`), if the player provides one.
    pub art_url: Option<String>,
    /// Track length (`mpris:length`), if known.
    pub length: Option<Duration>,
    /// Track identifier (`mpris:trackid`), needed to seek with `SetPosition`.
    pub track_id: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
    SetVolume(f64),
    /// Jump to an absolute position in the given track.
    SeekTo { track_id: String, position: Duration },
}

/// Shared session-bus connection, opened on first use.
async fn connection() -> zbus::Result<&'static Connection> {
    static CONN: OnceCell<Connection> = OnceCell::const_new();
    CONN.get_or_try_init(Connection::session).await
}

/// Player proxy for `bus`, with property caching disabled so every read is fresh.
/// (Change notifications come from [`watch_session`] instead.)
async fn player(conn: &Connection, bus: &str) -> zbus::Result<PlayerProxy<'static>> {
    PlayerProxy::builder(conn)
        // `to_owned` gives the proxy its own copy of the name, so it can be `'static`
        // rather than borrowing `bus`.
        .destination(bus.to_owned())?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

/// Who `bus` is: its name and icon hints. Missing properties are just left empty.
async fn source(conn: &Connection, bus: &str) -> zbus::Result<Source> {
    let root = MediaPlayer2Proxy::builder(conn)
        .destination(bus.to_owned())?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    Ok(Source {
        bus: bus.to_owned(),
        identity: root.identity().await.unwrap_or_default(),
        desktop_entry: root.desktop_entry().await.ok().filter(|e| !e.is_empty()),
    })
}

async fn snapshot(player: &PlayerProxy<'_>, source: &Source) -> zbus::Result<NowPlaying> {
    let status = player.playback_status().await?;
    let meta = player.metadata().await?;
    let mut volume = player.volume().await.unwrap_or(1.0);
    // Browsers always report 1.0 here; their real level is their audio stream's.
    if source.is_browser()
        && let Some(stream) = crate::audio::state(source).await
    {
        volume = if stream.muted { 0.0 } else { stream.volume };
    }

    let title = meta
        .get("xesam:title")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| String::try_from(v).ok())
        .unwrap_or_default();
    let artist = meta
        .get("xesam:artist")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .map(|a| a.join(", "))
        .unwrap_or_default();
    let art_url = meta
        .get("mpris:artUrl")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| String::try_from(v).ok())
        .filter(|url| !url.is_empty());
    // Spotify sends the length as u64 ("t"); other players (e.g. Chromium) use i64 ("x").
    let length = meta.get("mpris:length").and_then(|v| {
        u64::try_from(v.try_clone().ok()?)
            .ok()
            .or_else(|| i64::try_from(v.try_clone().ok()?).ok().and_then(|n| u64::try_from(n).ok()))
            .map(Duration::from_micros)
    });
    // Usually an object path ("o"), but Spotify sends a plain string ("s").
    let track_id = meta.get("mpris:trackid").and_then(|v| {
        String::try_from(v.try_clone().ok()?)
            .ok()
            .or_else(|| ObjectPath::try_from(v.try_clone().ok()?).ok().map(|p| p.to_string()))
    });

    Ok(NowPlaying {
        source: source.clone(),
        title,
        artist,
        playing: status == "Playing",
        volume,
        art_url,
        length,
        track_id,
    })
}

/// Send `cmd` to the player `source`. Failures are ignored: the player may have just quit.
pub async fn command(source: Source, cmd: Command) {
    // Browsers ignore MPRIS volume: set their audio stream instead, if they have one.
    if let Command::SetVolume(v) = cmd
        && source.is_browser()
        && crate::audio::set_volume(&source, v).await
    {
        return;
    }
    let Ok(conn) = connection().await else { return };
    let Ok(p) = player(conn, &source.bus).await else { return };
    let _ = match cmd {
        Command::PlayPause => p.play_pause().await,
        Command::Next => p.next().await,
        Command::Previous => p.previous().await,
        Command::SetVolume(v) => p.set_volume(v.clamp(0.0, 1.0)).await,
        Command::SeekTo { track_id, position } => seek_to(&p, &track_id, position).await,
    };
}

/// Absolute seek. `SetPosition` needs the track ID as an object path; if it isn't
/// one, fall back to a relative `Seek` from the current position.
async fn seek_to(p: &PlayerProxy<'_>, track_id: &str, position: Duration) -> zbus::Result<()> {
    let target = i64::try_from(position.as_micros()).unwrap_or(i64::MAX);
    match ObjectPath::try_from(track_id) {
        Ok(path) => p.set_position(&path, target).await,
        Err(_) => {
            let current = p.position().await?;
            p.seek(target - current).await
        }
    }
}

/// Current playback position of the player at `bus`, or `None` if it isn't reachable.
pub async fn position(bus: String) -> Option<Duration> {
    let conn = connection().await.ok()?;
    let micros = player(conn, &bus).await.ok()?.position().await.ok()?;
    Some(Duration::from_micros(u64::try_from(micros).unwrap_or(0)))
}

/// What [`choose`] needs to know about one player.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate<'a> {
    bus: &'a str,
    /// When it started playing (a [`Players::tick`] value), or `None` if it isn't playing.
    playing_since: Option<u64>,
    /// When it last stopped playing; 0 if it hasn't played since we started watching.
    stopped_at: u64,
}

/// Pick the player to show:
/// - Some are playing → the one that **started first** keeps the panel, so a
///   second player (say, an autoplaying video) can't take over mid-song.
/// - None are playing → the one that **stopped most recently**, so pausing a
///   YouTube video leaves it on screen, ready to resume.
///
/// Ties go to Spotify, then to the alphabetically first bus name, so the result
/// never depends on `HashMap` order.
fn choose<'a>(candidates: &[Candidate<'a>]) -> Option<&'a str> {
    // Sort keys compare tuples field by field; `Reverse` flips one field so that
    // e.g. a smaller timestamp counts as "bigger" for `max_by_key`.
    use std::cmp::Reverse;
    let spotify = |c: &Candidate| c.bus == SPOTIFY_BUS;

    let playing = candidates.iter().filter(|c| c.playing_since.is_some());
    if let Some(first) = playing.max_by_key(|c| (Reverse(c.playing_since), spotify(c), Reverse(c.bus))) {
        return Some(first.bus);
    }
    candidates
        .iter()
        .max_by_key(|c| (c.stopped_at, spotify(c), Reverse(c.bus)))
        .map(|c| c.bus)
}

/// One player being followed.
struct Tracked {
    /// The bus connection that owns the player's name (`:1.234`). Signals are
    /// stamped with this, not with the well-known name.
    owner: String,
    source: Source,
    proxy: PlayerProxy<'static>,
    /// Latest state; `None` if the player didn't answer (e.g. still starting up).
    state: Option<NowPlaying>,
    playing_since: Option<u64>,
    stopped_at: u64,
}

/// All players on the bus, keyed by well-known bus name.
#[derive(Default)]
struct Players {
    map: HashMap<String, Tracked>,
    /// Logical clock for ordering play/stop events. Simpler than timestamps, and
    /// two events can never get the same value.
    clock: u64,
    /// True while reading the players that were already there when we started.
    /// They all get time 0, so if several are already playing it's a tie (→ Spotify)
    /// rather than depending on the order the bus happened to list them in.
    discovering: bool,
}

impl Players {
    fn tick(&mut self) -> u64 {
        if self.discovering {
            return 0;
        }
        self.clock += 1;
        self.clock
    }

    /// Start following `bus` (or refresh it, if its owner changed).
    async fn add(&mut self, conn: &Connection, dbus: &DBusProxy<'_>, bus: &str) {
        let result: zbus::Result<()> = async {
            let owner = dbus.get_name_owner(BusName::try_from(bus)?).await?.to_string();
            let source = source(conn, bus).await?;
            let proxy = player(conn, bus).await?;
            self.map.insert(
                bus.to_owned(),
                Tracked { owner, source, proxy, state: None, playing_since: None, stopped_at: 0 },
            );
            Ok(())
        }
        .await;
        match result {
            Ok(()) => self.refresh(bus).await,
            // It may have quit already; the next NameOwnerChanged tells us if it's back.
            Err(err) => eprintln!("cosmic-applet-spotify: couldn't follow player {bus}: {err}"),
        }
    }

    /// Re-read one player's state and update its play/stop times.
    async fn refresh(&mut self, bus: &str) {
        let Some(tracked) = self.map.get(bus) else { return };
        let state = snapshot(&tracked.proxy, &tracked.source).await.ok();
        let was_playing = tracked.playing_since.is_some();
        let is_playing = state.as_ref().is_some_and(|s| s.playing);
        let now = if was_playing != is_playing { self.tick() } else { 0 };

        let Some(tracked) = self.map.get_mut(bus) else { return };
        tracked.state = state;
        match (was_playing, is_playing) {
            (false, true) => tracked.playing_since = Some(now),
            (true, false) => {
                tracked.playing_since = None;
                tracked.stopped_at = now;
            }
            _ => {}
        }
    }

    /// Re-read every browser player, after their audio stream changed.
    async fn refresh_browsers(&mut self) {
        let browsers: Vec<String> =
            self.map.iter().filter(|(_, t)| t.source.is_browser()).map(|(bus, _)| bus.clone()).collect();
        for bus in browsers {
            self.refresh(&bus).await;
        }
    }

    /// Well-known name of the player whose bus connection is `owner`.
    fn bus_owned_by(&self, owner: &str) -> Option<String> {
        self.map.iter().find(|(_, t)| t.owner == owner).map(|(bus, _)| bus.clone())
    }

    /// State of the player to show, per [`choose`].
    fn current(&self) -> Option<NowPlaying> {
        let candidates: Vec<Candidate> = self
            .map
            .iter()
            .filter(|(_, t)| t.state.is_some()) // skip unresponsive players
            .map(|(bus, t)| Candidate { bus, playing_since: t.playing_since, stopped_at: t.stopped_at })
            .collect();
        let bus = choose(&candidates)?;
        self.map.get(bus)?.state.clone()
    }
}

fn is_player(bus: &str) -> bool {
    bus.starts_with(MPRIS_PREFIX) && !IGNORED_BUSES.contains(&bus)
}

/// Stream of "what to show" changes, for use with `Subscription::run`.
/// Emits the current state immediately, then again on every change.
pub fn watch() -> impl Stream<Item = Option<NowPlaying>> {
    cosmic::iced::stream::channel(8, async |mut output: Sender<Option<NowPlaying>>| {
        loop {
            if let Err(err) = watch_session(&mut output).await {
                eprintln!("cosmic-applet-spotify: D-Bus watch failed: {err}; retrying");
            }
            if output.is_closed() {
                return;
            }
            let _ = output.send(None).await;
            tokio::time::sleep(RECONNECT_DELAY).await;
        }
    })
}

async fn watch_session(output: &mut Sender<Option<NowPlaying>>) -> zbus::Result<()> {
    let conn = connection().await?;
    let dbus = DBusProxy::new(conn).await?;

    // Subscribe before listing, so a player that appears in between isn't missed.
    let mut owner_changes = dbus.receive_name_owner_changed().await?;
    // Property changes from *every* player: same object path, any sender.
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .interface("org.freedesktop.DBus.Properties")?
        .member("PropertiesChanged")?
        .path(MPRIS_PATH)?
        .build();
    let mut prop_changes = MessageStream::for_match_rule(rule, conn, None).await?;
    // Browser volume lives in the sound server, which doesn't use MPRIS signals.
    // `None` if `pactl` is missing; browser volume then just isn't followed.
    let mut audio_events = crate::audio::Events::subscribe();

    let mut players = Players { discovering: true, ..Default::default() };
    for name in dbus.list_names().await? {
        if is_player(name.as_str()) {
            players.add(conn, &dbus, name.as_str()).await;
        }
    }
    players.discovering = false;

    let mut last = None;
    loop {
        let state = players.current();
        if state != last {
            last = state.clone();
            if output.send(state).await.is_err() {
                return Ok(()); // subscription dropped
            }
        }

        tokio::select! {
            change = prop_changes.next() => {
                let Some(msg) = change else {
                    return Err(zbus::Error::Failure("PropertiesChanged stream ended".into()));
                };
                let msg = msg?;
                let sender = msg.header().sender().map(|s| s.to_string());
                if let Some(bus) = sender.and_then(|s| players.bus_owned_by(&s)) {
                    players.refresh(&bus).await;
                }
            }
            // `if` guard: without `pactl` this branch is skipped entirely.
            event = async { audio_events.as_mut()?.next().await }, if audio_events.is_some() => {
                match event {
                    Some(()) => players.refresh_browsers().await,
                    None => audio_events = None, // pactl exited; stop listening
                }
            }
            change = owner_changes.next() => {
                let Some(signal) = change else {
                    return Err(zbus::Error::Failure("NameOwnerChanged stream ended".into()));
                };
                let args = signal.args()?;
                let bus = args.name().as_str();
                if !is_player(bus) {
                    continue;
                }
                players.map.remove(bus);
                // A new owner means the player started (or restarted).
                if args.new_owner().is_some() {
                    players.add(conn, &dbus, bus).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YT: &str = "org.mpris.MediaPlayer2.brave.instance2";
    const VLC: &str = "org.mpris.MediaPlayer2.vlc";

    fn c(bus: &str, playing_since: Option<u64>, stopped_at: u64) -> Candidate<'_> {
        Candidate { bus, playing_since, stopped_at }
    }

    #[test]
    fn no_players_means_nothing_to_show() {
        assert_eq!(choose(&[]), None);
    }

    #[test]
    fn a_playing_player_beats_paused_ones() {
        assert_eq!(choose(&[c(SPOTIFY_BUS, None, 5), c(YT, Some(3), 0)]), Some(YT));
    }

    #[test]
    fn first_to_start_playing_keeps_the_panel() {
        assert_eq!(choose(&[c(SPOTIFY_BUS, Some(2), 0), c(YT, Some(7), 0)]), Some(SPOTIFY_BUS));
        assert_eq!(choose(&[c(SPOTIFY_BUS, Some(9), 0), c(YT, Some(4), 0)]), Some(YT));
    }

    #[test]
    fn when_all_paused_the_last_one_playing_stays() {
        // YouTube was paused after Spotify, so it stays up, ready to resume.
        assert_eq!(choose(&[c(SPOTIFY_BUS, None, 3), c(YT, None, 8)]), Some(YT));
    }

    #[test]
    fn ties_go_to_spotify_then_bus_name() {
        assert_eq!(choose(&[c(YT, None, 0), c(SPOTIFY_BUS, None, 0)]), Some(SPOTIFY_BUS));
        assert_eq!(choose(&[c(YT, None, 0), c(VLC, None, 0)]), Some(YT));
    }

    #[test]
    fn playerctld_is_not_a_player() {
        assert!(is_player(SPOTIFY_BUS));
        assert!(is_player(YT));
        assert!(!is_player("org.mpris.MediaPlayer2.playerctld"));
        assert!(!is_player("org.freedesktop.Notifications"));
    }

    #[test]
    fn icon_names_for_a_browser_without_desktop_entry() {
        let source = Source { bus: YT.into(), identity: "Brave".into(), desktop_entry: None };
        assert_eq!(source.icon_names(), ["com.brave.Browser", "brave-browser", "brave"]);
    }

    #[test]
    fn icon_names_prefer_the_desktop_entry() {
        let source = Source { bus: VLC.into(), identity: "VLC media player".into(), desktop_entry: Some("vlc".into()) };
        assert_eq!(source.icon_names(), ["vlc", "vlc-media-player"]);
    }
}
