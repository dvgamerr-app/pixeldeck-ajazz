# Porting notes: Tauri + Svelte to GPUI

The Tauri backend (`src-tauri/src`), the Svelte UI (`src/`) and the two plugin crates
(`plugins/*.sdPlugin`) became this one native crate. Decisions are in `docs/GPUI_PORT_PLAN.md`.

## API mapping

| Original | Native |
|---|---|
| `src-tauri/src/ajazz/{mod,prepare,events,images}.rs` | `device.rs` (`DeviceManager`, same init order, 50 ms read, 10 s keep-alive) |
| `AJAZZ_DEVICES`, `MANAGED_DEVICES` statics | `DeviceManager` fields `connected`, `managed` |
| `PROFILE_RENDERING_GATES` | `DeviceManager::paused` + `set_startup_image` / `resume_rendering` |
| `events/outbound/keypad.rs`, `encoder.rs` | `actions.rs` (`key_down`, `key_up`, `dial`) + `core::handle_input` |
| `events/inbound/states.rs` (`setTitle`, `setImage`) | `HostCommand::SetTitle` / `SetImage` in `core::handle_host_command` |
| `events/inbound/misc.rs` (`showAlert`, `showOk`, `switchProfile`, `deviceBrightness`) | `HostCommand::{ShowAlert, ShowOk, SwitchProfile, DeviceBrightness}` |
| Plugin `willAppear` / `willDisappear` / `didReceiveSettings` | `core::lifecycle_changes` diff over visible contexts |
| `store/*`, `store/profiles/*` | `store.rs` (fresh JSON layout under `pixeldeck-native/`) |
| `store/profiles/references.rs` + application-profile update | `references.rs` |
| `application_watcher.rs` | `apps.rs` + `core::watch_applications` |
| Tauri commands `create_instance`, `move_instance`, `remove_instance` | `Core::create_instance`, `move_instance`, `remove_instance`, `paste_instance` |
| `set_selected_profile`, `rename_profile`, `delete_profile` | `Core::select_profile`, `rename_profile`, `delete_profile`, `create_profile` |
| `set_settings`, `set_application_profiles` | `Core::save_settings`, `set_application_profiles` |
| `set_startup_image`, `save_startup_image_project` | `Core::set_startup_image`, `save_startup_project` |
| `src/lib/rendererHelper.ts` (`renderImage`, `resizeImage`) | `render.rs` (`Renderer::render`, `fit_square`) |
| `src/lib/startupImage.ts` | `startup.rs` (`fitted_size`, `compose`, `validate_file`) |
| `DeviceView.svelte`, `Key.svelte`, `KeyContextMenu.svelte`, `ActionList.svelte`, `DeviceSelector.svelte` | `ui.rs` (`Workspace`) |
| `InstanceEditor.svelte`, `ParentActionView.svelte`, plugin property inspector HTML | `inspector.rs` + `forms.rs` |
| `SettingsView.svelte`, `ProfileManager.svelte`, `ApplicationProfilesPopup.svelte`, `DeviceStartupImage.svelte` | `panels.rs` |
| Starter Pack plugin `main.rs` dispatch | `builtin/starterpack/mod.rs` (handlers copied unchanged) |
| Widgets plugin `main.rs` dispatch | `builtin/widgets/mod.rs` (handlers copied unchanged) |
| `openaction` SDK (`Instance`, `get_instance`, `open_url`) | `builtin/openaction.rs` |
| `tauri-plugin-single-instance`, tray, `tauri-plugin-autostart` | `desktop.rs` (localhost port, `tray-icon`, `auto-launch`) |
| Discord plugin `me.amankhanna.oadiscord` 0.5 ([source](https://github.com/OpenActionPlugins/discord)) | `builtin/discord/` (action code copied unchanged; `mod.rs` replaces `main.rs`) |
| Discord global settings (client id/secret/token) | `Store::global_settings` + the inspector's "Discord application" section |
| Discord property inspector lists (`send_to_property_inspector` / `send_to_plugin`) | `openaction::inspector_data` + `FieldKind::Lookup` |

## Test mapping

| Original tests | Native tests |
|---|---|
| Starter Pack `audio/tests.rs`, `system_monitor/tests.rs`, `profile_pagination.rs`, `live.rs` tests | Same files under `builtin/starterpack/`, unchanged |
| Widgets `fetch.rs`, `render.rs`, `runtime.rs` tests | Same files under `builtin/widgets/`, unchanged |
| `src-tauri` `references.rs` rename test | `references::tests::*` (contexts no longer embed the profile, so the image-path part has no equivalent) |
| `unit/rendererHelper.unit.pw.ts` | `render::tests::*` (data URLs, broken images, default icon, title colour, hidden title, press shrink, colours, `fit_square`) |
| `unit/startupImage.unit.pw.ts` | `startup::tests::*` (cover fit, layering, offsets, rotation, file checks) |
| `unit/applicationProfiles.unit.pw.ts` + application watcher | `apps::tests::*` |
| `unit/profileFolders.unit.pw.ts` | `store::tests::profiles_in_folders_are_listed_with_slashes`, `profile_ids_cannot_escape_the_device_directory` |
| `unit/settings.unit.pw.ts`, settings store | `store::tests::settings_round_trip`, `missing_settings_fall_back_to_defaults` |
| Keypad Multi/Toggle behaviour (no original unit test) | `actions::tests::*` |
| `SettingsView.svelte` brightness listener | `core::tests::brightness_events_set_increase_decrease_and_clamp` |
| Plugin lifecycle (no original unit test) | `core::tests::lifecycle_*`, `visible_instances_*`, `switching_profile_moves_every_context` |
| Playwright e2e suites (UI in a browser) | No equivalent: GPUI has no DOM test driver. UI behaviour is checked by hand on hardware. |
| `ajazz-sdk` tests | Unchanged in `lib/ajazz-sdk` |
| Discord plugin (no tests) | none |

## Deliberate differences

- No webview and no plugin system: third-party OpenDeck/Stream Deck plugins cannot be installed. The bundled actions are compiled in.
- Property inspectors are native forms with the same setting keys. Profile Pagination pages are ordered by click order instead of arrow buttons.
- Settings and profiles live in a fresh location and format; old OpenDeck/Tauri data is not migrated.
- Settings dropped with the plugin system: update check, statistics, separate Wine prefix, developer mode.
- The startup image editor supports dragging the selected layer on its preview and precise sliders. Preview composition uses the display resolution; full-resolution composition runs off the UI thread when writing.
- The window is closed (not hidden) when running in the background; the tray reopens it.
- Animated GIFs render their first frame only.
- Title text uses Pixeloid Sans for every font family; bold and italic are synthesized.
- The PowerShell widget looks for `scripts/` next to the app executable instead of inside the plugin folder.
- Applications whose name starts with `pixeldeck` are not offered for application profiles (the original skipped `opendeck`).
- "Disable devices" cancels active connections and pending initialization immediately. Shutdown waits for readers and writers before resetting the device.

- Microsoft Teams integration has been removed. Its action IDs remain readable for existing profiles, but are absent from the action library and have no handlers. Saved profiles and pairing data are left in place.
- Discord: the inspector lists servers, channels, users, devices and sounds the action sends, as chips; client id/secret are saved with a Connect button instead of on every keystroke.

## Preserved quirks

- Context strings are `device.profile.controller.position.index`, so a profile name containing `.` confuses Profile Pagination, as before.
- A Toggle Action displays the active child's icon and title, including when it contains more than two children.
- `setImage`/`setTitle` without a state change every state, and an empty image resets to the default, as before.
- Runtime widget images/titles/states no longer trigger a profile write on every frame. Inspector edits, state changes from input, and profile switching still persist the profile.

## Verification

Run on Windows 11 with an Ajazz AKP05E_552A attached:

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`: clean.
- `cargo test` (native): 99 passed; one audio hardware integration test passed explicitly with `--ignored`. `cargo test` (`lib/ajazz-sdk`): 19 passed; with `--features async`: 20 passed.
- `cargo run` and the release build both log `Registered Ajazz AKP05E_552A as sd-<serial>` with no reader or keep-alive failures.
- `scripts/package-native.ps1` builds `PixelDeck-<version>-setup.exe`.
- Physical key-press latency still needs a user interaction check; automated timing covers rendering and actual HID image commits.

## Responsiveness and editing

- Hardware inputs use bounded per-slot queues, preserving each slot's order while slow actions on another slot wait. Session generations reject stale events after reconnection.
- Rendering reuses unchanged slot images and cached resized assets; GPUI reuses their existing textures. USB output keeps only the latest pending image per slot, skips unchanged pixels, and caps frame submission at 30 Hz. The driver retains its per-image BAT/JPEG/STP transaction order.
- JPEG encoding uses an 8 MiB / 64-entry cache. HID report buffers are reused within each image upload.
- The right sidebar switches between searchable actions and the selected action's inspector. Actions can be added with a click or keyboard, and replaced/deleted actions can be restored. Profiles require confirmation before deletion; validation preserves the typed name.
- Logs retain five previous sessions. Native and driver tests run before installer builds; the package script rejects a version that differs from the manifest.

On Windows the async driver opens independent input/output handles, each protected by its own mutex. The input handle does not resend initialization. This avoids holding the output mutex during the 50 ms input read, without adding `Sync` to the mutable hidapi backend. The [hidapi Windows backend](https://docs.rs/crate/hidapi/2.6.7/source/etc/hidapi/windows/hid.c) opens handles with shared read/write access. On the AKP05E_552A, ten cached single-slot writes averaged 0.84 ms after this change, versus 61.48 ms with the shared mutex.

Final repeated hardware check: 14 slots in 209.42 ms, cached single-slot writes averaged 0.83 ms, exit 0 with clean shutdown. One earlier run lost the device during cleanup; hardware-check now propagates reset/flush failures instead of reporting success. Main/inspector screenshots were captured from the running GPUI window at the minimum size; browser/DOM audits do not apply to this native app.

Input/output loops run as independent Tokio tasks. The input task yields after each bounded read so cancellation can complete promptly. A real hardware queue probe measured 1.46 ms from enqueue to commit; the API-only cached write averaged 0.84 ms.
