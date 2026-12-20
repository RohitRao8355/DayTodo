#!/bin/sh
# Builds Daytodo, adds it to the app menu for the current user, and starts a
# timer that shows reminders even while the window is closed, and the icon in
# the top bar.
# Run it again after changing the code. `./install.sh --remove` undoes it;
# your tasks are kept either way.
set -eu
cd "$(dirname "$0")"

data="${XDG_DATA_HOME:-$HOME/.local/share}"
bin="$HOME/.local/bin/daytodo"
entry="$data/applications/daytodo.desktop"
icon="$data/icons/hicolor/scalable/apps/daytodo.svg"
units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"

refresh() {
    update-desktop-database "$data/applications" 2>/dev/null || true
    # Without this, a stale cache can hide the new icon.
    touch "$data/icons/hicolor"
}

if [ "${1:-}" = "--remove" ]; then
    systemctl --user disable --now daytodo-remind.timer daytodo-tray.service 2>/dev/null || true
    rm -f "$bin" "$entry" "$icon" "$units/daytodo-remind.service" "$units/daytodo-remind.timer" "$units/daytodo-tray.service"
    systemctl --user daemon-reload 2>/dev/null || true
    refresh
    echo "Removed Daytodo from the app menu. Your tasks are still in $data/daytodo."
    exit 0
fi

cargo build --release
# Daytodo was called Dayboard before 0.4.0; take the old menu entry and
# services away. The app moves the old tasks folder itself.
systemctl --user disable --now dayboard-remind.timer dayboard-tray.service 2>/dev/null || true
rm -f "$HOME/.local/bin/dayboard" "$data/applications/dayboard.desktop" \
    "$data/icons/hicolor/scalable/apps/dayboard.svg" "$units/dayboard-remind.service" \
    "$units/dayboard-remind.timer" "$units/dayboard-tray.service"
# install replaces the file rather than writing into it, so this is safe
# while Daytodo is running.
install -Dm755 target/release/daytodo "$bin"
install -Dm644 assets/daytodo.svg "$icon"
mkdir -p "$data/applications"
sed "s|@BIN@|\"$bin\"|" assets/daytodo.desktop > "$entry"
refresh
mkdir -p "$units"
sed "s|@BIN@|$bin|" assets/daytodo-remind.service > "$units/daytodo-remind.service"
install -m644 assets/daytodo-remind.timer "$units/daytodo-remind.timer"
if systemctl --user daemon-reload && systemctl --user enable --now daytodo-remind.timer; then
    echo "Reminders are on, also while the window is closed."
else
    echo "The reminder timer could not start; reminders will need the window open." >&2
fi
sed "s|@BIN@|$bin|" assets/daytodo-tray.service > "$units/daytodo-tray.service"
# restart, so that an update replaces the running icon.
if systemctl --user daemon-reload && systemctl --user enable daytodo-tray.service \
    && systemctl --user restart daytodo-tray.service; then
    echo "The icon is in the top bar."
else
    echo "The top bar icon could not start." >&2
fi
echo "Installed. Search for Daytodo in Activities."
