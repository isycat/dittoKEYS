# AK820 Pro wireless keyboard interface

This standalone `no_std` Rust library runs on the keyboard side of the CH582F link. It uses the local `keyboard-core` report and typing engines without an allocator. A board HAL, Sonix firmware image, LCD, VIA integration and hardware validation remain separate work.

## Board definition

[board.yaml](board.yaml), [hardware_layout.yaml](hardware_layout.yaml) and [keymap.yaml](keymap.yaml) feed the shared `keyboard-config` generator. The `board` module exposes these documents, the compiled map, pin assignments and the two LCD configurations. The layout has 82 switches on a 6 × 15 matrix. The knob push has no RGB LED. The 81 remaining switches share their columns with the LED driver. Each LED row lists the pins in red, blue, green order.

The two reference VIA definitions agree on all key positions and widths. The bottom three arrows start at 13.25u, 14.25u and 15.25u, a quarter unit farther right than the upstream physical layout. The reference geometry takes precedence. The RGB effect coordinates come from the upstream board definition.

Both panel revisions share the same GPIO and SPI0 wiring. The [LCD driver](https://raw.githubusercontent.com/fpb/qmk_firmware/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/graphics/lcd_bus.c) uses MADCTL 0xA8 on v1 and 0x68 with inversion enabled on v2. The [display driver](https://raw.githubusercontent.com/fpb/qmk_firmware/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/graphics/display.c) identifies A16 as the backlight. Compare the command sequences in the reference binaries before changing either variant. The LCD revision cannot be inferred from the common USB identity. The board file omits unconfirmed UART and SPI1 data pins.

The shared map inserts AltGr after Base. The reference test removes this layer and translates momentary Fn layer numbers back to their QMK indices before comparing all 360 bindings, including empty cells. The test also checks the encoder tables and both LCD initialization sequences. To run it, set `AK820_REFERENCE` to the reference local AK820 Pro reference directory and run the following command from the repo root.

```powershell
cargo test --manifest-path ak820-pro/Cargo.toml --offline --locked --features via -- --include-ignored
```

## Offline VIA keymap translation

The optional `via` feature exposes generated layout data for geometry checks. Keep using the reference VIA definition for their current firmware. This crate provides an offline adapter for keymap and knob edits. It does not open a device, persist changes or implement the lighting and settings menus.

`legacy::WireMap::from_bytes` validates a 720-byte matrix and a 16-byte encoder table in big-endian QMK storage order. Each encoder pair stores clockwise first. VIA packets address direction 0 for counterclockwise and 1 for clockwise. Use `packet` to read or edit a staged map, then `apply` to copy its four layers into an editor map and turns array. A rejected packet leaves the staged map unchanged. `WireMap::export` converts editor settings back to the same wire order.

The AltGr layer, its parent and its encoder bindings stay in the editor when importing or resetting a legacy map. Keep a separate editor copy to preserve them across sessions. Export rejects direct references to AltGr, changed parent relationships on the four exported layers, text actions on those layers, unused matrix switches with assigned actions and unsupported codes. Wire layer targets are translated even inside layer-tap and layer-modifier actions.

The reference 27 actions use 0x7E00 through 0x7E1A in YAML and on the wire. The compiled editor map relocates these to 0x7F00 through 0x7F1A. For example, legacy 0x7E11 means animation toggle while editor 0x7E11 is a text slot. Always use `legacy::decode` and `legacy::encode` to cross that boundary.

## Shared USB, Bluetooth and dongle dispatcher

Construct `Dispatcher` with the first debounced panel sample, actual knob levels, remembered slot and host text timing. Supply further panel samples with `set_panel`. Read `panel()` for platform and charge state. During a handover `status()` still describes the outgoing radio route until its releases have drained.

Feed debounced matrix edges to `shortcut` with the active keymap's Fn, Swedish AltGr and Shift state. It consumes Fn+Q/W/E/R/P, the knob push and Swedish A/O/E combinations. Feed other keys to the keymap and submit each resulting complete `Report` through `report`. The caller decides when ordinary Right Alt enables the Swedish shortcuts. Feed quadrature samples to `knob`, or submit a remapped usage with `tap`. On backpressure retry the same input before later inputs. The 32-entry queue stores each typed character once and reserves two entries for a knob turn.

On Windows the first knob press starts a 300 ms timer and reserves both edges of a consumer report. A second press inside the window immediately queues Next Track. Otherwise the timer queues Play/Pause even if the switch is still down. The pulse survives reconnection to the same host. Changing transport or Bluetooth profile cancels it. Set the window with `set_play_next_window` using the reference VIA units of 10 ms and range of 10 through 100. Fn and Mac knob presses send Mute immediately and release it on switch up. The optional reference test checks the default timing and gesture branches in all four owner binaries.

Call `receive` for UART bytes and transmit acknowledgements as described below. Call `poll` with the USB lock bits and separate USB and UART callbacks. Accept each output in full or return false. Wireless input waits for connection and uses the radio's lock bits. Changing hosts discards unsent input and cancels typing. Held keys stay suppressed until released. The outgoing host gets releases before selection. Signal a real USB detach with `usb_detached` so a missing endpoint cannot block the switch. An expired final radio release is retried on the same host. An outgoing host can still miss a release if its link fails through the retry window. Check `Transmission::Expired` in the caller.

The dispatcher tests feed ten AltGr+A presses during Bluetooth reconnection and compare all 100 generated keyboard reports after reconnection with Num Lock on. Separate tests exercise borrowing and restoring Num Lock over USB and changing hosts during an Alt code. These tests run without physical devices.

## Direct radio integration

1. Configure UART2 for 115200 baud, 8N1, full duplex. Construct `Radio::new(Slot::from_profile(saved_byte), now_ms)` and pass the debounced slider position to `mode`. Save `status().slot.profile()` only when the selected Bluetooth slot changes. The reference stores ASCII digits 1 through 3. Other values default to slot 1. USB and dongle modes retain that choice.
2. Map Fn+Q/W/E to `Button::Select` for slots One/Two/Three, Fn+P to `Button::Pair` and Fn+R to `Button::Dongle`. Feed both edges to `button`. Slot selection takes effect on press. Release after the configured hold requests pairing on the current slot. The default is 1000 ms.
3. Pass every incoming byte to `receive`. Send its optional three-byte reply directly before another queued transmission. The sliding parser accepts fragmented status packets and resynchronizes after corrupt bytes. Battery and acknowledgements alone cannot establish connection state. A valid host LED update after three seconds of linking can recover a missed connection event.
4. Submit six-key keyboard and little-endian consumer reports, including releases. The queue holds 23 frames including the one awaiting acknowledgement. Retry a full queue with the same report before accepting another. Both report types remain available during reconnection. During temporary same-slot reselection, wait for the intended profile before sending input. Mode and profile changes discard unsent reports to prevent typing on the next host.
5. Call `poll` regularly with a wrapping millisecond counter. Its callback must accept an entire frame or none. Check `Transmission::Expired` and reconcile the current key state if necessary. The module's acknowledgement carries no sequence number and cannot prove delivery to the paired computer. The driver reports backpressure to the caller so scanning can continue.

`Radio::timing` exposes the retry, hold, status and battery polling intervals. The queue retries after 10 ms, up to eight times by default. A cold radio gets a fresh selection every 500 ms until its first acknowledgement. A live radio handles reconnection itself.

## Switches, charging and knob

Pass one debounced port B sample to `Panel::from_port_b`. The inputs use pull-ups. Feed `panel.mode` into `Radio::mode` and use `panel.platform` to choose a keymap. B1 low selects Windows. B12 low selects Bluetooth, including when both contacts are asserted. B13 low alone selects the dongle. Both high select USB. Drive the B18 indicator from `panel.charging`, true when B16 is low and B17 is high. The radio reports battery percentage separately even in USB mode.

Initialize `Knob::new(b2, a10)` with the actual levels and pass each subsequent sample to `sample` in the same order. Each two net edges produce one turn. The default mapping uses clockwise for volume up and counterclockwise for volume down on all four layers. Route `turn.default_usage()` or the user's replacement through `Radio::consumer_tap` when wireless. A full queue rejects the entire tap so the caller can retry both edges together. The knob push switch is a separate matrix key at row 0, column 14. The default Windows base layer assigns Play / Next. Fn and Mac layers assign Mute. Route USB input to the wired host instead.

Pin and direction references include the [board definition](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/keyboard.json), [charge pins](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/config.h), [VIA keymap](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/keymaps/via/keymap.c), [switch sampling](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/quantum/dip_switch.c) and [quadrature driver](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/drivers/encoder/encoder_quadrature.c).

## References and limits

The protocol facts and test vectors come from the [CH582F driver](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c), its [profile definitions](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.h) and the [board controls](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/ak820pro.c) in fpb/qmk_firmware at commit `2ba355b9727ef487d78e8096324edd858906c32c`. The library is an independent Rust implementation. No third-party code or display assets are bundled.

The reference [AK820 Pro notes](../../keyboard-firmware/ak820-pro/FLASHING.md) identify Fn+Q pairing and ten rapid AltGr+A presses after reconnect as checks. The [VIA definition](../../keyboard-firmware/ak820-pro/ak820_pro_isycat.json) and LCD-v1 and LCD-v2 binaries reside alongside those notes in the sibling keyboard-firmware checkout. Tests use synthetic UART frames and pin levels. The Alt+0229 burst test verifies report order, including repeated keypad digits and releases. Actual pairing, radio delivery, electrical behavior, Num Lock and text output still require the board and a host.

Run from the dittoKEYS root.

```powershell
cargo test --offline --locked --manifest-path ak820-pro/Cargo.toml
cargo clippy --offline --locked --manifest-path ak820-pro/Cargo.toml --all-targets -- -D warnings
```
