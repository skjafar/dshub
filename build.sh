#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
case "${1:-bin}" in
  dev) cargo run ;;
  bin) cargo build --release --workspace ;;
  run) ./target/release/dshub ;;
  test) cargo test --workspace; cargo clippy --workspace --all-targets -- -D warnings ;;
  pkg)
    cargo build --release --workspace
    stage="target/package/dshub"
    mkdir -p "$stage/DEBIAN" "$stage/usr/bin" "$stage/usr/share/applications" "$stage/usr/share/icons/hicolor/128x128/apps" "$stage/usr/share/doc/dshub"
    install -m755 target/release/dshub "$stage/usr/bin/dshub"
    install -m755 target/release/dshub-tui "$stage/usr/bin/dshub-tui"
    install -m644 packaging/dshub.desktop "$stage/usr/share/applications/dshub.desktop"
    install -m644 assets/icon.png "$stage/usr/share/icons/hicolor/128x128/apps/dshub.png"
    install -m644 LICENSE "$stage/usr/share/doc/dshub/copyright"
    version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
    arch=$(dpkg --print-architecture)
    cat > "$stage/DEBIAN/control" <<CONTROL
Package: dshub
Version: $version
Section: electronics
Priority: optional
Architecture: $arch
Maintainer: Sofian Jafar <skjafar@gmail.com>
Depends: libegl1, libgl1, libxkbcommon0
Recommends: xdg-desktop-portal
Description: Native Rust device monitoring and control workstation
CONTROL
    dpkg-deb --root-owner-group --build "$stage" "target/package/dshub_${version}_${arch}.deb"
    ;;
  tui)
    # DSHub in the terminal: one static file for this computer. With rustup,
    # install the target first: rustup target add "$target".
    target="$(uname -m)-unknown-linux-musl"
    cargo build --locked --release -p dshub-tui --target "$target"
    ls -l "${CARGO_TARGET_DIR:-target}/$target/release/dshub-tui"
    ;;
  *) echo "Usage: $0 {dev|bin|run|test|pkg|tui}" >&2; exit 2 ;;
esac
