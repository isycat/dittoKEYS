# Keyboard firmware + configurator: project spec

Terse on purpose; every line is a requirement unless marked otherwise.

- **DECIDED**: finalized design decision.
- **OPEN**: not decided. Pick what fits, say why, and keep it swappable. Do not treat examples as choices.

Use the reference Drop CTRL v1 firmware as the authority for the existing layout. Section 6 records the verified firmware defaults. Live VIA overrides take precedence where known. Use the QMK fork `isycat/qmk_firmware` to interpret behaviour. The Rust mockup sketches crate structure. The ditto design standard and its dittoKEYS screens (`isycat/dittoUX-standards`: `standard/01-components.md`, then `standard/tokens/tokens.json` and `screens/dittokeys.md`) define the desktop and web UI. The component page wins over a screen. The [first mockup](../configurator-mockup/index.html) stays as a record of the behaviour. Match the standard's layout, typography, spacing, visual states, responsive behavior and interactions. Every value shown in the design is sample data, including the selected key, layers, mappings, example text, colours, counts, connection and lock states. Derive defaults from the firmware and board, use verified device data when connected and keep offline previews clearly identified.

Work on `dev` until the maintainer changes branches. Use Conventional Commits. Keep requirements and design decisions in this specification.

---

## 1. Why

Replace QMK + VIA for the reference keyboards, and make a base anyone can publish boards on.

- QMK drops chips: `arm_atsam` (Drop CTRL) was removed in 0.27, so the CTRL is stuck on 0.26.11. Huge C codebase, hard to change.
- VIA: poor UX; needs hand-written JSON definition files; cannot map a key to a typed character; cannot support arbitrary keyboards or custom features without hacks. Vial has the same limits.
- The reference current setup needed generator scripts (`gen_layers.py`, `gen_via_definition.py`) and a hacked `VIA_EEPROM_MAGIC_DATE` so reflashing didn't wipe the keymap. Both must disappear by design.
- Before QMK, features lived in an AutoHotkey script: fake input, sticky-modifier bugs. Everything must be real HID from the keyboard.

## 2. Hard rules (DECIDED)

1. **Rust everywhere**: firmware, app, tooling. (Kotlin was considered for authoring; rejected in favour of one language.)
2. **YAML for all human-edited config.** Every YAML document ends with `...`. Never JSON for humans (generated JSON for VIA is fine, never hand-edited).
3. **No generator scripts, ever.** The board definition is the single source. Proc macros / `build.rs` inside the crates are fine; a script the user has to run is not.
4. **Firmware describes itself** to the app (layout, layers, features, settings, custom keys). No definition file to load in the native path.
5. **Stock Cargo and rustc only.** Never fork either.
6. **Plain, self-explanatory names.** No invented jargon or brand-like crate names. Crate names say what they are (`samd51j18a`, `is31fl3733-leds`). A crate that depends on a dittoKEYS library says so with `dittokeys-` in front (`dittokeys-core`, `dittokeys-drop-ctrl-v1`). General-purpose crates don't.
7. **Decentralized.** A core crate on crates.io; anyone publishes their own board crate. No central repo listing every board. A release publishes only the crates of this repository that changed.
8. **Works on a stock OS keyboard layout.** No custom OS layouts, no helper apps on the PC for keyboard behaviour.
9. **Everything configurable in the app**, not hard-coded, wherever feasible (custom keycodes and settings menus where needed).
10. **Users are non-technical**: no terminals, no manual installs, progress bars for long work, never require shorting pins.
11. Board support must be easy to write (an AI or a person should get a basic board working in minutes, mostly by writing YAML) and fast to build.
12. **Ultra-lean dependency chain; compile time optimized continuously.** Minimal crates. Every dependency justified in writing (prefer none, then small `no_std` ones, default features off). Avoid heavy proc macros, a `syn` in every crate, and generics/monomorphization bloat where a simpler form works. Keep build scripts small. Compile time (cold and incremental, per build path) is tracked in CI as a regression gate, and a regression fails the build. Specific tools OPEN.

## 3. Firmware architecture (DECIDED)

Dependency chain, bottom to top:

| Layer | Example | Role |
|---|---|---|
| Core | `dittokeys-core` | The engine. Keymap, layers, tap dance, tap/hold (mod-tap), remaps, macros, type-text, HID (incl. NKRO, consumer, raw HID), settings storage, LED effects, config protocol(s), `firmware!`/`board!` macros. Defines traits. Hardware-agnostic, `no_std`. |
| MCU support | `samd51j18a` | One crate per specific MCU. Wraps existing community HALs (e.g. `atsamd-hal`, `usb-device`, `usbd-hid`) onto core traits. **Chip-level fixes live here once**, e.g. raw HID replies are queued until the IN endpoint accepts them, never dropped (QMK's arm_atsam dropped VIA replies). Bootloader jump per bootloader via Cargo feature (`boot-massdrop`, `boot-uf2`, ...). Storage backend (SAMD51: SmartEEPROM, fallback page log in last 16 KiB; never rewrite fuses/user page from firmware). |
| Chip drivers | `is31fl3733-leds`, `usb2422` | Standalone, generic, on `embedded-hal` 1.x. Know nothing about any board. Optional `dittokeys-core` feature to implement core traits (e.g. a chain of LED drivers as `Leds`). Usable by any board. |
| Board | `dittokeys-drop-ctrl-v1` | Generic, publishable, nothing personal. A library, does not build firmware on its own. Files: `board.yaml`, `hardware_layout.yaml`, `keymap.yaml` (stock keymap), `features.yaml`, small Rust for hardware the core doesn't drive (CTRL: `src/power.rs`). Holds capabilities every owner wants (lighting zones with a real off; optional Caps/Scroll Lock LEDs, off by default; USB port/power settings). |
| Personal | `isycat` | The reference keymap (replaces stock), `features.yaml` layered on the board's, custom Rust behaviours (`src/game_mode.rs`). `publish = false`. **This crate builds the firmware** (one `firmware!` call in `main.rs`). |

The CTRL uses a cooperative main loop entered through `cortex-m-rt`. Poll USB, matrix, lighting, power and pending storage work in bounded steps. Advance time from the wrapping DWT cycle counter. Keep queued reports until the endpoint accepts them. This keeps scheduling visible and saves executor overhead, but any blocking peripheral operation can delay scanning. Measure worst-case latency with lighting and configuration traffic active.

Use the core's concrete `Keymap`, `Engine`, `Event` and `Report` types across boards. The board owns peripheral setup and physical wiring. The MCU owns the USB endpoint, nonvolatile storage and reset implementations. Keep personal policy and protocol dispatch in the personal crate. Introduce a hardware trait when a second implementation needs that boundary. The trait names in the mockup are illustrative.

Cargo features: `via` and/or `native` (protocols, both may coexist, passed down core → MCU crate). Default both on in the mockup.

**C drivers via FFI**: where a C driver exists and no Rust HAL does (e.g. Sonix SN32F29x for AK820 Pro, from SonixQMK/ChibiOS-Contrib), link the C through FFI first, then port to Rust module by module.

An independent board ships as a normal Cargo library with a versioned core dependency. Discover published crates through the crates.io keyword `dittokeys` or enter an exact package name. Also accept a Git URL with a resolved commit or a local crate directory. Local paths are for active development, Git supports unpublished revisions and crates.io provides versioned releases. A web user imports a local directory through a browser file picker. Record package, source and exact revision or version alongside the Cargo lockfile. Resolve the board's YAML from the selected package, show its source and require approval before running third-party build code. Never publish the personal crate or require a central list of boards.

## 4. Board definition (data)

Mostly YAML; Rust only for hardware the core can't describe. See `rust-mockup/drop-ctrl-v1/` for full samples.

- **`board.yaml`**: name, id, chip (→ MCU crate), bootloader, USB (vid, pid, release, manufacturer, product), matrix (strobe/read pins, settle time, debounce method + time), buses (I2C/SPI: peripheral, pins, speed, DMA), LEDs (driver crate, bus, chip addresses, map file, current cap, fps), `extras` (hardware handed to board Rust code: shift register bits, hub chip config, ADC channels, debug LED).
- **`hardware_layout.yaml`** defines each key's ID, matrix position `[row, col]`, position `at: [x, y]` and width `w` in key units (1 = 19.05 mm), LED wiring `[driver, CS, [SW r, g, b]]` and the underglow list. Optional `pixel: [x, y]` sets the effect position independently of keycap geometry. All 119 CTRL positions use the v12 grid spanning 0–224 horizontally and 0–64 vertically.
- **`keymap.yaml`**: layers; each has `parent`; `keys:` either rows (physical rows, left to right) or a map of key ids; unlisted keys transparent.
- **`features.yaml`**: `settings.schema` + `migrations`; feature blocks (lighting, indicators, remaps, tap dance, tap/hold, type_text, custom keys, custom settings); `menus` grouping settings for the app/VIA. Any `setting:` (label, type, default, min/max/step, `show_if`, `live`) appears in the app automatically, is saved on the keyboard, and with `via` becomes a VIA custom-menu item. No value ids or byte offsets written by hand.
- Personal crate's YAML layers on top of the board's (adds to menus, overrides defaults, replaces keymap).
- Setting types used so far: toggle, range, choice, colour (RGBA selector, HSV on device), keycode, duration (ms).

OPEN: exact YAML schema names (mockup is a sketch), how macros parse YAML (proc macro vs build.rs), validation/error messages.

## 5. Engine behaviour (dittokeys-core)

### Layers (DECIDED)
- Every layer has a configurable **parent**. A transparent key falls through parent → parent's parent → … → base. The firmware resolves via this chain, not via "whatever layer is active underneath", so a layer behaves the same however it was activated.
- A layer may also hold a modifier while falling through (e.g. AltGr).
- The app forbids parent loops; firmware must still be safe (cap depth).
- **AltGr is a layer right after Base**, activated by holding Right Alt. Unlisted keys act as normal Right Alt + key (so ordinary AltGr combos keep working). Tapping Right Alt alone sends nothing (configurable). A key bound to an ordinary key on this layer sends just that key, and lets go of a Right Alt that an earlier chord in the same hold pressed.
- Mockup layers: Base, AltGr, Fn, Layer 2, Layer 3.

### Actions (all assignable per key per layer)
Basic HID keys with modifiers (`Ctrl+Home`), consumer keys, layer (momentary/toggle/switch), transparent, none, type text, tap dance, tap/hold, hold-for-duration (`Hold(500ms, Bootloader)`), bootloader, NKRO toggle, debug toggle, lighting keys (effect next/prev, hue/sat/brightness/speed up/down, next zone), custom keys declared in YAML and implemented in Rust.

### Macros

The CTRL supports eight key sequences on VIA keycodes `0x7700` through `0x7707`. Each sequence combines plain US ASCII, tap, down, up and delay steps. Playback yields to scanning and waits for HID acceptance. It ends with a release and restores held keys. Native and VIA share the same NUL-separated macro buffer. The editor and firmware share a 488-byte budget for UTF-8 text, optional edge paint and encoded macros, with a maximum of 480 bytes per group and eight required macro terminators. A VIA write with a nonzero final-byte marker stays staged until the client clears the marker.

### Type text (DECIDED)
- Generic action: any text the user pastes (one character, a word, `¯\_(ツ)_/¯`), optional separate text with Shift held.
- Core types each character with the most efficient method that works on the chosen host OS, with no custom OS layout.
- Windows: plain keys for ASCII; Alt + numpad code (cp1252, `Alt+0nnn`) for å ä ö — – ¿ ¡ etc.; Unicode hex for the rest (needs a one-time Windows setting, or Alt+X in apps that support it; the app warns per character).
- **Hardened Alt codes** (proven in the QMK fork): ensure Num Lock is on; **wait for the host's Num Lock LED report** before sending digits (timeout ~250 ms, configurable); per-digit delay ~5 ms; restore Num Lock afterwards, once per burst (~400 ms after the last character, configurable); never toggle Num Lock while Ctrl is held (Ctrl+NumLock = Pause).
- Select the host per profile. macOS uses Option with four hex digits per UTF-16 code unit and requires Unicode Hex Input. Linux uses Ctrl+Shift+U, hexadecimal Unicode scalar and Enter in applications that support that sequence.
- Ship presets/packs: Swedish (å ä ö / Å Ä Ö), dashes and quotes (— – … “ ” ‘ ’), inverted punctuation (¿ ¡), plus more in the mock (German, Spanish, French, Danish/Norwegian, symbols).

### Remaps (key + modifier condition → other output)
Rules use `on`, `need`, `forbid`, `remove` and `send`. Each group has an enable switch. Match every press against the held modifiers, including any hidden from the host. With `hide_until_released` enabled, keep removed modifiers hidden across repeated matching presses. Restore them when another chord needs them or an ordinary key is pressed. A physical release clears the hidden state. An overlapping second trigger passes through with the physical modifiers restored.

Tap `alt_mask_key` (F22 by default) once when hiding visible Alt so Windows does not activate the menu or switch input languages. With `add_before_remove`, add Ctrl before removing Alt. Preserve the active key's 6KRO slot when another key is released.

### Tap dance, tap/hold
- Tap dance: list of actions by tap count; `fire_at_last` (fire immediately on the last defined count); configurable window (100–2550 ms, 10 ms step).
- Tap/hold: N slots (mockup 4), each tap keycode + hold keycode, configurable in the app; global hold term (50–2550 ms); option "hold when another key is pressed".

### HID
6KRO boot keyboard + NKRO (toggleable), consumer page, raw HID for config protocol. Host lock LED reports (Num/Caps/Scroll) available to features and indicators.

### Settings storage (DECIDED)
- Keyed by **name** with a **schema version**; never by build date. Reflashing keeps settings.
- New settings get their default on boards that saved before them; no migration needed.
- Changing an existing setting's meaning bumps the schema and adds a migration (rename/convert in YAML).
- Live keymap + settings edited from the app are stored on the keyboard; YAML keymap is only the default.
- Exported YAML profiles use the matrix and layer fingerprint so LED coordinate edits leave them usable. Remap switches are keyed by the names from the connected device. Earlier CTRL exports with numeric masks import using the original group order.
- The CTRL storage record includes remap name keys and a matrix and layer fingerprint. Remap keys use the low 16 bits of FNV-1a over the UTF-8 group name. The generator rejects collisions within the declared names and rename history. Preserve historical names when renaming. The R2 record packs switches and colour presence bits to fit 48 named settings and up to 32 remap groups in the existing 2,032-byte slot. Keep the HID snapshot and VIA wire layouts unchanged. Keymaps, per-key paint, text and macros retain their structured encoding.
- Each entry in `settings.migrations` names its destination schema number. Apply `rename` first, including `remaps.groups.old` to `remaps.groups.new`. Then apply `convert` by destination name, using an explicit `map` or integer `multiply` and `divide` with truncation. Load original v1 and R1 records, initialize missing fields from YAML defaults and leave incompatible records and future schemas read-only.

### Lighting
- Effects (mock: solid, breathing, cycle all, cycle left→right, cycle up↓down, rainbow chevron, spiral, raindrops, reactive, splash), speed and colour.
- Use one compact RGBA selector per colour for effects, underglow, paint, lock indicators and the F1 game indicator. A controls LED brightness from 0 to 255. Preview the actual LED output. Rainbow underglow only exposes brightness. The firmware and VIA keep HSV, so RGB intensity and A combine into V on save.
- **Zones** cycle through All, Keys, Underglow and Off. Off hides the underlying effect while the engine keeps running. On the CTRL, painted keys remain visible over Off and Underglow when paint is shown or the brush is active. Indicators can override the zone.
- The CTRL uses the v12 perceptual lightness curve, speed 127 by default, and perimeter order for underglow rainbow. A stored brightness of 128 maps to PWM 48.
- **Lock indicators** (board-level, off by default): Caps Lock, Scroll Lock; each enabled, colour, brightness; option to draw over zone Off.
- Underglow modes: same as keys, own colour, own colour breathing, rainbow, off; own colour + brightness.
- Per-key paint: palette (mock 15 colours, each with own brightness; black = dark), paint from the app or by picking a brush and pressing keys on the keyboard (timeout 60 s); toggle to show painted colours over the effect. Painting is one row of tools right under the board: brushes, custom colours, Erase, Fill, Reset palette and Clear all paint. Dragging paints and dragging with the right button erases. A key without paint keeps a grey face and shows its effect only at its foot, so it never looks painted. An unlit key is dark grey.
- LED frames must not stall matrix scanning (CTRL: DMA I2C).
- VIA: LED effect 0 / RGB toggle map to "Off" zone behaviour.

### Protocols (DECIDED)
- `via`: VIA-compatible. The VIA JSON definition is generated automatically from the YAML (layout, keycodes, custom menus).
- `native` reports board, layout, LEDs, layers, features, settings schema and custom keys. The app builds the UI from this description.
- Both may be compiled in together.

The generated CTRL VIA definition preserves v12 channel 0 IDs 1–68. IDs 69–74 set the host input method, AltGr tap action, LED refresh (10–100 fps), extra port, power limiting and NKRO. Additional remap groups use IDs from 128 in sorted name order. Export a matching definition after changing the remap set.

The configurator can read a machine-exported CTRL VIA layout as a staged keymap edit. The four-layer v12 format maps into layers 0, 2, 3 and 4, preserving the editor's AltGr layer. The five-layer format uses native layer numbers. The import leaves macro contents, timing and lighting unchanged, rejects unrecognized bindings and does not apply the edit automatically. Editable profiles remain YAML.

#### Native HID v1

The CTRL uses 32-byte reports on usage page `0xff60`, usage `0x61`. Each command gets one reply. Byte 0 echoes the command on success. A rejected request returns `ff`. Storage failure returns `fe` and leaves the running configuration intact. Offsets below count from byte 0.

Remember a successful explicit native connection. Keep the desktop pairing beside the portable executable and the web pairing in origin storage. Native and dual firmware provide a stable USB serial derived from the MCU identifier. VIA-only keeps the original descriptor. For older keyboards without a serial, match the desktop interface path. WebHID requires a single matching collection and product among previously granted devices. Retry discovery on startup and replug without a permission prompt. Read only after matching the pairing, checking for a clean editor and excluding firmware operations. Keep local drafts on conflict. Forget pairing stops future automatic connections.

D0 and D6 byte 28 bit 3 advertises individual edge paint. Without it, whole-strip modes still work. Keep individual edits local and explain the required firmware update. Snapshots without edge paint remain byte-identical. After the VBUS calibration word, an optional extension begins with 1 and a little-endian 32-bit mask in hardware layout order. Each set bit stores a palette number (1–15) or zero followed by three HSV bytes. A YAML profile can include `edge_paint` with 32 entries, each null, a palette number or an HSV triple.

While connected, send edits, strokes, undo and redo in the background. Coalesce changes made during a transfer. Acknowledgements advance the saved baseline without replacing the editor or resetting history. Use D8 when advertised. On older native firmware, wait for a 450 ms pause then use D5 with full readback. Explicitly imported layouts, profiles and retained offline drafts stay staged until the user chooses **Send to keyboard**. Never upload on connection alone.

| Command | Request and reply |
|---|---|
| D0 | Start a session and cancel any unfinished snapshot. The reply contains `dittoKEYS-v1` at 1–12, schema version at 13, lock bits at 14, millivolts at 15–16 (zero means unavailable), Game mode at 17, snapshot length at 18–19, layout digest at 20–23 and uptime in ms at 24–27. Integers are little-endian. |
| D1 | Read a YAML document. Byte 1 selects board, layout, default keymap, board features or personal features (0–4). Bytes 2–3 give a big-endian byte offset. Byte 4 returns the length of the following data (0–27) or 255 on error. Concatenate bytes before decoding UTF-8. |
| D2 | Begin an immutable read (byte 1 = 0, reply digest at 2–5) or a staged write (byte 1 = 1, signature at 2–13). |
| D3 / D4 | Read or write 1–28 bytes at a time. Bytes 1–2 hold the little-endian offset, byte 3 gives the size. Full snapshots require consecutive chunks from offset zero. A D2 live patch permits gaps between ordered, non-overlapping D4 chunks. |
| D5 | Commit a complete upload. Bytes 1–4 carry its little-endian digest. Byte 5 keeps the live Game mode state (0), disables it (1) or enables it (2) when Num Lock tracking is off. The app sets byte 6 to 1 and includes the digest of the last read at bytes 7–10. If settings have changed since that read, return FD without saving. Keep the previous configuration active until journal readback succeeds. Return FE on storage failure. The app reads back the entire snapshot to verify. |
| D6 | Return the D0 status fields without disturbing transfers. Both replies carry filtered VBUS ADC counts at 29–30. Byte 31 bits 0 through 6 indicate extra port powered, LED current below maximum, power recovery, debug, read-only storage, save failure and pending save. |
| D7 | Byte 1 gives the document count (5). Each six-byte entry gives the little-endian length and digest of one D1 document. Reuse an identical local copy or fetch and verify the full document. |
| D8 | D0 and D6 byte 28 bit 2 advertises live edits. D2 mode 2 with the signature stages the current snapshot and returns its digest at bytes 2–5. Send just the changed ranges with D4. D8 uses D5 fields, requires byte 6 set to 1, and verifies both the original and current digest, the final digest and canonical encoding. Echo only after switching the active RAM configuration. Report pending until the journal saves after one second idle. Reject conflicts and read-only storage without changing running settings. |

The CTRL reports millivolts only when the profile supplies a measured 5 V reference (2200–4095 ADC counts). Zero disables conversion. The reference affects display only. Supply protection always uses raw ADC thresholds.

D0 and D6 byte 28 advertises macros (bit 0) and compare-before-commit (bit 1). Digests use 32-bit FNV-1a. They detect transfer errors and incompatible layout data. They provide no authentication. The CTRL v1 snapshot is 1,952 bytes. The current editor requires both capabilities, a matching layout digest and schema before sending edits. The packed snapshot still needs named setting migration for cross-schema upgrades.

## 6. Acceptance: owner's Drop CTRL v1 (first target)

Everything below works today in the QMK fork and must work in the new firmware, configurable from the app. Values are current defaults.

On 2026-12-16 the live CTRL reported VIA v12, four layers, 16 empty macro slots and 352 matrix positions matching the saved `drop_ctrl_v1_isycat.layout.json`. The compiled v12 map binds Fn+Esc to Bootloader (0x7C00). The only difference in the live map is transparent Fn+Esc. Insert the native AltGr layer after Base and translate the two layer keys accordingly. Use the live values for the personal defaults except for Fn+Esc, which retains the immediate bootloader binding at the reference request. Existing stored settings take precedence.

The v12 MD_BOOT binding checks the duration when the key is released. Holding Fn+B past 500 ms must leave the application running until B goes up. Shorter holds do nothing. The Rust reset request follows the debounced release directly. QMK adds approximately 250 ms of shutdown time.

- **Keymap**. Defaults checked against `massdrop_ctrl_isycat_v12_emdash.bin` in the reference `keyboard-firmware/isycat` directory. Caps = F24, Left Win = Tap/Hold 1 (tap Alt+F23, hold LGui), Right Alt = AltGr layer, Menu = RGui, Pause = tap dance. Fn+Esc enters the bootloader immediately, Fn+B enters on release after a hold of at least 500 ms, Fn+G toggles game mode, Fn+Z cycles zones, Fn+N toggles NKRO, Fn+M toggles debug, Fn+P sends Ctrl+Keypad5 and Fn+L adds Ctrl to the inherited key. Preserve the media and RGB bindings. Layer 2 is transparent. Layer 3 blocks F3–F7, Grave and 1–3 and otherwise falls through to Base.
- **AltGr layer** maps A/[ to å/Å, O/; to ö/Ö, E/' to ä/Ä and - to —/–. AltGr+Space sends a plain Space (added 2026-12-28, not in v12). The Typing page's AltGr card has a switch for it, which binds or clears Space on this layer. The reference v12 image passes / and 1 through as Right Alt combinations. Inverted punctuation stays available in the Spanish pack.
- **Nav remaps** (each group toggleable): Ctrl+PgUp/PgDn → Ctrl+Home/End; Home/End (no Ctrl) → Ctrl+Home/End; Ctrl+[Shift]+Left/Right → [Shift]+Home/End (no Alt/Win); Alt+[Shift]+Left/Right → Ctrl+[Shift]+Left/Right (word jump, Alt masked); Ctrl+Alt+Left/Right → Ctrl+Shift+Tab / Ctrl+Tab.
- **Pause tap dance**: 1 tap Play/Pause, 2 taps Next, window 300 ms, fires on the 2nd tap.
- **Lighting**: zones with real off; per-key paint; underglow modes; **Scroll Lock LED on, red = mic muted** (PC sets Scroll Lock when the mic is muted), drawn even when zone is Off.
- **Personal lighting**. The live VIA read reported all zones, Solid at HSV (251, 251, 0), speed 0, underglow following the keys, and paint enabled. Esc uses palette slot 1, the sole customized lavender slot, HSV (176, 186, 255). The slot assignment comes from the reference description because v12 exposes palette values but no per-key paint map. Scroll Lock uses HSV (0, 255, 255) and the F1 game indicator uses HSV (147, 221, 255). Personal `lighting.defaults` fields override the board defaults. `lighting.paint.keys` maps physical key IDs to one-based palette slots.
- **Game mode** (custom Rust, `src/game_mode.rs`): toggle Fn+G; follows the PC's Num Lock (PC flips it when a fullscreen game starts); F1 sends another key outside game mode (default Alt+F23); option to bypass remaps and AltGr in game mode; light F1 in game mode (colour, brightness). `active` is live, not saved.
- **USB (board crate)**. Both Ctrl+Shift+Fn+U and Ctrl+Shift+Fn+I toggle the extra USB-C port between auto and always on (both use `U_T_AUTO` in v12). Dimming LEDs on weak USB ports remains a separate assignable action and app setting. Show measured 5 V in the app.
- Stays on the PC (not firmware's job): the fullscreen detection that flips Num Lock, the mic mute itself.
- No Win+Ctrl+Space shortcut anywhere.

### Firmware parity and performance

Treat the firmware actually running on the reference keyboard as the baseline. Record the reference binary and distinguish compiled defaults from live settings. Compare HID output for identical timed matrix transitions, host LED replies and configuration traffic. Exercise both ARM images under emulation and document peripheral coverage and gaps.

F1 replacement runs before AltGr fallback. Its synthetic Alt clears on the next key press while a physically held modifier remains active. Fn restores suppressed navigation modifiers as soon as the layer is entered. During text playback keep previously held non-modifier keys in their HID slots, restore the report from the start of playback, then deliver later physical changes in order. A delayed Num Lock restore uses the current key state.

One timing difference is tracked separately. If Right Alt is released during an Alt code before S and D go down, the v12 sender blocks scanning and reports Right Alt briefly with those letters. The Rust scanner observes the earlier release. The emulator checks both exact sequences separately and reports the discrepancy.

Beat the reference QMK firmware on the same board. Measure scan time and input-to-report latency including tail latency, with lighting active and under configuration traffic. Keep debounce conditions and USB polling equivalent. Emulator instruction counts can guide optimization. Confirm timing on hardware before claiming a speedup.

## 7. Boards, in order (DECIDED order)

1. **Drop CTRL v1**: Microchip SAMD51J18A (256 KiB flash, [128 KiB SRAM](https://www.microchip.com/en-us/product/ATSAMD51J18A)); 2× ISSI IS31FL3733 (I2C 0x50, 0x5F) for 87 key + 32 underglow RGB LEDs; Microchip USB2422 hub (0x2C); 16-bit shift register (SPI) for USB port muxing/power; ADC on VBUS and CC lines. Drop bootloader (SAM-BA fork), app at 0x4000; USB 04D8:EED2. Pins/addresses in `drop-ctrl-v1/board.yaml`.
2. **GMMK Pro** (original, rev1): STM32F303, ROM DFU 0483:DF11. (rev2 = WB32F3G71, DFU 342D:DFA0, ANSI/ISO variants.)
3. **AK820 Pro**: HFD80CP100 (Sonix SN32F29x-class clone, SN32F290 stock fw) + WCH CH582F radio over UART (own firmware, never touched). **Bluetooth is its most important mode.** LCD with assets on external 16 MB SPI flash (two panel revisions); knob; battery. Sonix boot ROM 0C45:7140, separate from user flash; stock (PID 8009) enters it via a 64-byte vendor HID feature report on usage page 0xFF13, so no pins needed. C drivers via FFI first.
4. **RP2040 / RP2350** boards, including the reference own PCB. UF2 bootloader.

The [rev1 ANSI definition](../../gmmk-pro-rev1/board.yaml) has 83 switches, including the unlit knob press. The [layout](../../gmmk-pro/hardware_layout.yaml) routes 82 key LEDs and 16 side LEDs through two AW20216S chips. The [STM32F303 input driver](../../stm32f303/README.md) compiles GPIO groups from the board definition. Sample each row in one port read and resolve a full [four-edge encoder cycle](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/drivers/encoder/encoder_quadrature.c) against the active layer's current parent chain. Keep the two directions independently assignable per layer. The base turns adjust volume and Fn selects the previous or next track. Neither a shared USB ID nor a matching matrix establishes that an image is safe for another revision.

The [shared GMMK Pro crate](../../gmmk-pro/src/lib.rs) supplies the matrix runtime for both [STM32F303](../../gmmk-pro-rev1/) and [WB32F3G71](../../gmmk-pro-rev2/). Each revision selects its own ANSI or ISO board definition. The [ISO layout](../../gmmk-pro/iso/hardware_layout.yaml) keeps the Enter stem and wider top on one switch with a second rectangle relative to its main position. Preserve both rectangles in the editor and VIA export. The [personal map](../../isycat/gmmk-pro/) adapts the four original VIA layers to the five-layer engine with AltGr. Preserve the reference-specific em dash variant and leave the CTRL-only Home/End rule disabled.

Save key bindings, encoder turns and layer parents together. The [storage adapter](../../gmmk-pro/src/storage.rs) stages the next generation in a separate slot, checks readback before and after commit, and rejects incompatible records. Physical storage placement belongs to the board integration.

For the [STM32](../../gmmk-pro-rev1/examples/keyboard.rs) and [WestBerry](../../gmmk-pro-rev2/examples/keyboard.rs) executables, check both physical layouts with and without VIA. Replay reset through USB configuration, a press and release, lock feedback and the one-shot handoff to a simulated ROM vector. The [emulator](../../emulator/examples/gmmk_pro.rs) checks the request to enter the bootloader. Flash programming and the ROM itself are outside this check. On the personal ISO reference map the ANSI switch for the bootloader is absent. The replay assigns Fn+Esc temporarily through VIA.

The [GMMK preflight](../../firmware-image/src/gmmk_pro.rs) distinguishes the five reference images by length and SHA-256. Only the two rev1 ANSI references enter its readback path. Follow [ST AN3156](https://www.st.com/resource/en/application_note/an3156-how-to-use-usb-dfu-protocol-in-bootloader-on-stm32-mcus-stmicroelectronics.pdf) for ROM DFU. Check for an idle interface before setting the address. Read internal flash at consistent block sizes and keep the last page intact. Reject a short read. Abort only a confirmed upload-idle transfer before retrying from the original address. A match verifies the uploaded bytes only. Physical board revision, write and recovery support remain unverified.

The [SN32F290](../../sn32f290/) routing uses B7/B6 for UART2 TX/RX and B11/B10 for SPI1 MOSI/MISO. Service the CH582F with bounded transfers. The GC9107 display uses SPI0 and separate [initialisation and offsets](../../ak820-pro/src/lcd.rs) for each panel revision. The offline test executables exercise startup, matrix scanning and the wireless loop. Keep them out of the installer until USB, storage and recovery are verified.

The [AK820 Pro radio interface](../../ak820-pro/README.md) runs on the keyboard side. Queue Bluetooth reports in order through reconnection, including each press and release of an Alt code. Sample both transport contacts together with Bluetooth taking priority. When reselecting a Bluetooth slot, start the temporary profile interval when the UART first accepts the selection. Retries do not restart the interval. The knob uses two edges per step. Reserve space for its press and release together. Preserve the radio firmware.

On the reference AK820 Pro Windows layer, one knob press sends Play/Pause after the gesture window. A second press within that window sends Next immediately. Measure from the first press. Default to 300 ms and support 100–1000 ms in steps of 10 ms. Fn and Mac use immediate Mute. Clear pending gestures when changing hosts.

The [AK820 Pro VIA adapter](../../ak820-pro/src/legacy.rs) preserves the four original Windows and Mac layers and their encoder turns. AltGr stays in the editor. Translate layer references in both directions. Keep the 27 board actions separate from text slots and reject exports that would discard a text binding on a wire layer.

A keymap can declare board-specific actions in an optional `keycodes` mapping from names to 16-bit values. Keys and encoder turns use the same mapping. Built-in action names, layer expressions and legacy `custom_keycodes` slots stay reserved. The board implements the behaviour behind each value.

The layout editor keeps separate drafts for the CTRL, both layouts on each GMMK revision and both AK820 panel revisions. A preview never changes the connected device or flash target. The layout editor follows the board's lighting driver. On the GMMK Pro each AW20216S assignment uses one SW and three colour CS channels. Keep the unlit knob's explicit null assignment. On the AK820 Pro an LED shares the key's matrix coordinates, so it follows matrix edits and swaps automatically. The CTRL retains one CS and three SW channels per LED.

Selecting another key, opening layout or board files, entering the source editor and exporting a layout first stage any changes to the current key. This is one local undo step, separate from a file import. If validation fails, keep the selection and draft, explain the problem and leave **Discard** available. Cancelling a file picker keeps the staged edit.

The [RP2040 and RP2350 scanners](../../rp2/README.md) use the board's ordered GPIO lists and timing. Require an explicit RP2350 package so the compiler can reject pins unavailable on the smaller package. Reserve onboard connections, buses, external flash, LCD, LED, encoder, switch and status pins before assigning matrix pins. Reject malformed peripheral pin groups. The compiler fixtures supply no defaults for the reference PCB.

The board editor uses the compiler's pin checks for import, editing and export. Opening a matrix row or column shows only unused pins on the selected package. Changing one assignment frees its previous pin and supports undo and redo.

Put the UF2 family, physical flash size, application boundaries and any RP2350-E10 sector in the same board YAML under `uf2`. The [UF2 tool](../../firmware-image/README.md), editor and scanner compiler share validation. A board without verified flash geometry can still describe input wiring. Export requires complete geometry and a matching linker origin. Standalone flash descriptors remain readable for compatibility.

For RP2350 boards requiring the [E10 workaround](https://github.com/raspberrypi/picotool/blob/master/elf2uf2/elf2uf2.cpp), specify a dedicated unpartitioned erase sector outside the application. Never derive that sector from an imported file.

## 8. Companion app

### Platform (DECIDED)
- One Rust codebase for desktop and browser.
- UI: **compost-ui** (the reference Compose-like Rust UI crate on crates.io; supports WASM).
- Connect opens the browser's WebHID chooser on HTTPS or localhost. Desktop uses `hidapi`. Select the configuration collection (usage page 0xFF60, usage 0x61) and verify the native protocol before accepting edits. Native-only and combined firmware support this connection. VIA-only builds use VIA. Keep offline editing and export available when the browser lacks hardware APIs or the user cancels.
- Both desktop and web must support flashing. The Drop bootloader enumerates separately. Use Web Serial in the browser and the Windows serial interface through SetupAPI on Windows. Detect update mode automatically on Windows. Require explicit selection for multiple devices and for browser permission. The shared SAM-BA USB ID alone cannot identify a CTRL. No CTRL operation requires WebUSB. Reserve WebUSB for bootloaders exposing a claimable USB interface such as DFU. Browser permissions for one interface do not grant access to another.
- Native path: the app loads a keyboard from its crate's data / the firmware's self-description and configures it live (not only builds firmware). Generic UI is generated from the crate's YAML/config. VIA path: VIA JSON generated from the same YAML.

### Style (DECIDED)
- The ditto design, dark and **lavender**. Every control, card, notice, dialog and window part comes from [compost-ditto-components](https://github.com/isycat/compost-ditto-components), the Compost port of the ditto components in compose-lib, and takes its colours, type, sizes and motion from that theme. dittoKEYS draws only what is its own: the keyboard, the hardware layout, the matrix and the lighting previews. A fault in a component is fixed in the library or in Compost and is never worked around here.
- Where the design's screens and its component pages differ, the component pages win.
- While a menu, dropdown or popover is open, a press outside only dismisses it. Controls behind it stay unlit and inactive, except that another menu button highlights on hover and opens its menu in one press. Pressing the original button closes the menu. Escape closes it and returns focus to its button. A dialog blocks every control behind it, including menu buttons.
- Material Symbols, springy motion, respects reduced motion. A few symbols of Inter fill in key legends that Roboto Flex lacks.
- Write the colours and sizes that dittoKEYS adds to the theme in `configurator/src/controls.rs`, and nowhere else. Screens name them. A test rejects a colour or a size written in a screen.
- Labels are in sentence case. Names printed on keys keep their capitals. Say "directory".
- Use the [dittoKEYS keycap](../../configurator/icons/dittoKEYS.png) for the executable, window and browser icon. Centre the visible keycap at 72% of the square’s width on the [shared background](../../configurator/icons/ditto-background.svg). Use the [transparent keycap](../../configurator/icons/dittoKEYS-transparent.png) in the title bar in its original colours. Keep keyboard symbols for devices. **Never copy, imitate or generate the reference app logos.**
- Files are chosen in the ditto file picker on desktop and in the browser's own picker on the web. The picker opens in the directory last used for that kind of file. Exporting over an existing file happens only after the picker's Replace, and the new file is complete before it takes the old one's place.
- On desktop, Open starts with keyboard focus in the file list and Save starts in File name. After Back, Forward or Up, the file list keeps keyboard navigation even if the pressed button becomes disabled. Returning to a parent selects the directory just left so Enter can reopen it.
- The desktop file picker uses three adjoining surfaces at 88% opacity, with a thin line between them. Use surface-high for the header and footer, surface-container for places and surface for files. Sort by Name, Modified or Size from the column headers. Select the whole row. Rows are 32 dp high with 2 dp gaps and 12 dp corners on the selected row.
- Use the shared Compost dialog sizes. Titles use 16 dp type on a 22 dp line at weight 600. On desktop, fields, choices, chips, path toolbar buttons and footer actions are 40 dp high. Leave 8 dp between footer actions. Places and file rows, settings rows, their fields and choices, and notice buttons use the compact size of 32 dp. Below 600 dp, use touch sizing.
- Keep settings groups open and their edges aligned. Put help on the setting name as a tooltip unless it prevents a costly mistake or is needed to enter a value. Moving off a menu clears the highlight except for an open submenu. Arrow keys resume from the last row. Escape or pressing elsewhere clears a selection used only to show details. The press still acts on its target. Setting values persist.
- F6 cycles through the title bar, navigation, keyboard connection controls and page. Shift+F6 goes back. Skip absent areas and keep dialog navigation inside the dialog. Select F6 on the on-screen board when editing its binding.
- Enter commits a valid field and returns keyboard input to the view. Keep rejected input visible with the reason. Escape cancels the innermost active edit or gesture before leaving a pick or brush. A cancelled drag adds no undo step.
- Ranged number fields use the shared field fill and line colours. Inset the fill by 2 dp and draw a 2 dp line along its foot. After 3 px of movement the value follows the pointer position. Shift adjusts from the current value at one tenth speed. Escape restores the original value immediately, even before release.
- No visible horizontal scrollbars anywhere.
- A proper visual product, not a UI-ified YAML editor.

### Screens and interactions
- Centre the keyboard identity and connection action on the same line as the firmware shortcut. On wide screens line up both ends of this row with the keyboard and its tabs. Keep 14 dp above and below the 32 dp primary action. On narrower screens the locks have a separate row. Show actual lock state while connected and let users toggle the lock preview offline.
- Keep connection feedback inside the device header at its normal height. The connected and saved states acknowledge successful transfers. Connecting while edits wait asks what to keep in a dialog. Show an error or a result as one notice at a time, centred 8 dp under the title bar, over the page and with a dismiss action. Never insert a status line above the workspace.
- While updating, keep the page, header, navigation and file choices in place. Refuse navigation, edits and closing the window. Show the operation, its progress bar and the share done in the update row. Use “Writing firmware” when writing. Keep verification and restart feedback in that row until a successful keyboard read or a new operation supersedes it.
- Include elapsed time in the verified result. Measure the confirmed serial session from identification through final readback, including the recovery copy. Exclude the initial review, time spent in dialogs and the subsequent HID connection.
- The desktop window opens without a console. Match the dittoCODE host frame with the dittoKEYS icon, title, menu, undo and redo with history, and window controls. Omit document tabs. The browser uses its own frame.
- From 600 dp the navigation rail stands beside the page, under the desktop title bar, with the firmware button on top. Below that width the places move to a bar at the foot of the window. The least desktop window is 660 dp wide and has the rail.
- Place the firmware title and Advanced options above a centred list of rows, each with a picture, a name, a line about it and its button. Keep New firmware, Fallback and update mode visible. Align the file actions and show Flash firmware beside update mode. Use lavender for the primary action. New firmware and Fallback have independent picker histories and inline reset controls. Cancelling leaves the selected file intact. The included image defaults to native HID + VIA. A file selection overrides that image until reset. A failed import blocks use of that file. Show filenames before confirmation.
- Fallback is an optional working .bin chosen for a separate, confirmed installation. It need not match the installed firmware. Under Advanced options, group Back up firmware, Install fallback and Restore last backup under Recovery. Back up firmware saves the current application to a file without flashing. Restore last backup uses the verified, device-specific record saved before the last flash. Keep export and offline simulation separate.
- Keep all 87 keys at identical positions across the CTRL board views, layers and behaviour choices for a given viewport and scroll offset. Keymap, Lighting and Behaviours use a single 34 dp row of bare tabs above the board. Align the first name with the keyboard's left edge. Keep 10 dp of padding on each side and a 3 dp underline inset 12 dp on the selected tab. No surrounding fill, border or shadow. Scroll horizontally instead of wrapping. Put paint tools, layer settings, legends and menus below it. Animate selection and presses within the control bounds. Respect reduced motion and keep the board stationary. Omit the permanent key interaction tutorial and Base explanation.
- Each layer except Base shows its assigned key count, including zero, in an 18 dp round badge 6 dp after the name. Use the track colour and 11 dp semibold on-surface text in every state. The badge shares the tab's hit area and underline. Its tooltip and accessible description say how many keys are set on the layer.
- **Top bar**: one line, or two below 760 dp; device (name, connection, firmware crate, protocol); **Num / Caps / Scroll as matching pills** showing host lock state (Scroll pill shows "Mic muted" when on); saved-on-keyboard status, undo/redo on web and Update firmware.
- **Board stage**: clickable board drawn from `hardware_layout.yaml` incl. underglow; live LED preview; layer tabs with parent setting per layer; legend.
- Use 32 dp desktop compact controls throughout panels, including Tap and Hold, edit links, Reset, picker search, filters, modifiers and numbered macro chips. Compact chips have 10 dp side padding and 8 dp corners. Use 6 dp row gaps, 12 dp between panel sections and 8 dp inside fields at each side. Let panels grow with their content.
- Show the selected binding once as a 32 dp chip with a 15 dp JetBrains Mono label, with its source badge at the right. Below it, show the layer, the physical key only if different, and the code and matrix position. Dim inherited bindings and name the configured parent in “Same as …”. Keep action-specific fields, settings links and warnings together. Show the default and Reset only for changed bindings. Group inheritance, Disable key and Type text in one row.
- Give the binding and picker cards 10 dp above the content, 16 dp on the other sides and 12 dp between sections. Keep the binding caption 6 dp below its title.
- Use the shared Menu for pages, modifiers and filters. Only rows with an icon or picture take space before the name. Put counts 8 dp after the name. Align the selected check at the right, before any shortcut.
- Draw every shortcut and every key named in a sentence with the shared Keycap, one cap a key, in menus, notes, badges and key fields. A badge that holds a key has no ground. Names of settings and layers stay words. What a key sends, painted on the keyboard, is content and stays as it is.
- Search the key picker across all 14 groups unless filtered. The Keys, Controls, Text and Firmware menus allow multiple selections and stay open while ticking. Show the selected group or a count badge on each menu. Move the menus 8 dp below search when necessary. Show five complete 28 dp rows of variable-width keybind chips with 6 dp gaps. Reserve space beside the keys for overflow arrows. Use a side scrollbar on the desktop Keymap page so the page’s scroll hints never cover or dim the picker. Page by four rows so one full row stays visible, including after a partial wheel scroll. Use 13 dp JetBrains Mono for the binding and add a quiet second legend only when useful. Keep plain key names when adding modifiers, with the full chord in the tooltip and accessible name. Preserve clicking, dragging to the board and swapping keys.
- **Behaviours**: nav remaps (per-group switch, rules shown), modifier handling options, tap dance (with tap test pad), tap/hold slots (with hold test pad), timing sliders.
- **Typing**: list of texts (new/edit dialog, Shift text), "try any text" box showing **per-character method** and estimated typing time, warnings for characters needing host setup, character packs (add/remove in one click), AltGr key settings, method/timing settings (OS choice, Num Lock wait, restore delay).
- **Lighting**: three tabs over the board. Effect holds the zones, the effect grid with thumbnails and brightness/speed/colour. Use the mock’s shaded case, highlighted rim and shadow. Use Compost rounded surfaces for each key's face and base. Scale the gap, corner radius, base and round edge lights with the key pitch. On Effect and Paint keys & underglow, keep all 32 lights visible as dim points when dark. Keep their larger pointer targets separate from the visible lights and clear of the keys. Paint, erase and fill the rim independently of the switches. Each drag stays on its starting surface. Painting the rim enables its zone and paint visibility. Explicit Off hides edge paint. Put the independent underglow mode and colour or brightness controls directly under the board and any paint tools. Zone selection controls visibility only. Selecting an effect with its brightness at zero starts it at half brightness. Selecting an independent edge effect reveals the edge without changing the key colour. Paint and erase across all crossed keys, even between pointer samples. A stroke undoes in one step. Indicators holds the Caps and Scroll Lock lights, and the board then shows only those.
- **Game mode**: the custom settings from `features.yaml` rendered generically.
- **Device**: board facts reported by the keyboard (no definition file), USB settings, "also build for VIA", update firmware (drop a file, or build; per-step progress; settings kept).
- **Firmware IDE**: desktop only, placeholder for now (edit the personal crate, custom Rust, build, flash). Code is drawn in Tokyo Night (Night), the only code theme.
- Every setting shows its source: **board crate vs personal crate** visually distinguished (mock: teal vs lavender tags).

## 9. Custom board frontends (DOCUMENT ONLY, do not implement)

Keep the architecture open for an **optional** per-board custom UI component for UX the generic UI can't give (for individuals, or large vendors who want their own look):
- Compiled to WebAssembly as a component with a defined host interface (WIT-style; interface OPEN).
- Sandboxed: may only draw UI and talk to its own keyboard. No filesystem, no network.
- Browser runs it natively; desktop embeds a WASM runtime (runtime OPEN).
- Prebuilt components may be referenced from GitHub; the desktop app may build them itself from source.
- Do not force WASM on all platforms from day 1. Just avoid choices that block this later (e.g. keep the app ↔ keyboard API a clean boundary).

## 10. Builds

Released programs for Windows, Linux and macOS update themselves from the repository's signed GitHub releases. Ask as the program starts with **Now**, **For next launch** and **Not today**. Never install anything unsigned, older or of another program. Never lose edits to a restart unasked. Keep the program that is there working whatever fails. The format, keys and steps are in [release updates](../../release-updates/README.md).

The web configurator lives at [ditto.tools/keys](https://ditto.tools/keys/), served from a dedicated Firebase Hosting site. Publish the [tested web package](../../web-package/README.md#publishing) over HTTPS. Keep the document cross-origin isolated and revalidate the unversioned JavaScript and WASM together on each visit.

Build and test locally in the development environment. Do not dispatch, re-run or wait for Actions during development. Every job runs on GitHub's own runners. Every push to `main` builds the programs and publishes the web configurator to the preview site. A tag `release-<version>` on a commit of `main` releases the signed programs for Windows, Linux and macOS and publishes the live site. A tag on any other commit does nothing. While the repository is private, Windows and macOS jobs run only with `vars.ACTIONS_MINUTES == 'true'`.

- **Prebuilt firmware path (DECIDED)**: per-chip prebuilt firmware + a config blob generated from YAML, so boards defined purely as data need **no compile at all**. Compile only when custom Rust is involved.
- **Browser** builds use a **CheerpX** VM. Load the provider-hosted runtime on demand and credit Leaning Technologies. The [community licence](https://cheerpx.io/docs/licensing) covers personal projects, one-person companies, FOSS and technical evaluations. Self-hosting or redistributing the runtime requires a commercial licence. Recheck terms before shipping. Follow the [cross-origin isolation requirements](https://cheerpx.io/docs/getting-started).
- **Desktop (DECIDED)**: fully contained. Nothing for the user to install (no WSL, Docker, Hyper-V features, system rustup). Leaves no mess; uninstall removes everything (toolchains, caches, VM images, registry/config).
  - Builds run **isolated in a VM** to protect users from toolchain / crate supply-chain attacks.
  - **Always use hardware virtualization when available** (Windows Hypervisor Platform / Hyper-V, macOS Hypervisor.framework, Linux KVM). Fall back to a VM without hardware virtualization when it isn't; it must still meet the compile SLA below. Detect and choose automatically; tell the user which is in use.
  - VM image ships prebaked, warm dependency builds (core, MCU crates, common drivers) so the fallback meets the SLA.
  - VM technology, image format, size budget: OPEN.
- **Compile SLA: seconds, on EVERY build path (DECIDED, hard requirement).** This includes custom Rust code, the browser (CheerpX), and the desktop fallback without hardware virtualization. The fallback is not allowed to be a slow exception; its design must meet the same SLA. Approach OPEN; options discussed:
  - Config/data-only changes need no compile: serialize the config blob (milliseconds) and send or flash it.
  - No user ever does a cold build: images ship the toolchain and every dependency prebuilt and warm (warm dependency cache); only the user's own small crate recompiles incrementally.
  - VMs resume from a snapshot, never boot; the build environment stays warm between builds while the app is open.
  - Ahead-of-time translated toolchain binaries in our own VM/image, so the no-virtualization path avoids slow instruction-by-instruction emulation.
  - Measure and report build time per path; treat a miss as a bug.
- **Cloud builds**: later, if budget allows.
- Builds stream progress to the UI; no terminal.
- Power-user path: `cargo build --release` in the personal crate builds the firmware; `cargo run --release` flashes. A Cargo subcommand for flashing is fine (it's a tool, not a generator script).

### Build packages under development

The [build matrix](../../build-check/README.md) produces checked binaries and a VIA definition. The configurator can embed them with `DITTOKEYS_BUNDLE`. Edits to settings use the native snapshot independently of compilation.

All three CTRL builds reserve a 1,984-byte first-boot slot inside the application. When explicitly selected, the app places a 1,952-byte settings snapshot into a copy of the bundled image. The 32-byte header includes the format marker, matrix and layer fingerprint, personal features and keymap digests, and a payload digest. No build or relocation is needed. Text and macros are readable in the exported file. An existing storage record takes priority, and storage errors never authorize replacing an existing configuration. Imported and custom images are ineligible for this operation.

The first custom Rust build edits the personal Game mode module. The app sends its UTF-8 source and a profile flag to a Linux worker. It accepts a bounded diagnostic or an image that passes the CTRL validator. The worker runs stock Cargo offline with a frozen dependency set and the ARM standard library. The [desktop prototype](../../build-vm/README.md) uses QEMU and a framed virtio port. The browser uses a CheerpX input directory and reads the result from a separate output directory. Both use the same [guest workspace contract](../../build-guest/README.md).

Only one tab can mount a given writable compiler disk at a time. The browser holds a Web Lock while the guest is running or warm between edits. Each build carries a random 128-bit identifier that the worker echoes in its reply. The app rejects stale, truncated or oversized output before offering firmware to save or flash.

Shipping still requires prepared toolchain images, repeatable snapshots, runtime packaging and end-to-end measurements. A host Cargo benchmark or a simulated VM process cannot establish VM build speed.

## 11. Flashing (DECIDED)

- Per-bootloader support built into the app: Drop/SAMD (SAM-BA fork, as mdloader does), STM32 ROM DFU, Sonix ISP (boot ROM 0C45:7140; enter from stock via vendor HID report), RP2040/RP2350 UF2. More via the MCU crate's declared bootloader.
- **Never require shorting pins.** Enter the bootloader from running firmware (key, or protocol command) or the stock firmware's own entry method.
- Settings survive flashing (see storage). Show steps: restart into bootloader, erase, write, verify, restart and reconnect.
- Before a first flash, warn about which stock firmware can be restored and where to get it.

The **Firmware tools** simulator uses 256 KiB of synthetic flash and one SmartEEPROM block per sector. It uses a separately selected recovery file and lets the user interrupt, restore and compare the memory contents. The exact v12 backup is recognized by SHA-256. Candidate image checks cannot authenticate code. No device erase, write or restart command is issued by the simulator.

Recovery must also work after the app closes during an update. Before erasing, persist the recovery record and verify its readback. On restart match the device's unique ID, storage geometry and protected contents before restoring. Do not require the damaged application to match the original. The offline restart test covers interrupted restoration. A checksum detects corruption but cannot authenticate a backup. Require a hardware recovery test before release.

On the CTRL, installing a shorter image can leave bytes from an older build in later erase blocks. For standalone firmware exports, preserve the exact length of QMK v12 or a byte-for-byte match to a bundled image with erased padding to the end of its last block. Verify the bytes again before saving. For other raw images retain all bytes through the last non-erased byte in the firmware region. Export length never limits the recovery record or expands the update's erase range.

The standard Windows and web apps include the experimental Drop CTRL v1 updater. Choose a compatible CTRL application or the included firmware. Windows watches for update mode while the page is open. Enumeration never opens serial ports. The browser requests permission on user action. Confirmation opens a fresh serial session and rechecks the chip identity, geometry, firmware and protected contents. Require an observable, disabled CMCC before trusting flash reads. The reference controller returned chip ID `0x60060306` and loader version `v2.20 Mar 27 2019 10:04:47 [ctrl]`. Match the complete version including the board suffix.

Bind each review to the exact firmware bytes, action, protocol and selected port. Ask for Web Serial permission once per review. Close the port during review and reopen that same handle on confirmation. If the device changes or disappears, require a fresh review. Never substitute another authorized port.

Restore review also covers the current contents of the entire readable firmware region, including partially written blocks. Recheck that snapshot and the saved record at confirmation, then compare the firmware again before writing. A change requires a new review. A delayed click can only confirm or cancel the review it came from.

Read the installed firmware automatically during review. Recognize the reference QMK v12 by its exact fingerprint or validate a compatible dittoKEYS application. Preserve every byte affected by the erase, including any old data beyond the v12 image. Export the application separately from this internal recovery record. Keep up to 64 immutable recovery records per chip in Windows local application data or persistent IndexedDB on the same origin. Only append after confirmation and verification of the currently installed application. Reuse an identical latest record. Recover from the latest record and refuse gaps, capacity limits, missing persistence or a failed readback before erase.

The experimental driver follows the [Massdrop loader](https://github.com/Massdrop/mdloader/blob/c4d56b478da8a061231d1992a263a8a1ae5873c6/mdloader_common.c) SRAM transfer model. Use Rust helpers linked at `0x20018000` with a mailbox at `0x20018040`. Verify helper bytes before execution and verify transfers in both directions. Compile the reader without erase or program operations. Only use the writer after confirmation.

Web Serial requests a 1 MiB buffer and separates the upload command, its binary payload and the following command. Limit transfers to 500 bytes and avoid exact multiples of 64. If a complete helper readback differs, make one pass over the mismatched SRAM words using the embedded helper as the sole source. Verify each repaired word and reread the entire helper before execution. Abort on any transport error or persistent mismatch. Never retry erase or program commands automatically.

Follow [QMK Toolbox’s Drop CTRL path](https://github.com/qmk/qmk_toolbox/blob/0e627f8a69bc9565a96426b0b33d39f0b938a666/src/QmkToolbox.Core/Bootloader/Impl/AtmelSamBaDevice.cs#L17-L22) through mdloader. Limit Windows serial payloads to 500 bytes. Stage consecutive 512-byte pages within a single 8 KiB erase block. Check the batch CRC-32 in SRAM before programming, verify each page locally and read back the batch on the host. Keep the first page separate until the complete pre-activation comparison passes.

On 2026-12-17 the read-only helper captured the reference complete Drop CTRL v1 application region. The installed 128,132-byte application matched a previous Native HID + VIA build byte for byte. Comparing it with QMK v12 reproduces a mismatch at `0x4000`. Keep QMK v12 as the behaviour reference and a supported fallback. Never assume it is the currently installed firmware.

The reference March 2019 CTRL returned STATUS `0x0F11`, RUNLOCK `0xFFFFFFFF` and SEESTAT `0x00030111`. There is no hardware boot-region protection on this board. Bind this configuration to the measured chip and loader, SBLK 1 and PSZ 3. Warn before confirmation. Bound every erase and write to the application from `0x4000` up to but excluding `0x38000` and respect the actual mapped end. Check each page and write the vector page last. Never unlock flash, change fuses or access SmartEEPROM backing blocks. Verify the complete mapped array before requesting restart. Require a fresh HID read to report reconnection. Check VIA-only images in VIA. A successful serial write cannot establish that the keyboard booted.

Test interruption and cold restore on separately authorized hardware with independent recovery available. The final vector write is not atomic. A torn page can cause a controller ECC error during the initial read, even during recovery. Stop on controller errors. Verify bootloader re-entry, settings preservation, enumeration, input and restore on hardware before declaring the updater hardware-qualified.

## 12. OPEN questions (decide, document, keep swappable)

- VM technology and image for desktop builds; how the fallback emulator is bundled.
- WASM component interface and runtime (future).
- Wireless (BT / 2.4 GHz) support model for the AK820 Pro radio link.
