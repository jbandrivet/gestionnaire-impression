#!/bin/sh
# Fabrique gestionnaire-impression_<version>_amd64.deb à la racine du projet.
set -eu
cd "$(dirname "$0")/.."

PKG=gestionnaire-impression
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ARCH=$(dpkg --print-architecture)
DEB="${PKG}_${VERSION}_${ARCH}.deb"
ROOT=target/deb/$PKG

# Compilé dans Ubuntu 22.04 (Docker), pour se lancer aussi sur les systèmes plus anciens.
GLIBC_MAX=2.35
BIN=target/ubuntu2204/release
docker build -q -t acces-ssh-construction packaging/ >/dev/null
mkdir -p "$HOME/.cargo/registry"
docker run --rm --user "$(id -u):$(id -g)" \
    -v "$PWD:/projet" -w /projet \
    -v "$HOME/.cargo/registry:/cargo/registry" \
    -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=target/ubuntu2204 \
    -e RUSTFLAGS="--remap-path-prefix=/cargo=cargo" \
    -e PATH=/opt/rust/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    acces-ssh-construction /opt/rust/bin/cargo build --release --locked
rm -rf "$ROOT"
GLIBC=$(objdump -T "$BIN/$PKG" | awk '$2 != "w"' | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -1)
if [ "$(printf '%s\n%s\n' "$GLIBC" "$GLIBC_MAX" | sort -V | tail -1)" != "$GLIBC_MAX" ]; then
    echo "Le programme exige la glibc $GLIBC (maximum voulu : $GLIBC_MAX)" >&2
    exit 1
fi
install -Dm755 "$BIN/$PKG" "$ROOT/usr/bin/$PKG"
install -Dm755 packaging/auto-maj "$ROOT/usr/libexec/$PKG/auto-maj"
install -Dm644 packaging/org.gestionnaireimpression.policy "$ROOT/usr/share/polkit-1/actions/org.gestionnaireimpression.policy"
install -Dm644 packaging/$PKG.desktop "$ROOT/usr/share/applications/$PKG.desktop"
install -Dm644 packaging/$PKG.svg "$ROOT/usr/share/icons/hicolor/scalable/apps/$PKG.svg"
install -Dm644 README.md "$ROOT/usr/share/doc/$PKG/README.md"
cat > "$ROOT/usr/share/doc/$PKG/copyright" <<COPYRIGHT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: $PKG

Files: *
Copyright: 2026 Jean-Baptiste Andrivet
License: GPL-3+
 On Debian systems, the full text of the GNU General Public License
 version 3 can be found in /usr/share/common-licenses/GPL-3.
COPYRIGHT
chmod 644 "$ROOT/usr/share/doc/$PKG/"*

mkdir -p "$ROOT/DEBIAN"
cat > "$ROOT/DEBIAN/control" <<CONTROL
Package: $PKG
Version: $VERSION
Section: utils
Priority: optional
Architecture: $ARCH
Installed-Size: $(du -sk "$ROOT/usr" | cut -f1)
Depends: libc6 (>= $GLIBC), libgcc-s1, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libx11-xcb1, libxcb1, libwayland-client0, libwayland-cursor0, libwayland-egl1, libx11-6, libxcursor1, libxrandr2, libxi6, cups-client, cups-ipp-utils, sane-utils, tesseract-ocr, tesseract-ocr-fra, tesseract-ocr-eng, ghostscript, qpdf, zenity, xdg-utils, xdg-user-dirs, ca-certificates, curl, apt, pkexec | policykit-1, polkitd | policykit-1
Recommends: cups, avahi-daemon, libnss-mdns, sane-airscan, ipp-usb, fonts-dejavu-core
Suggests: libreoffice-writer
Maintainer: Jean-Baptiste Andrivet <jbandrivet@users.noreply.github.com>
Description: niveaux d'encre, numérisation et impression
 Demande leur niveau d'encre aux imprimantes, en Wi-Fi ou en USB, numérise
 des documents en PDF avec reconnaissance du texte, photocopie et imprime.
 Se met à jour tout seul depuis sa page GitHub.
CONTROL

dpkg-deb --root-owner-group --build "$ROOT" "$DEB"
