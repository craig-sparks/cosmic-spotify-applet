//! User-configurable appearance, stored with COSMIC's config system.
//!
//! Each field is one file under `~/.config/cosmic/<APP_ID>/v1/`, named after the
//! field and containing a RON value (`true`, `140.0`, …). Missing files fall back to
//! [`Config::default`], so only changed options need to exist on disk. Changes are
//! picked up live by the subscription in `main.rs`.

// The derive macro generates code that refers to `cosmic_config::…`, so that name
// must be in scope.
use cosmic::cosmic_config::{self, CosmicConfigEntry, cosmic_config_derive::CosmicConfigEntry};

/// Accepted range for `pill_height`, as a fraction of the panel's applet height.
const PILL_HEIGHT_RANGE: std::ops::RangeInclusive<f32> = 0.5..=1.0;
/// Accepted range for `title_max_width`, in logical pixels.
const TITLE_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 40.0..=600.0;

#[derive(Debug, Clone, PartialEq, CosmicConfigEntry)]
#[version = 1]
pub struct Config {
    pub show_logo: bool,
    pub show_previous: bool,
    pub show_play_pause: bool,
    pub show_next: bool,
    pub show_title: bool,
    pub show_mute: bool,
    /// Max width of "Title — Artist" in the panel, in logical pixels; longer text scrolls.
    pub title_max_width: f32,
    /// Scroll speed for long titles, in logical pixels per second.
    pub scroll_speed: f32,
    /// Draw the rounded background behind the applet.
    pub pill: bool,
    /// Pill height as a fraction of the panel's applet height (0.5–1.0).
    pub pill_height: f32,
}

/// Compact defaults that suit regular-width monitors. Previous and mute are hidden in
/// the panel but always available in the popup.
impl Default for Config {
    fn default() -> Self {
        Self {
            show_logo: true,
            show_previous: false,
            show_play_pause: true,
            show_next: true,
            show_title: true,
            show_mute: false,
            title_max_width: 140.0,
            scroll_speed: 30.0,
            pill: true,
            pill_height: 0.75,
        }
    }
}

impl Config {
    /// Load the config, using defaults for anything missing or unreadable.
    pub fn load(app_id: &str) -> Self {
        let Ok(handle) = cosmic_config::Config::new(app_id, Self::VERSION) else {
            return Self::default();
        };
        match Self::get_entry(&handle) {
            Ok(config) => config,
            Err((errors, config)) => {
                Self::log_errors(&errors);
                config
            }
        }
    }

    /// Report real problems (e.g. a value that isn't valid RON), but not the normal
    /// "this option isn't set, so the default is used".
    pub fn log_errors(errors: &[cosmic_config::Error]) {
        for error in errors.iter().filter(|e| e.is_err()) {
            eprintln!("cosmic-applet-spotify: config error: {error}");
        }
    }

    /// `pill_height`, limited to a range that still looks sensible.
    pub fn pill_height(&self) -> f32 {
        self.pill_height.clamp(*PILL_HEIGHT_RANGE.start(), *PILL_HEIGHT_RANGE.end())
    }

    /// `title_max_width`, limited to a range that still looks sensible.
    pub fn title_max_width(&self) -> f32 {
        self.title_max_width.clamp(*TITLE_WIDTH_RANGE.start(), *TITLE_WIDTH_RANGE.end())
    }

    /// Whether any panel item is enabled. If none are, the logo is shown anyway, so
    /// the applet never becomes an invisible, unclickable zero-width strip.
    pub fn shows_anything(&self) -> bool {
        self.show_logo
            || self.show_previous
            || self.show_play_pause
            || self.show_next
            || self.show_title
            || self.show_mute
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_of_range_values_are_clamped() {
        let config = Config { pill_height: 3.0, title_max_width: 5.0, ..Config::default() };
        assert_eq!(config.pill_height(), 1.0);
        assert_eq!(config.title_max_width(), 40.0);
    }

    #[test]
    fn hiding_everything_is_detected() {
        let nothing = Config {
            show_logo: false,
            show_previous: false,
            show_play_pause: false,
            show_next: false,
            show_title: false,
            show_mute: false,
            ..Config::default()
        };
        assert!(!nothing.shows_anything());
        assert!(Config::default().shows_anything());
    }
}
