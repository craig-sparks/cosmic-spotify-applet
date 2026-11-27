# Build and install tasks for the COSMIC Spotify applet.
# Run `just` (no arguments) to see this list with descriptions.

# ── Variables ────────────────────────────────────────────────────────────────
# `:=` defines a variable; use it in a recipe as {{name}}.

name := "cosmic-applet-spotify"
app_id := "com.github.craigsparks.CosmicAppletSpotify"

# Install locations (current user only, no sudo).
# env("VAR", fallback) reads an environment variable, with a default if it's unset.
# `/` joins paths.
home := env("HOME")
bin_dir := home / ".local/bin"
apps_dir := env("XDG_DATA_HOME", home / ".local/share") / "applications"

binary := "target/release" / name
installed_binary := bin_dir / name
installed_desktop := apps_dir / app_id + ".desktop"

# ── Recipes ──────────────────────────────────────────────────────────────────
# The comment directly above a recipe is its description in `just --list`.

# List available recipes
default:
    @just --list --unsorted

# Build the optimised release binary
build:
    cargo build --release

# Run the unit tests
test:
    cargo test

# Note: the panel may not have ~/.local/bin on its PATH, so the desktop entry's
# Exec= line is rewritten to the binary's full path.
# (Comments *inside* a recipe would be echoed when it runs, so they live up here.)

# Build, then install the binary and desktop entry for the current user
install: build
    install -Dm755 {{binary}} {{installed_binary}}
    mkdir -p {{apps_dir}}
    sed "s|^Exec=.*|Exec={{installed_binary}}|" resources/app.desktop > {{installed_desktop}}
    @echo "Installed {{name}}. Add it in COSMIC Settings → Desktop → Panel → Configure applets."

# Note: the leading `-` on `pkill` means "carry on even if this fails";
# pkill fails when nothing matches.

# Install, then restart the panel so it loads the new build
reload: install
    -pkill cosmic-panel
    @echo "Panel restarting with the new build."

# Remove everything `just install` added
uninstall:
    rm -f {{installed_binary}} {{installed_desktop}}
    @echo "Uninstalled {{name}}. Restart the panel (pkill cosmic-panel) to drop it from a running panel."
