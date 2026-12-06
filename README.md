<div align="center">

<img src="assets/logo.svg" alt="Pixeldeck Ajazz" width="190" />

# Pixeldeck Ajazz

### Make every key, dial, and touchscreen zone yours.

Open-source desktop control software built specifically for Ajazz stream controllers.

[![Latest release](https://img.shields.io/github/v/release/dvgamerr-app/pixeldeck-ajazz?style=flat-square&color=4f8cff)](https://github.com/dvgamerr-app/pixeldeck-ajazz/releases/latest)
[![Checks](https://img.shields.io/github/actions/workflow/status/dvgamerr-app/pixeldeck-ajazz/native.yml?branch=main&style=flat-square&label=checks)](https://github.com/dvgamerr-app/pixeldeck-ajazz/actions/workflows/native.yml)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-6d5dfc?style=flat-square)](LICENSE.md)
[![Windows](https://img.shields.io/badge/platform-Windows-1f9d76?style=flat-square)](#installation)

[Download](https://github.com/dvgamerr-app/pixeldeck-ajazz/releases/latest) · [Supported devices](#supported-devices) · [Build from source](#development) · [Report a bug](https://github.com/dvgamerr-app/pixeldeck-ajazz/issues)

</div>

---

Pixeldeck Ajazz turns an Ajazz control deck into a flexible desktop workspace. Assign actions to display keys, use rotary encoders and touchscreen zones, organize layouts into profiles, and switch context without reaching for the mouse.

It started as a hard fork of [OpenDeck](https://github.com/nekename/OpenDeck) and is now a native Rust app built with [GPUI](https://www.gpui.rs/): no webview, no plugin runtime, with the Ajazz driver and every action compiled in.

## Highlights

- **Ajazz-native hardware support** — USB/HID discovery, correct key geometry, brightness, boot images, and device-specific image conversion.
- **Keys, dials, and touch zones** — configure keypad and encoder actions from one visual editor.
- **Fast profile workflows** — create folders, rename profiles, map profiles to applications, or page through an ordered set with a dial.
- **Readable dial feedback** — Profile Pagination shows the active profile and page indicators on supported LCD zones.
- **Built-in actions** — Multi/Toggle Action, Run Command, Input Simulation, Switch Profile, Profile Pagination, Device Brightness, System Monitor, Volume, and widgets for gold, currency, stocks, air quality, weather, PowerShell and work hours.
- **Local-first configuration** — profiles and settings stay on your computer.

## Supported devices

| Device             | Display keys |                 Encoders / touch |
| ------------------ | -----------: | -------------------------------: |
| Ajazz AKP153       |           18 |                                — |
| Ajazz AKP153E      |           18 |                                — |
| Ajazz AKP153R      |           18 |                                — |
| Ajazz AKP815       |           15 |                                — |
| Ajazz AKP03        |            6 |                       3 encoders |
| Ajazz AKP03E       |            6 |                       3 encoders |
| Ajazz AKP03R       |            6 |                       3 encoders |
| Ajazz AKP03R rev 2 |            6 |                       3 encoders |
| Ajazz AKP05E_552A  |           10 | 4 encoders + 4 touchscreen zones |

> [!IMPORTANT]
> AKP05E_552A is the exact supported model name. Its touchscreen is one physical strip exposed as four configurable action zones.

## Installation

Download the newest package from [GitHub Releases](https://github.com/dvgamerr-app/pixeldeck-ajazz/releases/latest).

### Windows

1. Download `PixelDeck-<version>-setup.exe`.
2. Run the installer (no administrator rights needed), connect the device, and launch PixelDeck.
3. If Windows warns about an unsigned community build, verify that it came from this repository before continuing.

Closing the window keeps PixelDeck in the tray when **Run in background** is on; use the tray menu to show or quit it.

macOS and Linux are not supported by the native app yet.

## Profile Pagination in 30 seconds

1. Drop **Profile Pagination** onto an encoder/touchscreen zone.
2. In the inspector, click profiles to add them as pages; the click order is the page order.
3. Click a page again to remove it.
4. Place the action on the same dial position in every selected profile.
5. Turn the dial to move between profiles; the order wraps at both ends.

The inspector saves changes immediately. Renamed and deleted profiles are also updated in pagination, application mappings, and Switch Profile actions.

## Development

### Prerequisites

- A stable [Rust toolchain](https://rustup.rs/) (MSVC on Windows)
- For release builds: the Windows SDK (for `fxc.exe`) and [NSIS](https://nsis.sourceforge.io/) for the installer

### Run locally

```bash
git clone https://github.com/dvgamerr-app/pixeldeck-ajazz.git
cd pixeldeck-ajazz
cargo run --manifest-path native/Cargo.toml
```

Only one copy runs at a time; starting a second one brings the first to the front.

### Useful commands

| Command | Purpose |
| --- | --- |
| `cargo run --manifest-path native/Cargo.toml` | Start the app |
| `cargo test --manifest-path native/Cargo.toml` | Test the app and built-in actions |
| `cargo test --manifest-path lib/ajazz-sdk/Cargo.toml` | Test the Ajazz driver |
| `cargo clippy --all-targets --manifest-path native/Cargo.toml -- -D warnings` | Lint |
| `pwsh scripts/package-native.ps1` | Release build and NSIS installer |

### Project map

```text
native/src/            GPUI app: core, device loop, rendering, UI, built-in actions
native/src/builtin/    Former Starter Pack and Widgets plugins, compiled in
native/assets/         Icons, fonts and overlay images
native/installer/      NSIS installer script
lib/ajazz-sdk/         Ajazz HID driver and protocol
docs/GPUI_PORT_PLAN.md How the Tauri app was ported
```

## Contributing

Bug reports, device traces, documentation improvements, and focused pull requests are welcome. Before opening a pull request:

1. Keep device-specific geometry and protocol behavior covered by tests.
2. Run fmt, clippy and both test suites from the table above.
3. Describe the device model and operating system used for hardware testing.

## Troubleshooting

- **Device not detected:** reconnect the USB cable and check that **Disable devices** is off in Settings; logs are in `%APPDATA%\pixeldeck-native\logs`.
- **PowerShell widget fails:** put the script in the `scripts` folder next to `pixeldeck-native.exe`.
- **Profile dial disappears after switching:** add Profile Pagination to the same encoder slot in every profile in its page order.

## Credits and license

Pixeldeck Ajazz builds on [OpenDeck](https://github.com/nekename/OpenDeck) and the work of its contributors. Thank you to everyone testing Ajazz hardware and sharing protocol findings.

Licensed under the [GNU General Public License v3.0 or later](LICENSE.md).
