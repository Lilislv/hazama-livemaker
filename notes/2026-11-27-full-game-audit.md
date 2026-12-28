# Full-Game Static & Runtime Audit (`hazama-livemaker` v0.5.7)

> **Spoiler-free technical log**: This document records only opaque script IDs (`0000XXXX.lsb`), counts, binary/opcode/function specifications, engine changes, and verification results. No story text, plot details, arc/chapter/ending titles, or spoiler-bearing asset names are included.

## 1. Whole-Archive Static Coverage

Full static scan of the original LiveMaker 3 archive (`4gatsu_8ka_Ver2.0.0.4`, VFF v102):

| Asset / Layer | Total | Parsed / Decoded OK | Errors | Notes |
|---|---:|---:|---:|---|
| `.lsb` scripts (LSB 117) | 542 | **542** (100%) | 0 | 51,496 commands across 54 distinct opcodes; 18/18 LiveParser operators |
| TpWord 105 text blocks | 1,138 | **1,138** (100%) | 0 | All 26/26 TpWord events handled |
| `.gal` images (Gale105/106/107 & GaleX200) | 7,052 | **7,052** (100%) | 0 | Down from 63 errors before fixes |
| `.lcm` LiveCinema animations | 748 | 680+ | ~24 non-fatal | Record kind `1` (text clips) added; remaining edge-case/legacy `.lcm` records fail softly without aborting scripts |

---

## 2. Engine Fixes & Additions Implemented

### 2.1 Image Decoder ([src/gal.rs](file:///d:/ns2/livemaker/src/gal.rs))
Eliminated all **63 / 7,052** `.gal` decode failures (now **7,052 / 7,052 = 100.00%**):
- **Uncompressed alpha (`CompType="1"`)** (6 fixes): skipped `inflate()` on alpha channel when `compression == 1` (previously always called zlib inflate, causing `corrupt deflate stream`).
- **Legacy `Gale105` + 8-bit indexed + multi-frame** (20 fixes): accepted `Gale105` header alongside `Gale106`/`Gale107`, parsed 256-entry BGRA `RGBQUAD` palettes for 8-bit legacy stills, and allowed multi-frame legacy `.gal` files (`frame_count >= 1`, decoding frame 0).
- **Large scrolling images** (7 fixes): raised `GaleX` / legacy dimension bound from `4096` to `8192` with a `33,554,432`-pixel cap (supports tall scrolling reference sheets up to 5569 px / 4939 px).
- **GaleX multi-frame & multi-layer** (28 fixes): allowed `frame_count >= 1` and `first_frame_layers >= 1`, decoding frame 0 / layer 0.
- **JPEG (`CompType="2"`) for 8-bit & 24-bit** (2 fixes): added `PixelFormat::L8` alongside `RGB24` and lifted palette requirement for 8-bit JPEG stills.
- Derived `Clone, Debug` on `Bitmap` for in-memory snapshot cloning.

### 2.2 Archive Lookup ([src/archive.rs](file:///d:/ns2/livemaker/src/archive.rs))
- Made VFF path lookup ASCII-case-insensitive (`to_ascii_lowercase()` on index keys and queries), matching Windows/LiveMaker behavior and fixing mixed-case references (e.g. uppercase directory names referencing lowercase archive paths).

### 2.3 LiveCinema ([src/cinema.rs](file:///d:/ns2/livemaker/src/cinema.rs))
- Added parsing of **record kind `1` (text/caption clips)** in `LiveCinema112` and `LiveCinema113` (`prefix = 163 + version_offset`, Pascal text, 1-byte style flag, Pascal font name, 14-byte typography tail; contributes to `duration`).
- Fixed `Cinema::frame()` vs `Cinema::sample_frame()`: non-looping `frame()` now clamps to `duration.saturating_sub(1)` (`COUNT - 1`), preventing infinite polling loops of the form `Wait GetProp(..., 44) != GetProp(..., 45) - 1` (e.g. `000015E3.lsb:1859`), while `sample_frame()` still reaches `duration` so final-frame interpolation (`t = 1.0`) remains exact.
- Derived `Clone, Debug` on `Cinema` and its internal clip/cue structures.

### 2.4 Database ([src/database.rs](file:///d:/ns2/livemaker/src/database.rs))
- Added `Database::extract(dest, field, value)` for LiveParser function `0x74` (`DBExtract`), used when filtering tables for later-arc screens (e.g. `000015E3.lsb:1836`).
- Derived `Clone` on `Database` and `Table`.

### 2.5 Scene Tree & Renderer ([src/scene.rs](file:///d:/ns2/livemaker/src/scene.rs), [src/menu.rs](file:///d:/ns2/livemaker/src/menu.rs), [src/preview.rs](file:///d:/ns2/livemaker/src/preview.rs))
- Added `Kind::Button` and property constant `ON_EVENT = 0x22`: `Button` controls wire their click handler via `0x22` when `ON_CLICK` (`0x26`) is empty (fixes modal input dialog OK/Cancel buttons in `文字列入力.lsb`).
- Fixed `Layer::accepts_click` bitmask from `IGNORE_MOUSE == 0` to `(IGNORE_MOUSE & 1) == 0`: LiveMaker uses bit 0 (`1`) for left-click/mouse ignore and bit 2 (`4`) for right-click ignore only.
- Added rendering support for `Kind::Button` in [src/preview.rs](file:///d:/ns2/livemaker/src/preview.rs) (bitmap, fallback frame/outline, and caption text).
- Derived `Clone` on `Scene`, `Component`, `Menu`, `MenuItem`, `History`, `Motion`, `Dissolve`, `Shake`.

### 2.6 Virtual Machine ([src/vm.rs](file:///d:/ns2/livemaker/src/vm.rs))
- **All 54 / 54 archive opcodes handled**: implemented `DoEvent`, `CallHist`, `Timer`, `TileNew`, `Button`, `EditNew`, `ScrollbarNew`, `MapImgNew`, `CGCaption`, plus full in-memory **`GameSave` / `GameLoad`** (fixing `GameSave`'s 4th argument as caption expression rather than boolean condition, and snapshotting/restoring `variables`, `database`, `scene`, `sounds`, and resume target).
- **Per-frame `TextPlayback` ownership (`Position::text`)**: moved active TpWord playback from a flat `Vm` field into `Position` (using `Arc<[Token]>` + cursor). Dispatching a UI event handler mid-dialogue (e.g. Suspend/Save, Options, Reference, Encyclopedia, Glossary) now executes the handler immediately instead of prematurely advancing the paused scenario text, and restores the exact paused text state when the handler returns.
- **Public component text setter**: added `Vm::set_component_text(&mut self, name, text)` to allow feeding text into `EditNew` inputs (e.g. player-name dialog).
- **All 26 / 26 TpWord events handled**: added `"LOCK"` and `"UNLOCK"` no-op handlers.
- **LiveParser functions implemented**:
  - `0x0c` (`JInsert`)
  - `0x2d` (`ArcTan2`), `0x2e` (`Hypot`)
  - `0x47` (`FileExists`, checking both in-memory captured files and archive)
  - `0x74` (`DBExtract`)
  - `0x88` (`Eval`, supporting dynamic assignments and `GetProp("prefix"++var, prop)` forms used by `文字列入力.lsb`)
  - `0x89` (`CaptureScreen`) and `0x97` (`SaveImage`) recorded in in-memory virtual files
  - `0x9b` (`PushVar`) and `0x9c` (`PopVar`) variable stack frames
- **Built-in read-only `@`-variables (case-insensitive)**: `@pi`, `@year`, `@month`, `@day`, `@hour`, `@min`, `@sec` (UTC calendar conversion), `@soundon`, `@fullscr`, `@cgdither`, `@displaymodecount`, `@displaymodeindex`, `@historycount`, `@historymaxcount`, `@midiport`, `@midiports`, `@fonts`, `@activecompo`, `@title`, `@wheelup`, `@wheeldown`, `@keyrepeat`, `@stackcount`.
- **Script edge-case compatibility**:
  - Coerced integer component names to strings (`format_value`) in component creation, `GetProp`, `SetProp`, `ObjDel`, `MenuClose`, `PropMotion`, `TextClr`, and `Exists` (`0x13`) (fixes `0000001E.lsb:3965, 4922`).
  - Treated `ObjDel ()` with an empty expression as a no-op (fixes `00001E29.lsb:104`).
  - Treated orphaned `Elseif` (without a matching `If` at the same indent, e.g. `00001FBE.lsb:235`) as a fresh conditional and orphaned `Else` as skipped (fixes 7 scenario scripts).
  - Reset `loop_turns = 0` on `capture_at`, `Event::Page`, `Event::TextDelay`, and non-polling `Event::Wait`, preventing false `SPIN_LIMIT` parking during long sequential DB scans (e.g. `000019DD.lsb:238`).

---

## 3. Full-Game Dynamic Playthrough Results

Executed automated headless runner (`full-game-runner`, `--release`, 8 threads) across the entire archive (without modifying the game's on-disk `save.dat`):

| Pass | Scope | Result | Metrics |
|---|---|---:|---|
| `all-scripts` | Every scenario `.lsb` containing `TextIns` (plus alternative choice branches up to depth 3) | **423 / 423 PASS (0 failed)** | 471 branch runs, **52,210 text pages**, 66.9 s |
| `fresh-campaign` | Boot from zero save (`None`), complete prologue + input dialog (`EditNew` + `Button`), unlock next chapter on Navigator | **PASS (0 failed)** | 122 pages, returns cleanly to `0000001C.lsb` with next node unlocked |
| `all-ui` | Reference (all 7 filters + Help), System Options (`00001923.lsb`, 23 buttons), Suspend/Load (`0000227A.lsb`, 4 slots + close), Documents (`00002496.lsb`), Encyclopedia (all 4 categories, 26 entries + all 8 Help items), Chat (2 pages, 19 topics) | **PASS (0 failed)** | 3.9 s |
| `all-unlocked` | Synthetic in-memory `Status103` overlay + Glossary link popup (`00001FE4.lsb` open/close) + Mid-dialogue Suspend `GameSave` -> `GameLoad` round-trip (`0000227A.lsb`) | **PASS (0 failed)** | `save_ok=true`, `load_ok=true`, `glossary_opened=true` |

---

## 4. Automated Test & Build Verification

- **Unit & integration tests** (`cargo test`): **34 / 34 passed** (19 lib tests + 1 bin test + 14 integration tests in [tests/probe.rs](file:///d:/ns2/livemaker/tests/probe.rs)), including new tests for:
  - Case-insensitive VFF lookup ([src/archive.rs](file:///d:/ns2/livemaker/src/archive.rs))
  - `Database::extract` ([src/database.rs](file:///d:/ns2/livemaker/src/database.rs))
  - `GaleX` uncompressed `CompType="1"` alpha & legacy `Gale105` 8-bit palette ([src/gal.rs](file:///d:/ns2/livemaker/src/gal.rs))
  - `LiveCinema` record kind `1` text clips ([src/cinema.rs](file:///d:/ns2/livemaker/src/cinema.rs))
  - `GameSave` + `GameLoad`, TpWord `LOCK`/`UNLOCK`, and mid-dialogue `dispatch()` preserving caller `TextPlayback` ([tests/probe.rs](file:///d:/ns2/livemaker/tests/probe.rs))
  - `Button` (`ON_EVENT` `0x22`, `IGNORE_MOUSE=4`), `EditNew` + `set_component_text`, `Eval` (`0x88`), `ObjDel ()`, orphaned `Elseif`/`Else`, integer component names, `JInsert`/`Hypot`/`CaptureScreen`/`FileExists`/`PushVar`/`PopVar`, and `@pi`/`@year` ([tests/probe.rs](file:///d:/ns2/livemaker/tests/probe.rs))
- **Clippy**: `cargo clippy --all-targets -- -D warnings` — **0 warnings**.
- **Android cross-check**: `cargo check --lib --target aarch64-linux-android` — **OK** (`#![forbid(unsafe_code)]` preserved).
- **Core audit suites & release binary**: rebuilt `hazama-livemaker.exe` (`--release`), updated [dist/0.5.7/windows-x64/hazama-livemaker.exe](file:///d:/ns2/livemaker/dist/0.5.7/windows-x64/hazama-livemaker.exe), and verified CLI smoke checks (`title-start`, `title-navigator`, `title-play`).
