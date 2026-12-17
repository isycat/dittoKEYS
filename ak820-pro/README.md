# AK820 Pro wireless keyboard interface

This standalone `no_std` Rust library runs on the keyboard side of the CH582F link. It has no dependencies, allocator, radio firmware or hardware access. It implements the UART protocol and mode and pairing controls. A board HAL, Sonix firmware image, LCD, VIA integration and hardware validation remain separate work.

## Integration

1. Configure UART2 for 115200 baud, 8N1, full duplex. Construct `Radio::new(remembered_slot, now_ms)` and pass the debounced slider position to `mode`. Save `status().slot` when the selected Bluetooth slot changes. USB and dongle modes retain that choice.
2. Map Fn+Q/W/E to `Button::Select` for slots One/Two/Three, Fn+P to `Button::Pair` and Fn+R to `Button::Dongle`. Feed both edges to `button`. Slot selection takes effect on press. Release after the configured hold requests pairing on the current slot. The default is 1000 ms.
3. Pass every incoming byte to `receive`. Send its optional three-byte reply directly before another queued transmission. The sliding parser accepts fragmented status packets and resynchronizes after corrupt bytes. Battery and acknowledgements alone cannot establish connection state. A valid host LED update after three seconds of linking can recover a missed connection event.
4. Submit six-key keyboard and little-endian consumer reports, including releases. The queue holds 23 frames including the one awaiting acknowledgement. Retry a full queue with the same report before accepting another. Both report types remain available during reconnection. During temporary same-slot reselection, wait for the intended profile before sending input. Mode and profile changes discard unsent reports to prevent typing on the next host.
5. Call `poll` regularly with a wrapping millisecond counter. Its callback must accept an entire frame or none. Check `Transmission::Expired` and reconcile the current key state if necessary. The module's acknowledgement carries no sequence number and cannot prove delivery to the paired computer. The driver reports backpressure to the caller so scanning can continue.

`Radio::timing` exposes the retry, hold, status and battery polling intervals. The queue retries after 10 ms, up to eight times by default. A cold radio gets a fresh selection every 500 ms until its first acknowledgement. A live radio handles reconnection itself.

## References and limits

The protocol facts and test vectors come from the [CH582F driver](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c), its [profile definitions](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.h) and the [board controls](https://github.com/fpb/qmk_firmware/blob/2ba355b9727ef487d78e8096324edd858906c32c/keyboards/a_jazz/ak820pro/ak820pro.c) in fpb/qmk_firmware at commit `2ba355b9727ef487d78e8096324edd858906c32c`. The library is an independent Rust implementation. No third-party code or display assets are bundled.

The owner's [AK820 Pro notes](../../keyboard-firmware/ak820-pro/FLASHING.md) identify Fn+Q pairing and ten rapid AltGr+A presses after reconnect as checks. The [VIA definition](../../keyboard-firmware/ak820-pro/ak820_pro_isycat.json) and LCD-v1 and LCD-v2 binaries reside alongside those notes in the sibling keyboard-firmware checkout. The tests use synthetic UART input only. The Alt+0229 burst test verifies report order, including repeated keypad digits and releases. Actual pairing, radio delivery, Num Lock and text output still require the board and a host.

Run from the dittoKEYS root.

```powershell
cargo test --offline --locked --manifest-path ak820-pro/Cargo.toml
cargo clippy --offline --locked --manifest-path ak820-pro/Cargo.toml --all-targets -- -D warnings
```
