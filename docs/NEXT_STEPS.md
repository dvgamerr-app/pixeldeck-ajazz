# งานที่ควรทำต่อ (หลัง GPUI port)

สำรวจเมื่อ 2026-12-05 บน branch `feat/gpui-native`

สถานะตอนนี้: Phase 0–6 ใน [GPUI_PORT_PLAN.md](GPUI_PORT_PLAN.md) เสร็จครบ
`cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` (native 91 ผ่าน, ajazz-sdk 18 ผ่าน) ผ่านทั้งหมด

## P0: ทำก่อน

| # | งาน | เหตุผล / ที่มา |
|---|---|---|
| 0.1 | Commit และเปิด PR ของ native port | `native/`, `lib/`, `Cargo.toml`, `Cargo.lock`, `docs/GPUI_PORT_PLAN.md`, `scripts/package-native.ps1`, `.github/workflows/native.yml` ยังเป็น untracked และไฟล์ Tauri/Svelte ที่ลบไปยังไม่ได้ commit งานทั้งหมดจึงยังอยู่แค่ใน working tree ควรแยกเป็น stack 2–3 PR เช่น (1) เพิ่ม `lib/ajazz-sdk` + `native/` (2) ลบ Tauri/Svelte/Bun/Playwright/plugins (3) CI, release, README, CLAUDE.md |
| 0.2 | จัดการ worktree ค้าง | `git worktree list` มี `E:/.codex-pr-quality-rollout/worktrees/dvgamerr--pixeldeck-ajazz` บน branch `ci/central-quality-4` ควรเช็คว่า branch นั้น push/merge แล้วหรือยัง จากนั้นค่อย `git worktree remove` + `git worktree prune` |
| 0.3 | ทดสอบ release workflow จริงหนึ่งครั้ง | `release.yml` ยังไม่เคยรันกับ native build ควร push tag ทดสอบ (เช่น `v0.1.0-rc`, ต้องแก้ pattern ของ tag ให้รับ pre-release ด้วย) เพื่อยืนยันว่า runner หา `fxc.exe` เจอ และ NSIS ติดตั้งได้ |

## P1: คุณภาพและความน่าเชื่อถือ

| # | งาน | รายละเอียด |
|---|---|---|
| 1.1 | Log ไม่ถูกเขียนทับ | `main.rs` ใช้ `File::create("pixeldeck-native.log")` ทุกครั้งที่เปิดแอป log ของรอบที่ crash จะหายเมื่อเปิดใหม่ ควรเก็บไฟล์เก่าไว้ 3–5 ไฟล์ (rename เป็น `.1`, `.2`, … ก่อนสร้างไฟล์ใหม่) |
| 1.2 | "Disable devices" มีผลทันที | ตอนนี้มีผลเฉพาะการเชื่อมต่อใหม่ (ระบุใน PORTING.md) เมื่อเปิดสวิตช์ควรตัดการเชื่อมต่อเครื่องที่ต่ออยู่ด้วย (`DeviceManager` ปิด loop แล้วส่ง `Disconnected`) |
| 1.3 | ตั้งค่า Language ใช้ได้จริง | `panels.rs` มีให้เลือกแค่ English ทางเลือกคือเพิ่มภาษาไทย (ตาราง string แบบง่าย) หรือซ่อนตัวเลือกนี้ไปก่อน |
| 1.4 | ห้ามใช้ `.` ในชื่อ profile | context string คือ `device.profile.controller.position.index` ชื่อ profile ที่มี `.` ทำให้ Profile Pagination อ่าน profile ผิด (Preserved quirk) เพิ่มเงื่อนไขใน `validate_segment` ของ `store.rs` แล้วแสดงข้อความ error ใน UI |
| 1.5 | CI: clippy ของ `ajazz-sdk` | `native.yml` ตรวจ fmt ของ sdk แล้ว แต่ยังไม่ได้รัน clippy ของ sdk |
| 1.6 | Release: รัน test ก่อน build | `release.yml` build installer ทันทีโดยไม่รัน test ควรเรียกใช้ job `check` ซ้ำ หรือเพิ่ม step `cargo test` |
| 1.7 | Version เดียวกันทุกที่ | `native/Cargo.toml` เป็น `0.1.0` ส่วน installer ใช้ค่าจาก tag ควรให้ `package-native.ps1` ตรวจว่า tag ตรงกับ `Cargo.toml` หรือเขียนค่าเข้าไปให้ตรงกัน และแสดงเวอร์ชันในหน้า Settings |
| 1.8 | Code signing | README เตือนเรื่อง installer ที่ไม่ได้ sign ถ้ามี certificate (หรือใช้ Azure Trusted Signing) ควร sign ทั้ง `.exe` และ installer ใน release workflow |

## P2: ช่องว่างจากการ port (ดู "Deliberate differences" ใน native/PORTING.md)

| # | งาน | รายละเอียด |
|---|---|---|
| 2.1 | Title ตัวหนา/ตัวเอียง | ตอนนี้เก็บค่าไว้แต่ไม่ได้วาด ต้องเพิ่ม font Pixeloid Sans แบบ Bold (ถ้ามี) หรือจำลองด้วย stroke/shear ใน `render.rs` |
| 2.2 | GIF แบบเคลื่อนไหว | ตอนนี้แสดงแค่เฟรมแรก ต้องมี timer ต่อ key และ cache เฟรมที่ encode แล้ว เพื่อไม่ให้ส่ง JPEG ถี่เกินไปจนรบกวน HID |
| 2.3 | ลากตำแหน่ง layer ใน startup image editor | ตอนนี้ใช้ slider อย่างเดียว ควรลากบน preview ได้ด้วย |
| 2.4 | Toggle Action ที่มีลูกเกิน 2 ตัว | key ไม่แสดงรูป state (Preserved quirk) ควรแสดงรูปของลูกตัวที่ active แทน |
| 2.5 | ทดสอบ UI อัตโนมัติ | ไม่มี UI test แทน Playwright เดิม ควรเพิ่ม test ของ `Workspace` ด้วย `gpui::TestAppContext` อย่างน้อยกรณี drop (controller ต้องตรง), move, context menu และ minimum width |
| 2.6 | Test ของ apply logo packet | `lib/ajazz-sdk/src/protocol/request.rs:316` มี `TODO: Add test for apply logo image packet` |

## P3: ระยะยาว

| # | งาน | รายละเอียด |
|---|---|---|
| 3.1 | ทดสอบรุ่นอื่นกับฮาร์ดแวร์จริง | README ระบุว่ารองรับ AKP153/AKP815/AKP03 ด้วย แต่ทดสอบกับฮาร์ดแวร์จริงแล้วเพียง AKP05E_552A ถ้ายังไม่มีเครื่อง ควรเขียนใน README ว่ายังไม่ได้ทดสอบ |
| 3.2 | Dependency ที่จะใช้ไม่ได้ใน Rust เวอร์ชันหน้า | `proc-macro-error2` (มาจาก `gpui` → `stacksafe`) มี future-incompat warning รอ gpui ออกเวอร์ชันใหม่แล้วค่อยอัปเดต |
| 3.3 | อัปเกรด gpui-component | ตอนนี้ใช้ 0.5.1 เพราะ 0.12 ต้องใช้ fork `gpui-pre` (nightly) ควรกลับมาดูอีกครั้งเมื่อ gpui บน crates.io ตามทัน |
| 3.4 | macOS / Linux | `desktop.rs` (tray, autolaunch, single instance), `apps.rs` (active window) เขียนสำหรับ Windows เป็นหลัก ต้องมี udev rule สำหรับ HID บน Linux |
| 3.5 | ตรวจหาอัปเดต | การตรวจอัปเดตถูกตัดไปพร้อมระบบ plugin อาจเพิ่มการตรวจ GitHub Releases แบบเรียบง่ายในหน้า Settings |

## ลำดับที่แนะนำ

1. P0 ทั้งหมด (commit/PR ให้งานปลอดภัยก่อน)
2. 1.1, 1.4, 1.5, 1.6 (งานเล็ก ได้ผลมาก)
3. 1.2, 1.3, 1.7 แล้วตามด้วย P2 ตามความต้องการใช้งาน
