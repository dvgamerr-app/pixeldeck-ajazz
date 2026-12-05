# งานที่ควรทำต่อ (หลัง GPUI port)

สำรวจเมื่อ 2026-12-05 บน branch `feat/gpui-native`

สถานะตอนนี้: Phase 0–6 ใน [GPUI_PORT_PLAN.md](GPUI_PORT_PLAN.md) เสร็จครบ
`cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` (native 99 ผ่าน + audio hardware integration 1 ผ่านด้วย --ignored, ajazz-sdk 19 ผ่าน / async 20 ผ่าน) ผ่านทั้งหมด

## P0: ทำก่อน

| # | งาน | เหตุผล / ที่มา |
|---|---|---|
| 0.1 | Commit และเปิด PR ของ native port | เสร็จ: แยก commit ตามหัวข้อ และเปิด [PR #6](https://github.com/dvgamerr/pixeldeck-ajazz/pull/6) รวม native port กับ UX/performance |
| 0.2 | จัดการ worktree ค้าง | เสร็จ: worktree สะอาด ไม่มี diff หรือ commit ที่ยังไม่อยู่บน remote; ลบ worktree แล้วและคง branch ไว้ |
| 0.3 | ทดสอบ release workflow จริงหนึ่งครั้ง | `release.yml` ยังไม่เคยรันกับ native build ควร push tag ทดสอบ (เช่น `v0.1.0-rc`, ต้องแก้ pattern ของ tag ให้รับ pre-release ด้วย) เพื่อยืนยันว่า runner หา `fxc.exe` เจอ และ NSIS ติดตั้งได้ |

## P1: คุณภาพและความน่าเชื่อถือ

| # | งาน | รายละเอียด |
|---|---|---|
| 1.1 | Log ไม่ถูกเขียนทับ | เสร็จ: หมุนไฟล์ log เก็บย้อนหลัง 5 รอบ พร้อม regression test |
| 1.2 | "Disable devices" มีผลทันที | เสร็จ: ยกเลิกทั้ง connection ที่เปิดอยู่และกำลังเริ่ม; เปิดกลับแล้ว scan ทันที |
| 1.3 | ตั้งค่า Language ใช้ได้จริง | เสร็จ: ซ่อนตัวเลือก Language จนกว่าจะมีคำแปลที่ใช้งานได้ |
| 1.4 | ห้ามใช้ `.` ในชื่อ profile | เสร็จ: ตรวจชื่อเมื่อสร้าง/เปลี่ยนชื่อ เก็บชื่อที่พิมพ์ไว้เมื่อไม่ผ่าน และคงการอ่านรหัส plugin ที่มี '.' |
| 1.5 | CI: clippy ของ `ajazz-sdk` | เสร็จ: clippy SDK ทั้ง default และ async; จำกัด flush_batch ตาม feature ที่ใช้งาน |
| 1.6 | Release: รัน test ก่อน build | เสร็จ: release workflow รัน tests ทั้งแอปและ SDK ก่อน build |
| 1.7 | Version เดียวกันทุกที่ | เสร็จ: package script ปฏิเสธเวอร์ชันที่ต่างจาก Cargo.toml; Settings แสดง CARGO_PKG_VERSION |
| 1.8 | Code signing | README เตือนเรื่อง installer ที่ไม่ได้ sign ถ้ามี certificate (หรือใช้ Azure Trusted Signing) ควร sign ทั้ง `.exe` และ installer ใน release workflow |

## P2: ช่องว่างจากการ port (ดู "Deliberate differences" ใน native/PORTING.md)

| # | งาน | รายละเอียด |
|---|---|---|
| 2.1 | Title ตัวหนา/ตัวเอียง | เสร็จ: จำลอง bold/italic เฉพาะชั้นข้อความ พร้อมทดสอบภาพ |
| 2.2 | GIF แบบเคลื่อนไหว | ตอนนี้แสดงแค่เฟรมแรก ต้องมี timer ต่อ key และ cache เฟรมที่ encode แล้ว เพื่อไม่ให้ส่ง JPEG ถี่เกินไปจนรบกวน HID |
| 2.3 | ลากตำแหน่ง layer ใน startup image editor | เสร็จ: ลาก layer ที่เลือกบน preview ได้ พร้อม sliders; compose ภาพเต็มนอก UI thread |
| 2.4 | Toggle Action ที่มีลูกเกิน 2 ตัว | เสร็จ: แสดง icon/title ของ child ที่ active แทน state ของ parent |
| 2.5 | ทดสอบ UI อัตโนมัติ | เพิ่มแล้ว: GPUI TestAppContext ตรวจ controller ของ drop/move, การสร้าง context menu และ minimum width; ยังไม่ใช่ visual end-to-end test |
| 2.6 | Test ของ apply logo packet | เสร็จ: ทดสอบ STP commit packet ทั้ง v1/v2 ตามเส้นทาง set_logo_image ที่ใช้อยู่จริง |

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

## UX และ performance (2026-12-05)

| จุด | ผลที่เปลี่ยน | หลักฐาน |
|---|---|---|
| Refresh ปุ่มเดียว | วาดเฉพาะช่องที่เปลี่ยน ใช้ภาพ/texture เดิมของช่องอื่น | test ตรวจ Arc identity ของช่องที่ไม่เปลี่ยน |
| Render cache | cache ทั้งภาพที่ decode และภาพที่ย่อแล้ว | โหลดจำลอง 50 updates ใน debug: full refresh เดิม 19.26 s; หลัง cache full 1.10 s, single-slot 82 ms โดยประมาณ |
| USB output | worker ต่ออุปกรณ์ คิวเก็บภาพล่าสุดต่อช่อง ไม่ส่ง pixel ที่เหมือนเดิม; จำกัด 30 Hz | test ส่ง 100 updates แล้วคิวเหลือภาพล่าสุดของช่องเดิมและไม่ทิ้งช่องอื่น |
| JPEG/HID | cache encode 8 MiB / 64 รายการ, ใช้ report buffer ซ้ำ | SDK test ยืนยัน bytes และ orientation ตรงกับการ encode โดยตรง |
| Input | คิวแยกต่อช่อง ไม่ถือ session lock รอ action; ไม่เขียน profile เมื่อ state ไม่เปลี่ยน | test Multi Action ไม่ขวางปุ่มอื่น และไม่ทับ title/settings ที่แก้ระหว่างรอ |
| Run Command | อ่าน output พร้อมรอ child แบบ async | regression test output เกิน pipe buffer 64 KiB ไม่ค้าง |
| Sidebar | ค้นหา action, click/keyboard เพื่อเพิ่ม, inspector อยู่ด้านขวา | GPUI tests ผ่าน; ตรวจหน้าหลักและเปิด inspector ในหน้าต่างจริงแล้ว |
| Startup editor | ลาก layer, preview ที่ความละเอียดแสดงผล, full compose นอก UI thread; แสดงผลเมื่อ IO เสร็จ | compile/lint/tests; ทดสอบส่งภาพกับ AKP05E_552A จริง |

เวลา render เป็น microbenchmark ใน debug build ไม่ใช่ latency จากการกดปุ่มจริงถึงแอปปลายทาง ผลขึ้นกับโหลดเครื่องและข้อมูลใน profile

### ผลทดสอบ HID บน AKP05E_552A

| งาน | ก่อนแยก read/write handle | หลังแยก handle |
|---|---:|---:|
| encode/commit ภาพปุ่มเดียวที่ cache แล้ว เฉลี่ย 10 ครั้ง | 61.48 ms | 0.84 ms |
| encode/commit ภาพเริ่มต้น 14 ช่อง | 237.98 ms | 194.37 ms |

Reader ยังคง timeout 50 ms แต่ใช้ handle แยกบน Windows จึงไม่ถือ lock ขวาง writer; ไม่เพิ่ม unsafe Sync และคง BAT/JPEG/STP เดิม ตัวเลขนี้คือเวลา API/HID commit ไม่ใช่เวลา physical key → แอปปลายทาง

การตรวจ hardware ซ้ำรอบสุดท้ายส่งภาพครบ 14 ช่องใน 209.42 ms, cached single-slot เฉลี่ย 0.83 ms และจบด้วย exit 0 โดยไม่มี warning ระหว่าง cleanup รอบก่อนหน้านั้นหนึ่งรอบพบอุปกรณ์หลุด; ตัวตรวจจะคืน failure หาก reset/flush ตอน cleanup ไม่สำเร็จ

Runtime widget/Discord image/title/state updates ไม่เขียน profile ลง disk ทุกเฟรมแล้ว; การแก้ settings/appearance ใน inspector ยังคงบันทึกตามเดิม มี regression test แยกสองกรณีนี้

Reader/writer รันแยก Tokio task และ reader yield หลังแต่ละ bounded read เพื่อยกเลิกได้ทันที ตัว probe บนเครื่องจริงวัดจากเข้าคิวถึง commit 1.46 ms; direct API ที่ cache แล้วเฉลี่ย 0.84 ms

Audio integration test คง assertions เดิมและใช้ --ignored เพราะ hosted Windows runner ไม่มี default sound output (0x80070490); รันบนเครื่องจริงแยกต่างหากแล้วผ่าน
