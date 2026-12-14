# Pixeldeck Ajazz Project Knowledge

## Scope and terminology

- This project is a native Rust desktop application for **stream controller / Stream Deck-style hardware**. It is not related to Valve's Steam Deck.
- It started as a hard fork of OpenDeck. The Tauri + Svelte app was replaced by a GPUI app in `native/` (see `docs/GPUI_PORT_PLAN.md`).
- The Ajazz HID driver is the local crate `lib/ajazz-sdk`.
- There is no webview, no JavaScript tooling and no plugin system. Do not add Bun, Node, Tauri, wry/WebView2 or plugin loading back.
- Windows is the first supported platform. macOS/Linux are not supported yet.

## Primary device: Ajazz AKP05E_552A

The exact model name matters. Use these names consistently:

- User-facing name: `Ajazz AKP05E_552A`
- Rust enum: `Kind::Akp05E552A`
- PID constant: `PID_AJAZZ_AKP05E_552A`
- USB VID/PID: `0x0300:0x3004`

Do not shorten the model to `AKP05`, `AKP05E`, or treat it as a generic four-column device.

### Physical layout

- 10 display buttons arranged as **2 rows × 5 columns**.
- One continuous physical touchscreen strip below the buttons.
- The touchscreen exposes **4 action zones** to the protocol.
- 4 rotary encoders/knobs below the touchscreen.

The touchscreen must look like one continuous screen in the UI. Do not draw four separate physical screens. Internally, it remains four `Encoder` slots because that is how the device protocol exposes the four zones.

### Display and image formats

- Button image: JPEG, `126×126`, rotated 180°, no mirroring.
- Full LCD strip metadata: `800×100`, JPEG, rotated 180°.
- Each touchscreen action-zone upload: JPEG, `176×112`, rotated 180°.
- The app renders keys at `144×144` and touch zones at `176×112` (`native/src/render.rs`); `ajazz-sdk` converts to the device formats.
- The UI scales the four zone canvases to adjacent `112×70` elements; their combined width matches the five-key preview row. Hardware image sizes are unchanged.
- Image writes are cached and require `flush()` before they appear on the hardware.
- `clear_all_button_images()` uses the `0xff` clear-all sentinel; `opendeck_to_device_key()` must continue accepting this sentinel.

### Button and input mapping

- Display-key positions `0..9` map to native positions:
  `[10, 11, 12, 13, 14, 5, 6, 7, 8, 9]`.
- Input button codes `0x01..=0x0a` map to button positions `0..9`.
- Encoder rotation codes:
  - encoder 0: `0xa0` / `0xa1`
  - encoder 1: `0x50` / `0x51`
  - encoder 2: `0x90` / `0x91`
  - encoder 3: `0x70` / `0x71`
- Press/touch codes are accepted in pairs:
  - encoder/zone 0: `0x37` or `0x40`
  - encoder/zone 1: `0x35` or `0x41`
  - encoder/zone 2: `0x33` or `0x42`
  - encoder/zone 3: `0x36` or `0x43`
- Swipe codes `0x38` and `0x39` are intentionally ignored.
- Unknown packets return `AjazzError::BadData`; the device loop logs them at debug level and continues.

Primary protocol reference:

- Mirabox StreamDock N4 SDK:
  <https://github.com/MiraboxSpace/StreamDock-Device-SDK/blob/31d887551de556bd0776bf4982233999d58e49d1/CPP-SDK/src/HotspotDevice/StreamDockN4/streamdockN4.cpp>

## HID discovery and device lifecycle (`native/src/device.rs`)

- AKP05E_552A uses HID usage page `0xffa0` and usage `0x0001`; interface `0` is the fallback where usage reads as `(0, 0)`.
- Filter the interface before connecting. The device can expose multiple HID interfaces.
- Device IDs are `sd-{serial}`. Never hard-code the observed serial number.
- `managed` prevents two connection tasks for one physical device; `connected` holds only initialised devices.
- Initialisation order: connect; clear images; apply brightness; flush; report `Connected`; insert into `connected`; start the input loop.
- The loop uses a 50 ms input timeout and sends keep-alive every 10 seconds. Keep this bounded read; do not add a busy loop.
- On read or keep-alive failure, remove the device and report `Disconnected`.
- Devices are scanned every 10 seconds unless "Disable devices" is on.
- All known `Event` variants are matched explicitly. Do not add an unreachable wildcard arm.

## App architecture (`native/src`)

- `main.rs`: single instance, Tokio runtime, GPUI app, tray, window lifecycle.
- `usage.rs` + `usage/limits.rs`: native Codex/Claude hook collectors and quota snapshots; Settings installs/removes owned CLI entries. The collector argument exits before UI, logging and hardware startup. Claude transcript reads are incremental; preserve unrelated hooks and restore the original status line on uninstall.
- `core.rs`: the state machine on Tokio. Owns device sessions, runs input through actions, renders, saves, and sends ordered `UiEvent` snapshots to the UI. Snapshots are sent while the sessions lock is held, so none arrives after `DeviceRemoved`.
- `actions.rs`: Multi Action / Toggle Action routing (100 ms steps for Multi Action; Toggle cycles children).
- `builtin/`: the former Starter Pack and Widgets plugins, compiled in. `builtin/openaction.rs` is a small in-process stand-in for the plugin SDK; action code reaches the core through `HostCommand`s.
- Action lifecycle (`will_appear` / `will_disappear` / `did_receive_settings`) comes from diffing visible instances by context after every change. Context strings are `device.profile.controller.position.index`; Profile Pagination reads the profile from the second field, so the format is behaviour.
- `forms.rs` + `inspector.rs`: native settings forms with the same setting keys the HTML property inspectors used.
- `store.rs`: JSON under `<config dir>/pixeldeck-native/` with atomic writes. Profile ids may contain `/` for folders and are validated against path escapes.
- `references.rs`: renaming/deleting a profile updates Switch Profile, Profile Pagination and application mappings.
- `apps.rs`: application profiles, polled every 250 ms.
- `startup.rs` + `panels.rs`: startup image editor (layers on the 810×470 logo canvas) and the settings/profiles panels.

## UI invariants

- Dark desktop workspace: toolbar on top, centred device preview with the selected action settings below it, and an always-visible action library on the right with device/profile selectors at its top. Action settings precede collapsible title/image controls.
- Preserve the real AKP05E_552A geometry; the five-key row and four-zone strip stay aligned.
- Device images (keys and touch zones) use the bundled Pixeloid Sans through `builtin::pixel`. Text at size 8 or smaller cannot be read on the real hardware, so anything the user must read uses size 9 or larger; drop the detail rather than shrinking it.
- Minimum window width: `max(columns, encoders) * 132 + 392`.
- The Keys/Dials tabs filter the library by the action's controllers.
- Dropping an action checks that it supports the slot's controller before replacing what is there. Moves are only allowed between slots of the same controller.
- The custom context menu is anchored at the click position and kept inside the window.
- The inspector entity is kept while the same instance is selected so inputs keep focus; snapshots only sync data into it.

## Development commands

```powershell
cargo run --manifest-path native/Cargo.toml
cargo fmt --check --manifest-path native/Cargo.toml
cargo clippy --all-targets --manifest-path native/Cargo.toml -- -D warnings
cargo test --manifest-path native/Cargo.toml
cargo test --manifest-path lib/ajazz-sdk/Cargo.toml
pwsh scripts/package-native.ps1        # release build + NSIS installer
```

Release builds need `fxc.exe` from the Windows SDK (`GPUI_FXC_PATH`); the package script finds it.
Do not run two copies of the app at once; the second one hands over to the first through the single-instance port.

## Validation expectations

Run fmt, clippy and both test suites for every change. The AKP05E_552A metadata test in `ajazz-sdk` must keep asserting:

- product name `Ajazz AKP05E_552A`;
- key layout `(2, 5)`;
- key image size `(126, 126)`;
- 4 touchscreen points;
- 4 encoders;
- boot logo size `(810, 470)`;
- LCD strip size `(800, 100)`.

Hardware acceptance is stronger than compilation. A successful session logs:

```text
Registered Ajazz AKP05E_552A as sd-<serial>
```

and does not repeatedly log keep-alive or reader failures afterwards. Logs are in `<config dir>/pixeldeck-native/logs/`.
