use std::collections::HashMap;
use zbus::{proxy, zvariant::OwnedValue, Connection};

#[proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_service = "org.mpris.MediaPlayer2.spotify",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait Player {
    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    fn previous(&self) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedValue>>;
    #[zbus(property)]
    fn volume(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn set_volume(&self, volume: f64) -> zbus::Result<()>;
}

#[derive(Debug, Clone, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// 0.0..=1.0, as reported by the player.
    pub volume: f64,
}

pub async fn fetch() -> Option<NowPlaying> {
    let conn = Connection::session().await.ok()?;
    let player = PlayerProxy::new(&conn).await.ok()?;
    let status = player.playback_status().await.ok()?;
    let meta = player.metadata().await.ok()?;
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

    Some(NowPlaying { title, artist, playing: status == "Playing", volume })
}

pub async fn command(cmd: Command) {
    if let Ok(conn) = Connection::session().await {
        if let Ok(p) = PlayerProxy::new(&conn).await {
            let _ = match cmd {
                Command::PlayPause => p.play_pause().await,
                Command::Next => p.next().await,
                Command::Previous => p.previous().await,
                Command::SetVolume(v) => p.set_volume(v.clamp(0.0, 1.0)).await,
            };
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
    SetVolume(f64),
}