//! Volume and mute for players that ignore MPRIS volume, i.e. browsers.
//!
//! Chromium-based browsers accept MPRIS `Volume` writes but ignore them, so for
//! browser players the applet controls the browser's **audio stream** in the sound
//! server instead, using `pactl` (works with PipeWire and PulseAudio).
//!
//! A browser plays every tab through the same stream, so this mutes or changes the
//! volume of the whole browser, not just one tab.

use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{ChildStdout, Command};

use crate::mpris::Source;

/// `pactl` volumes are integers where this means 100%.
const VOLUME_NORM: f64 = 65536.0;
/// Two volumes closer than this (as 0.0..=1.0) count as the same.
const VOLUME_EPSILON: f64 = 0.01;
/// After a change event, wait this long for more before reacting, so a slider drag
/// (dozens of events) causes one refresh, not dozens.
const EVENT_SETTLE: Duration = Duration::from_millis(30);

/// One audio stream ("sink input") playing to a speaker.
#[derive(Debug, Clone, PartialEq)]
struct Stream {
    index: u64,
    muted: bool,
    /// 1.0 = 100%. Can be higher: streams can be boosted above 100%.
    volume: f64,
    /// `application.name`, e.g. "Brave".
    app_name: String,
    /// `pipewire.access.portal.app_id` (Flatpak ID, e.g. `com.brave.Browser`).
    app_id: String,
    /// `application.process.binary`, e.g. "brave".
    binary: String,
}

/// What the applet should show for a browser: its stream's mute flag and volume.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamState {
    pub muted: bool,
    /// 0.0..=1.0 (boosted streams are reported as 1.0).
    pub volume: f64,
}

/// One `pactl` call needed to apply a volume change.
#[derive(Debug, Clone, PartialEq)]
enum Action {
    Mute(bool),
    /// 0.0..=1.0.
    Volume(f64),
}

/// Parse `pactl -f json list sink-inputs`. Entries that don't look right are skipped.
fn parse_streams(json: &str) -> Vec<Stream> {
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let prop = |key: &str| entry["properties"][key].as_str().unwrap_or_default().to_owned();
            // Per-channel volumes; the loudest channel stands for the stream.
            let volume = entry["volume"]
                .as_object()?
                .values()
                .filter_map(|channel| channel["value"].as_f64())
                .fold(0.0, f64::max)
                / VOLUME_NORM;
            Some(Stream {
                index: entry["index"].as_u64()?,
                muted: entry["mute"].as_bool()?,
                volume,
                app_name: prop("application.name"),
                app_id: prop("pipewire.access.portal.app_id"),
                binary: prop("application.process.binary"),
            })
        })
        .collect()
}

/// Whether `stream` belongs to the app behind `source`: by app name ("Brave" =
/// the player's `Identity`), or by Flatpak ID / binary name, which are among the
/// names we already use to find the app's icon.
fn belongs_to(stream: &Stream, source: &Source) -> bool {
    if !source.identity.is_empty() && stream.app_name.eq_ignore_ascii_case(&source.identity) {
        return true;
    }
    let names = source.icon_names();
    [&stream.app_id, &stream.binary]
        .into_iter()
        .filter(|value| !value.is_empty())
        .any(|value| names.iter().any(|name| name.eq_ignore_ascii_case(value)))
}

/// The combined state of an app's streams: muted only if all of them are, and the
/// loudest one's volume. `None` if the app has no stream right now.
fn combined_state(streams: &[&Stream]) -> Option<StreamState> {
    if streams.is_empty() {
        return None;
    }
    Some(StreamState {
        muted: streams.iter().all(|s| s.muted),
        volume: streams.iter().map(|s| s.volume).fold(0.0, f64::max).min(1.0),
    })
}

/// What to do to `stream` so the applet's volume becomes `target` (0.0..=1.0).
///
/// The applet treats volume 0 as "muted", so 0 sets the stream's mute flag and
/// keeps its level. Any other value unmutes it. If that value is just the level
/// the applet was already showing (unmuting restores the saved level), the
/// stream's own volume is left alone, so a boosted 150% stream isn't cut to 100%.
fn plan(stream: &Stream, target: f64) -> Vec<Action> {
    if target <= 0.0 {
        return vec![Action::Mute(true)];
    }
    let shown = stream.volume.min(1.0);
    let mut actions = Vec::new();
    if (target - shown).abs() >= VOLUME_EPSILON {
        actions.push(Action::Volume(target.min(1.0)));
    }
    if stream.muted {
        actions.push(Action::Mute(false));
    }
    actions
}

/// All sink inputs, or an empty list if `pactl` isn't available.
async fn list_streams() -> Vec<Stream> {
    let output = Command::new("pactl")
        .args(["-f", "json", "list", "sink-inputs"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await;
    match output {
        Ok(out) if out.status.success() => parse_streams(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

async fn run(action: &Action, index: u64) {
    let index = index.to_string();
    let args = match action {
        Action::Mute(muted) => vec!["set-sink-input-mute".to_owned(), index, if *muted { "1" } else { "0" }.to_owned()],
        Action::Volume(v) => vec!["set-sink-input-volume".to_owned(), index, format!("{}%", (v * 100.0).round())],
    };
    let status = Command::new("pactl").args(&args).stdin(Stdio::null()).status().await;
    if !matches!(status, Ok(s) if s.success()) {
        eprintln!("cosmic-applet-spotify: pactl {} failed", args.join(" "));
    }
}

/// Current mute/volume of `source`'s audio, or `None` if it has no stream (it may
/// be paused, or `pactl` is missing).
pub async fn state(source: &Source) -> Option<StreamState> {
    let streams = list_streams().await;
    let mine: Vec<&Stream> = streams.iter().filter(|s| belongs_to(s, source)).collect();
    combined_state(&mine)
}

/// Set `source`'s audio to `volume` (0.0 = muted). Returns `false` if it has no
/// stream to change, so the caller can fall back to MPRIS.
pub async fn set_volume(source: &Source, volume: f64) -> bool {
    let streams = list_streams().await;
    let mine: Vec<&Stream> = streams.iter().filter(|s| belongs_to(s, source)).collect();
    for stream in &mine {
        for action in plan(stream, volume) {
            run(&action, stream.index).await;
        }
    }
    !mine.is_empty()
}

/// Sound-server events about streams (one per burst of changes), from `pactl subscribe`.
pub struct Events {
    lines: Lines<BufReader<ChildStdout>>,
    /// Kept so `pactl` is killed when this is dropped (`kill_on_drop`).
    _child: tokio::process::Child,
}

impl Events {
    /// Start listening, or `None` if `pactl` can't be started.
    pub fn subscribe() -> Option<Self> {
        let mut child = Command::new("pactl")
            .arg("subscribe")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        Some(Self { lines: BufReader::new(stdout).lines(), _child: child })
    }

    /// Wait for the next change to any stream ("Event 'change' on sink-input #178"),
    /// then swallow the rest of the burst. `None` if `pactl` exited.
    pub async fn next(&mut self) -> Option<()> {
        loop {
            let line = self.lines.next_line().await.ok()??;
            if line.contains("sink-input") {
                break;
            }
        }
        while let Ok(Ok(Some(_))) = tokio::time::timeout(EVENT_SETTLE, self.lines.next_line()).await {}
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trimmed-down real output of `pactl -f json list sink-inputs`.
    const SAMPLE: &str = r#"[
      {"index":102,"mute":false,
       "volume":{"aux0":{"value":65536,"value_percent":"100%"},"aux1":{"value":65536,"value_percent":"100%"}},
       "properties":{"application.name":"Spotify","media.name":"Spotify"}},
      {"index":178,"mute":true,
       "volume":{"front-left":{"value":99957,"value_percent":"153%"},"front-right":{"value":99957,"value_percent":"153%"}},
       "properties":{"application.name":"Brave","pipewire.access.portal.app_id":"com.brave.Browser",
                     "application.process.binary":"brave","media.name":"Playback"}}
    ]"#;

    fn brave() -> Source {
        Source { bus: "org.mpris.MediaPlayer2.brave.instance2".into(), identity: "Brave".into(), desktop_entry: None }
    }

    fn stream(muted: bool, volume: f64) -> Stream {
        Stream { index: 1, muted, volume, app_name: "Brave".into(), app_id: String::new(), binary: String::new() }
    }

    #[test]
    fn parses_pactl_json() {
        let streams = parse_streams(SAMPLE);
        assert_eq!(streams.len(), 2);
        assert_eq!(streams[1].index, 178);
        assert!(streams[1].muted);
        assert!((streams[1].volume - 1.525).abs() < 0.001);
        assert_eq!(streams[1].app_id, "com.brave.Browser");
        assert!(parse_streams("not json").is_empty());
    }

    #[test]
    fn finds_the_browsers_stream_only() {
        let streams = parse_streams(SAMPLE);
        let mine: Vec<_> = streams.iter().filter(|s| belongs_to(s, &brave())).map(|s| s.index).collect();
        assert_eq!(mine, [178]);
    }

    #[test]
    fn matches_by_flatpak_id_when_the_name_differs() {
        let s = Stream { app_name: "Brave Browser".into(), app_id: "com.brave.Browser".into(), ..stream(false, 1.0) };
        assert!(belongs_to(&s, &brave()));
    }

    #[test]
    fn boosted_volume_is_shown_as_full() {
        let streams = parse_streams(SAMPLE);
        let state = combined_state(&[&streams[1]]).unwrap();
        assert_eq!(state, StreamState { muted: true, volume: 1.0 });
        assert_eq!(combined_state(&[]), None);
    }

    #[test]
    fn zero_mutes_without_touching_the_level() {
        assert_eq!(plan(&stream(false, 0.6), 0.0), [Action::Mute(true)]);
    }

    #[test]
    fn unmuting_to_the_shown_level_keeps_a_boost() {
        // 153% is shown as 100%; restoring 100% must only unmute.
        assert_eq!(plan(&stream(true, 1.53), 1.0), [Action::Mute(false)]);
    }

    #[test]
    fn a_new_level_sets_volume_and_unmutes() {
        assert_eq!(plan(&stream(true, 0.8), 0.4), [Action::Volume(0.4), Action::Mute(false)]);
        assert_eq!(plan(&stream(false, 0.8), 0.4), [Action::Volume(0.4)]);
    }
}
