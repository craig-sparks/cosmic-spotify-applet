//! Remembers the player's volume from before muting, across applet restarts.
//!
//! MPRIS has no "mute" flag, only a volume, so muting means setting the volume to 0.
//! The level to restore has to be stored by us. (Browsers are muted through their
//! audio stream instead, see `audio.rs`, but the applet treats them the same way.)
//! There is one saved level, shared by all players. It's kept in COSMIC's *state* store
//! (`~/.local/state/cosmic/<APP_ID>/v1/volume_before_mute`), which is meant for
//! remembered state rather than user settings.

use cosmic::cosmic_config::{self, ConfigGet, ConfigSet};

const KEY: &str = "volume_before_mute";
const VERSION: u64 = 1;

/// The saved pre-mute volume, if any.
pub fn load(app_id: &str) -> Option<f64> {
    let store = cosmic_config::Config::new_state(app_id, VERSION).ok()?;
    store.get::<Option<f64>>(KEY).ok().flatten()
}

/// Save (or, with `None`, forget) the pre-mute volume.
pub fn save(app_id: &str, volume: Option<f64>) {
    let result = cosmic_config::Config::new_state(app_id, VERSION).and_then(|store| store.set(KEY, volume));
    if let Err(err) = result {
        eprintln!("cosmic-applet-spotify: couldn't save the pre-mute volume: {err}");
    }
}
