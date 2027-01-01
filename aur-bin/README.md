# DSHub — AUR Package

Arch Linux package for DSHub, a native desktop application for monitoring and controlling industrial devices via TCP/UDP.

## Package Information

| Field | Value |
|-------|-------|
| Package name | `dshub-bin` |
| Architecture | `x86_64` |
| License | MIT |
| Runtime deps | `libgl`, `libxkbcommon`, `wayland`, X11 client libraries, `xdg-utils` (optional: `xdg-desktop-portal`) |

## Installation

### From AUR

```bash
# Using yay
yay -S dshub-bin

# Using paru
paru -S dshub-bin

# Manual
git clone https://aur.archlinux.org/dshub-bin.git
cd dshub-bin
makepkg -si
```

### After Installation

Launch DSHub from your application launcher or run:

```bash
dshub
```

To use DSHub in a terminal or over SSH, run:

```bash
dshub-tui
```

There is no service to start, no browser to open. DSHub is a self-contained desktop application.

## Installed Files

```
/usr/bin/dshub                              # Desktop application
/usr/bin/dshub-tui                          # DSHub in a terminal
/usr/share/applications/dshub.desktop       # Desktop entry
/usr/share/icons/hicolor/128x128/apps/dshub.png  # Icon
/usr/share/licenses/dshub-bin/LICENSE
```

## Uninstallation

```bash
yay -R dshub-bin
# or
paru -R dshub-bin
# or
sudo pacman -R dshub-bin
```

No leftover config files in `/etc` — user settings are stored in `~/.config/dshub/` and can be removed manually if desired.

## Building Locally

```bash
cd aur-bin/
makepkg -si
```

### Build Requirements

```bash
sudo pacman -S --needed base-devel
```

The PKGBUILD:
1. Downloads the pre-built binaries from the GitHub release
2. Downloads the source tarball for icons and desktop file
3. Installs the binaries, desktop entry, and icons

## Firewall Notes

DSHub communicates directly with devices — no ports need to be opened on the machine running DSHub. Outbound connections are made to:

| Port | Protocol | Purpose |
|------|----------|---------|
| 22011 | UDP | Device discovery (broadcast) + data |
| 22009 | TCP | Device data |
| 22012 | UDP | Fast sample stream |

If a host firewall blocks outbound UDP broadcast, discovery will fail.

## Troubleshooting

**App does not launch:**
```bash
# Run from terminal to see error output
dshub
```

**No window appears:** DSHub needs OpenGL. Check that a Mesa or vendor GL driver is installed (`libgl`).

**File dialogs do not open:** install `xdg-desktop-portal` and a backend for your desktop (for example `xdg-desktop-portal-gtk` or `-kde`).

## Support

- Issues: https://github.com/skjafar/dshub/issues
- AUR page: https://aur.archlinux.org/packages/dshub-bin
