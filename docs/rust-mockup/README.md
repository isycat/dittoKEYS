# Rust firmware mockup

Five crates, built on a core crate that is assumed to already exist (called
`keyboard-core` here). Nothing compiles yet, because that core is assumed.

```
isycat/            my firmware: my keymap and all my custom features (not published)
      │ uses
drop-ctrl-v1/      the CTRL as any owner would get it: hardware, layout, LEDs, stock keymap
      │ uses
      ├── samd51j18a/    the MCU: atsamd-hal + usb-device mapped onto the core
      ├── is31fl3733/    LED driver chip (two on the CTRL), any board can use it
      └── usb2422/       USB hub chip, any board can use it
      │ (samd51j18a and is31fl3733 implement core traits)
keyboard-core      (assumed) keymap, layers, tap dance, tap/hold, remaps,
                   Alt-code typing, HID, settings, lighting, VIA / native protocol
```

The core traits these crates use: `Matrix`, `Leds`, `Storage`, `HidLink`,
`Clock`, `Bootloader` (implemented by the MCU crate), and `Behaviour` (the
hook for custom code, used by the CTRL crate for its hardware and by isycat
for game mode).

## samd51j18a/ (the CTRL's MCU)

`usb.rs` USB HID and raw HID, with the reply queue that fixes the dropped VIA
replies. `matrix.rs` key scanning. `storage.rs` SmartEEPROM with a flash
fallback. `i2c.rs` DMA I2C so LED frames don't stall scanning. `bootloader.rs`
Drop bootloader jump. `time.rs`, `adc.rs`, `spi.rs`, `clocks.rs`.

## is31fl3733/ and usb2422/

Generic chip drivers on embedded-hal I2C. They know nothing about the CTRL:
the board passes addresses, the LED map and hub settings.

## drop-ctrl-v1/ (publishable, nothing personal)

- `board.yaml`: pins, buses, USB ids, and the settings for the two chip
  crates (LED driver addresses and current limit, hub ids).
- `hardware_layout.yaml`: 87 keys and 32 underglow LEDs with matrix position and LED
  wiring (generated from the real QMK data).
- `keymap.yaml`: Drop's stock keymap.
- `features.yaml`: what every CTRL gets: lighting zones with a real off,
  optional Caps Lock and Scroll Lock indicators (off by default), USB settings.
- `src/power.rs`: USB-C port switching, extra port, 5 V power limit.

It is a library. It doesn't build firmware on its own: a firmware crate
picks it as its board and keeps or replaces the stock keymap.

## isycat/ (my firmware, depends on drop-ctrl-v1)

- `keymap.yaml`: my keymap (replaces the stock one).
- `features.yaml`: my features, layered on top of the board's.
- `src/game_mode.rs`: game mode, the only part that needs code.
- `src/main.rs`: one `firmware!` call that builds the board + my YAML + game mode.

`cargo build --release` in `isycat/` builds the firmware, `cargo run --release`
flashes it with mdloader, and the VIA JSON is exported from the same YAML. No
generator scripts.

## Layers and typing text

- Every layer names its **parent**. A transparent key falls through to the
  parent, then its parent, down to base. The firmware follows that chain, so a
  layer behaves the same however it was switched on.
- **AltGr is a layer** (Right Alt held), right after base. Keys it doesn't list
  act as normal AltGr combos, and a lone tap of Right Alt sends nothing.
- **Type text is an ordinary action**: `{ type: å, shift: Å }` on any key in
  any layer, with any text the user pastes in. The core types each character
  with the best method that works on the host, with no OS layout. The Swedish
  letters, dashes and ¿ ¡ are just presets the app offers.

## Where each current CTRL feature lives

| Feature | Where |
|---|---|
| My keymap (F24 on Caps, TH1 on Win, AltGr key, Fn layer, Fn+Esc bootloader) | `isycat/keymap.yaml` |
| Nav remaps (PgUp/PgDn, Home/End, Ctrl/Alt+[Shift]+←/→, Ctrl+Alt+←/→), each toggleable, F22 Alt mask | `isycat/features.yaml` `remaps` |
| Pause tap dance (Play / Next) | `isycat/features.yaml` `tap_dance` |
| AltGr layer (right after base): å ä ö (also on `[ ; '`), em/en dash, ¿ ¡ | `isycat/keymap.yaml` `altgr` layer, using `type:` keys |
| Typing text, hardened Alt codes (wait for host Num Lock, restore after 0.4 s) | `isycat/features.yaml` `type_text` |
| Tap/Hold 1-4 (TH1: Win / Alt+F23) | `isycat/features.yaml` `tap_hold` |
| Scroll Lock mic LED: on, red, shows in zone Off | `isycat/features.yaml` (turns on the board's indicator) |
| Underglow modes, per-key paint + palette | `isycat/features.yaml` `lighting` |
| Game mode (Num Lock, Fn+G, F1 swap, F1 light) | `isycat/src/game_mode.rs` |
| VIA custom menus (Tweaks, Game mode) | `isycat/features.yaml` `menus` |
| Lighting zones with a real off, lock indicators as options | `drop-ctrl-v1/features.yaml` |
| USB extra port, power limit (Fn+U / Fn+I with Ctrl+Shift) | `drop-ctrl-v1/src/power.rs` |
| Raw HID dropped replies | `samd51j18a/src/usb.rs` |
| `VIA_EEPROM_MAGIC_DATE`, padding bytes, byte migrations | gone: settings saved by name with a schema version |

Stays on the PC: the fullscreen check that flips Num Lock, and the mic mute itself.
