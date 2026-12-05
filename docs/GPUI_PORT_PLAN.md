# GPUI native port plan

Status legend: [ ] todo, [~] in progress, [x] done

Goal: replace the Tauri + Svelte app with a native Rust app built on GPUI that drives the
Ajazz AKP05E_552A the same way. The Tauri app in `src-tauri/` stays buildable until the
native app reaches parity; then it is removed.

## Decisions (agreed 2026-12-05)

| Topic | Decision |
|---|---|
| UI toolkit | `gpui` 0.2.2 + `gpui-component` 0.5.1 (0.12 needs the nightly `gpui-pre` fork) |
| Webview | None. No WebView2/wry anywhere. |
| Plugin system | Off. No plugin processes, WebSocket server, HTTP server, plugin store or installs. |
| Actions | Built in and native: Multi Action, Toggle Action, the 5 Starter Pack actions and the 7 Widgets actions. Their settings forms are GPUI views instead of HTML property inspectors. |
| Platform | Windows first (hardware available). macOS/Linux later. |
| Data | Fresh format and path (`<config dir>/pixeldeck-native/`). No migration from the Tauri app. |
| Layout | New crate `native/`, built next to `src-tauri/` until parity; the driver now lives in `lib/ajazz-sdk`. |

## What must behave the same

Device (from CLAUDE.md, unchanged rules):
- HID discovery, `sd-{serial}` ids, `MANAGED_DEVICES` / connected-device maps.
- Init order: connect, clear images, brightness, flush, register, insert, start loop.
- 50 ms bounded read, keep-alive every 10 s, remove + deregister on failure.
- Key/encoder/touch mapping and image formats live in `ajazz-sdk`; the app does not re-map.
- Rendering pause while a startup image is written.

App:
- Toolbar, centred device canvas (2x5 keys, one continuous touch strip with 4 zones, 4 knobs),
  action library on the right with Keys/Dials filter, device/profile selectors on top.
- Drag action onto slot (controller must match), move between slots of the same controller,
  right-click menu (edit, copy/paste, delete), clamp menu to the window.
- Profiles: create, rename, delete, select per device; folders; switch by application
  (application profiles); profile pagination.
- Key rendering: state image, title text (colour, size, alignment, underline, show),
  pressed shrink, alert/ok overlays; push JPEG to the device.
- Settings: language, brightness, dark theme, run in background (tray), autolaunch,
  disable devices, open config/log directory, restart.
- Startup image editor: layers, mask, write to device.
- Single instance, tray icon, logging to file.

Dropped with the plugin system: plugin manager, plugin store/install, developer mode,
Wine separation, deep links, property inspector iframes, localisation of plugin manifests,
update check against plugin releases, Aptabase statistics.

## Architecture

GPUI owns the main thread. A Tokio runtime runs devices and actions; `core.rs` talks to the UI
through one ordered channel of `UiEvent`s. The module list is in `CLAUDE.md` ("App architecture")
and the file-by-file mapping from the old app is in `native/PORTING.md`.

## Phases

## Phase 0 - Spike  [x]
- [x] 0.1 Branch `feat/gpui-native` from `main`
- [x] 0.2 Confirm gpui 0.2.2 + gpui-component 0.5.1 build and open a window on Windows

## Phase 1 - Core without UI  [x]
- [x] 1.1 `model.rs` + `store.rs` (settings, profiles, folders, atomic writes) with unit tests
- [x] 1.2 `device.rs` port: discovery, init order, loop, image push, brightness, startup image
- [x] 1.3 `actions.rs` input routing; Multi Action and Toggle Action (`core.rs` ties it together)
- [x] 1.4 `render.rs`: compose key and touch-zone images (port of rendererHelper.ts)

## Phase 2 - Main window  [x]
- [x] 2.1 Workspace layout: toolbar, device canvas, sidebar
- [x] 2.2 AKP05E_552A canvas: 2x5 keys, continuous strip with 4 zones, 4 knobs
- [x] 2.3 Action library with Keys/Dials filter, drag and drop (controller checked first), same-controller move, context menu (Edit, Copy, Paste, Delete), children added to Multi/Toggle by drag
- [x] 2.4 Device + profile selectors; snapshots are sent under the session lock so none arrives after a disconnect

## Phase 3 - Built-in actions  [x]
- [x] 3.1 Starter Pack actions (7, incl. System Monitor and Volume from the Windows manifest) + native settings forms
- [x] 3.2 Widgets actions (7) + native settings forms with the inspector defaults
- [x] 3.3 Profile Pagination, Switch Profile, Device Brightness, ok/alert overlays and the action lifecycle

## Phase 4 - Secondary screens  [x]
- [x] 4.1 Settings panel (language, brightness, theme, background, autolaunch, disable devices, folders, restart)
- [x] 4.2 Profile manager with folders, application profiles, and reference updates on rename/delete
- [x] 4.3 Startup image editor (layers, zoom/offset/rotation, AKP05E mask preview, save, write to device)

## Phase 5 - Desktop integration  [x]
- [x] 5.1 Single instance (localhost port), tray (Show/Quit), run in background, launch at login
- [x] 5.2 Windows installer: `scripts/package-native.ps1` builds `PixelDeck-<version>-setup.exe` with NSIS
- [x] 5.3 Hardware acceptance on AKP05E_552A (2026-12-05): registration logged with debug and release builds; `--hardware-check` uploaded and flushed images to all 10 keys and 4 zones without errors; a live session received ButtonDown/ButtonUp from all 10 keys, EncoderDown/Up from all 4 zones/knobs and EncoderTwist from all 4 knobs (both directions confirmed by the user), with no warnings or errors in the log. The user confirmed by eye that the test images K1-K10 and Z1-Z4 appear on the device.

## Phase 6 - Remove Tauri  [x]
- [x] 6.1 Deleted `src-tauri/`; the driver moved to `lib/ajazz-sdk`
- [x] 6.2 Deleted the Svelte frontend, Bun tooling, Playwright suites, plugin crates, Dockerfile and old scripts/docs
- [x] 6.3 CI: `.github/workflows/native.yml` (fmt, clippy, tests on Windows) and a release workflow that uploads the installer

## Known gaps

See `native/PORTING.md` ("Deliberate differences" and "Preserved quirks").
