//! Starting Spotify when it isn't running.
//!
//! Spotify can be installed as a Flatpak, a distro package or a Snap. Rather than
//! parsing desktop files, we try the two commands that cover all of them:
//! `flatpak run com.spotify.Client` if the Flatpak is installed, otherwise `spotify`
//! (provided by both the distro package and the Snap).

use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const FLATPAK_APP_ID: &str = "com.spotify.Client";

/// Launch Spotify in the background. Logs (rather than returns) failures, since the
/// caller can't do anything useful about them.
pub fn spotify() {
    if let Err(err) = spawn_detached(spotify_command()) {
        eprintln!("cosmic-applet-spotify: couldn't start Spotify: {err}");
    }
}

/// The command that starts Spotify on this system.
fn spotify_command() -> Command {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if flatpak_installed(home.as_deref()) {
        let mut cmd = Command::new("flatpak");
        cmd.args(["run", FLATPAK_APP_ID]);
        cmd
    } else {
        Command::new("spotify")
    }
}

/// Whether the Spotify Flatpak is installed system-wide or for this user.
fn flatpak_installed(home: Option<&Path>) -> bool {
    let system = Path::new("/var/lib/flatpak/app").join(FLATPAK_APP_ID);
    let user = home.map(|h| h.join(".local/share/flatpak/app").join(FLATPAK_APP_ID));
    system.exists() || user.is_some_and(|path| path.exists())
}

/// Start `cmd` without tying it to the applet:
/// - its own process group, so restarting the panel doesn't take Spotify down with it
/// - no inherited stdin/stdout/stderr
/// - a thread that waits for it to exit, so it never lingers as a zombie process
fn spawn_detached(mut cmd: Command) -> io::Result<()> {
    let mut child = cmd
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_a_user_flatpak_install() {
        let home = std::env::temp_dir().join("spotify-applet-launch-test");
        let app_dir = home.join(".local/share/flatpak/app").join(FLATPAK_APP_ID);
        std::fs::create_dir_all(&app_dir).unwrap();
        assert!(flatpak_installed(Some(&home)));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn no_flatpak_without_the_app_directory() {
        let home = std::env::temp_dir().join("spotify-applet-launch-test-empty");
        // The system-wide path is checked too; only assert when it's absent here.
        if !Path::new("/var/lib/flatpak/app").join(FLATPAK_APP_ID).exists() {
            assert!(!flatpak_installed(Some(&home)));
        }
    }
}
