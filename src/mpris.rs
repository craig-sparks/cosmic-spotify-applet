//! Spotify control and state over MPRIS (D-Bus).
//!
//! State is event-driven: [`watch`] emits a fresh [`NowPlaying`] whenever Spotify
//! signals a property change, and `None` whenever Spotify quits.

use std::collections::HashMap;
use std::time::Duration;

use cosmic::iced::futures::{SinkExt, Stream, StreamExt, channel::mpsc::Sender};
use tokio::sync::OnceCell;
use zbus::fdo::{DBusProxy, PropertiesProxy};
use zbus::names::BusName;
use zbus::zvariant::ObjectPath;
use zbus::{Connection, proxy, zvariant::OwnedValue};

const SPOTIFY_BUS: &str = "org.mpris.MediaPlayer2.spotify";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
/// Delay before re-establishing the watch after a D-Bus error.
const RECONNECT_DELAY: Duration = Duration::from_secs(2);

#[proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_service = "org.mpris.MediaPlayer2.spotify",
    default_path = "/org/mpris/MediaPlayer2"
)]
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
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

/// Player proxy with property caching disabled, so every read is fresh.
/// (Change notifications come from [`watch_session`] instead.)
async fn player(conn: &Connection) -> zbus::Result<PlayerProxy<'static>> {
    PlayerProxy::builder(conn)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

async fn snapshot(player: &PlayerProxy<'_>) -> zbus::Result<NowPlaying> {
    let status = player.playback_status().await?;
    let meta = player.metadata().await?;
    let volume = player.volume().await.unwrap_or(1.0);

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
    // Spotify sends the length as u64 ("t"); other players may use i64 ("x").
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

    Ok(NowPlaying { title, artist, playing: status == "Playing", volume, art_url, length, track_id })
}

pub async fn command(cmd: Command) {
    let Ok(conn) = connection().await else { return };
    let Ok(p) = player(conn).await else { return };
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

/// Current playback position, or `None` if Spotify isn't reachable.
pub async fn position() -> Option<Duration> {
    let conn = connection().await.ok()?;
    let micros = player(conn).await.ok()?.position().await.ok()?;
    Some(Duration::from_micros(u64::try_from(micros).unwrap_or(0)))
}

/// Stream of Spotify state changes, for use with `Subscription::run`.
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
    let mut owner_changes = dbus
        .receive_name_owner_changed_with_args(&[(0, SPOTIFY_BUS)])
        .await?;
    let bus_name = BusName::try_from(SPOTIFY_BUS)?;

    loop {
        if !dbus.name_has_owner(bus_name.clone()).await? {
            // Spotify isn't running: report it and wait until something claims the name.
            let _ = output.send(None).await;
            if owner_changes.next().await.is_none() {
                return Err(zbus::Error::Failure("NameOwnerChanged stream ended".into()));
            }
            continue;
        }

        // Fresh proxies per Spotify instance, so signal matching follows the current owner.
        let player = player(conn).await?;
        let props = PropertiesProxy::builder(conn)
            .destination(SPOTIFY_BUS)?
            .path(MPRIS_PATH)?
            .build()
            .await?;
        let mut prop_changes = props.receive_properties_changed().await?;

        let mut last = None;
        loop {
            // Spotify can be briefly unresponsive while starting/quitting; treat as "not running".
            let state = snapshot(&player).await.ok();
            if state != last {
                last = state.clone();
                if output.send(state).await.is_err() {
                    return Ok(()); // subscription dropped
                }
            }

            tokio::select! {
                change = prop_changes.next() => {
                    if change.is_none() { break; }
                }
                // Spotify quit or restarted: re-check ownership and rebuild proxies.
                _ = owner_changes.next() => break,
            }
        }
    }
}
