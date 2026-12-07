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

With **Run in background** on (the default), the close button hides PixelDeck from the taskbar while devices and actions keep running. Click the tray icon to restore the window, or right-click it for **Show PixelDeck** and **Quit**. With **Run in background** off, the close button exits the app.

macOS and Linux are not supported by the native app yet.

### Codex and Claude usage

Open **Settings → AI Usage** and choose **Install** for Codex or Claude, then restart that CLI session. **Refresh usage** shows collected input/output/cache tokens and the latest provider-reported plan quota, with reset times and snapshot age. Token history starts when hooks are installed; it is not an account billing total.

Codex quotas use the signed-in Codex CLI. Claude quotas come from its status line after an API response on a supported subscription; PixelDeck forwards an existing status line and restores it on **Uninstall**. Missing or unavailable quotas stay unknown. Usage stays on this machine, without saving prompts or assistant text. Uninstall removes only PixelDeck's hooks and keeps recorded usage.

To put usage on the device, add **Dials → Widgets → AI Usage** to one touchscreen zone. That one dial shows **Codex and Claude together**, in separate provider rows, without selecting a provider. Each row shows the percentage left in each quota window, with the windows named under the provider (for example `5H | 7D`). It uses the same pixel font and column grid as the System Monitor dial. Claude quota is fetched by the installed hook after each reply, so it also works in the VS Code extension. Token counters remain in Settings. Previously saved Token Usage slots load as AI Usage, and old provider selections are ignored.

The dial uses a borderless black background and updates every 5 seconds; pressing it or touching its screen refreshes the local snapshot. Codex quota requests are shared and limited to once per minute while the dial is visible. Unknown or expired quotas show `--`; old snapshots are dimmed and marked **old**. A provider with no data keeps its row and shows what needs attention, without hiding the other provider.

The **Weather** action uses the 12 bundled [IQAir weather icons](https://api-docs.iqair.com/), matched to the weather condition and day/night. Icons are available offline. Choose the main reading (temperature, feels like, wind speed in km/h or rain chance) and toggle the icon, condition and additional readings independently in the action settings. The layout adapts to the selected readings: a large single value, a primary/secondary pair, or two/three detail columns.

The **Air Quality** action accepts an IQAir Community API key and latitude/longitude in its options. It displays US AQI, the AQI category, temperature (°C), wind speed (converted from m/s to km/h) and humidity from the nearest available city; that city may differ from the requested district. The free plan does not include PM2.5 concentration. Without a key, existing actions continue reading their IQAir location URL. Identical requests share results for 60 seconds. HTTP 429 and API quota errors pause requests (Retry-After when supplied, otherwise 15 minutes). No other provider is substituted. The default refresh is one hour; five minutes uses about 8,640 calls per 30 days for one location, excluding manual refreshes.

All IQAir API actions share a persisted free-plan budget, including manual refreshes, different keys, locations and profile changes: at most 5 calls per rolling minute, 500 per rolling 24 hours and 10,000 per rolling 31 days, with a one-second timing margin. Rolling windows conservatively cover calendar reset boundaries. Calls are recorded in `iqair-quota.json` under the app config directory before sending, including failed requests; cache hits use no quota. Restarting the app keeps this history. At the limit the action waits and keeps its last reading; without a reading it displays a quota waiting message. If the history cannot be read or saved, no API request is sent. This counts requests from this version of the app, not earlier usage or use of the same key in other applications.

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
