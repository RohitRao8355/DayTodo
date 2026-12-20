#!/bin/sh
# Packs target/release/daytodo as a .deb in dist/.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"
bin=/usr/bin/daytodo

install -Dm755 target/release/daytodo "$root$bin"
install -Dm644 assets/daytodo.svg "$root/usr/share/icons/hicolor/scalable/apps/daytodo.svg"
install -Dm644 assets/fonts/LICENCE.txt "$root/usr/share/doc/daytodo/ubuntu-font-licence.txt"
mkdir -p "$root/usr/share/applications" "$root/usr/lib/systemd/user" "$root/DEBIAN" dist
sed "s|@BIN@|$bin|" assets/daytodo.desktop > "$root/usr/share/applications/daytodo.desktop"
for unit in daytodo-remind.service daytodo-remind.timer daytodo-tray.service; do
    sed "s|@BIN@|$bin|" "assets/$unit" > "$root/usr/lib/systemd/user/$unit"
done

cat > "$root/DEBIAN/control" <<END
Package: daytodo
Version: $version
Architecture: amd64
Maintainer: Rohit Rao <RohitRao8355@users.noreply.github.com>
Section: utils
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Conflicts: dayboard
Replaces: dayboard
Depends: libc6 (>= 2.35), libgcc-s1, libnotify-bin, libwayland-client0, libxkbcommon0, libxkbcommon-x11-0, xdg-utils
Homepage: https://github.com/RohitRao8355/dayboard
Description: Day planner with a page for each developer you mentor
 Month, week and day views, tasks, events, reminders, and merge requests
 waiting for your review in GitLab. Everything is stored on your computer.
END
# Both start at each user's next login.
cat > "$root/DEBIAN/postinst" <<'END'
#!/bin/sh
set -e
if [ "$1" = configure ]; then
    systemctl --global enable daytodo-remind.timer daytodo-tray.service || true
fi
END
cat > "$root/DEBIAN/prerm" <<'END'
#!/bin/sh
set -e
if [ "$1" = remove ]; then
    systemctl --global disable daytodo-remind.timer daytodo-tray.service || true
fi
END
chmod 755 "$root/DEBIAN/postinst" "$root/DEBIAN/prerm"
dpkg-deb --root-owner-group --build "$root" dist/daytodo-ubuntu-amd64.deb
