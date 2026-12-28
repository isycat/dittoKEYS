# Drop CTRL v1 ARM comparison

This separate developer tool executes the two application images in its own [Cortex-M4 interpreter](src/cpu/mod.rs). All peripheral state lives in process memory. It never uses physical HID, USB, a debugger or a flash tool.

From the repository root in PowerShell, with the ARM target installed, run

```powershell
cargo build --locked --release --target thumbv7em-none-eabihf -p isycat
cargo build --locked --manifest-path emulator/Cargo.toml
$emu = "emulator/target/debug/ctrl-emulator.exe"
$elf = "target/thumbv7em-none-eabihf/release/isycat"
$qmk = "../keyboard-firmware/isycat/massdrop_ctrl_isycat_v12_emdash.bin"
Get-FileHash $qmk
& $emu $elf $qmk
```

The v12 reference has SHA-256 `114113B7976BADF759CDF2B97841AA05DC3FF5CCA75CA3179FF0FF7263CC78E3`. The timer, lock output and keyboard submission hooks depend on that binary. The Rust argument is the **linked ARM ELF**, which supplies the static RAM extent. An image alone runs the checks without the differential comparison.

The interpreter covers the integer and DSP instructions of ARMv7E-M in Thread mode. It has no exceptions, floating point or cycle timing. An unsupported instruction, an unmapped address or a write to read-only memory stops the run with an error. `cargo test --locked --manifest-path emulator/Cargo.toml` checks the instruction semantics.

### Replay modes

Use a fresh shell for each scenario or clear the flags between runs. Any defined flag enables that option. All comparisons require identical ordered keyboard packet bytes except `CTRL_TEXT_RELEASE`. Timing is printed separately.

```powershell
# AltGr+A, AltGr+O, temporary Num Lock and host lock feedback
$env:CTRL_EXTENDED = "1"
$env:CTRL_PORT_TWO = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_EXTENDED, Env:CTRL_PORT_TWO

# Ctrl and Alt navigation, GUI holds, Fn+G and F1, media keys, Pause taps
$env:CTRL_BEHAVIOR = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_BEHAVIOR

# Default Fn+Esc requests loader entry on press, even for a short tap.
# Use just $qmk as the only argument to test the compiled v12 alone.
$env:CTRL_BOOT_FACTORY = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_BOOT_FACTORY
$env:CTRL_BOOT_FACTORY_HOLD = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_BOOT_FACTORY_HOLD

# Default Fn+B waits for release after at least 500 ms.
$env:CTRL_BOOT_B = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_BOOT_B

# For the separate saved VIA layout only, use an ELF with transparent
# Fn+Esc. The emulator applies that same edit to v12 through simulated VIA.
$env:CTRL_BOOT_HOLD = "1"
& $emu $savedViaElf $qmk
Remove-Item Env:CTRL_BOOT_HOLD

# Hold modifiers through repeated taps and overlapping arrow presses
$env:CTRL_NAVIGATION = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_NAVIGATION

# Change modifiers mid-sequence, check right-side modifiers and return to A
$env:CTRL_NAV_RECOVERY = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_NAV_RECOVERY

# F1 with ordinary keys and AltGr, modifier restoration at Fn press
$env:CTRL_HELD = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_HELD

# S and D overlapping AltGr text output
$env:CTRL_TEXT_OVERLAP = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_TEXT_OVERLAP

# Release AltGr during v12's blocking sender. Check each image's expected
# packets and print every difference plus Right Alt timing. v12 scans S
# and D before seeing the AltGr release. Rust sees the release first.
$env:CTRL_TEXT_RELEASE = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_TEXT_RELEASE

# VIA lighting and the host Scroll Lock output (requires VIA)
$env:CTRL_LIGHTING = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_LIGHTING

# Swedish letters, em and en dashes, Right Alt fallbacks
$env:CTRL_SYMBOLS = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_SYMBOLS

# Test every populated matrix cell in isolation
$env:CTRL_MATRIX = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_MATRIX

# Hold AltGr across multiple keys, then repeat with Ctrl or Shift
$env:CTRL_ALTGR = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_ALTGR

# Supply sag, LED recovery and downstream unplug/replug
$env:CTRL_POWER = "1"
& $emu $elf $qmk
$env:CTRL_PORT_TWO = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_POWER, Env:CTRL_PORT_TWO

# USB suspend and sleep, host resume and held keys
$env:CTRL_SUSPEND = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_SUSPEND

# USB remote wake authorization and resume signaling
$env:CTRL_REMOTE = "1"
& $emu $elf
Remove-Item Env:CTRL_REMOTE

# Rust HID control requests, idle repeats, USB bus reset and eight-key rollover
$env:CTRL_HID = "1"
& $emu $elf
Remove-Item Env:CTRL_HID

# 64 presses of A with 9 ms hold and 18,137 µs between presses (requires VIA)
$env:CTRL_BENCH = "1"
& $emu $elf $qmk
$env:CTRL_TRAFFIC = "1"
& $emu $elf
Remove-Item Env:CTRL_BENCH, Env:CTRL_TRAFFIC

# 64 remapped arrow taps, with the same lighting and performance gates
$env:CTRL_BENCH = "1"
$env:CTRL_BENCH_REMAP = "1"
$env:CTRL_COMPARE = "1"
& $emu $elf $qmk
Remove-Item Env:CTRL_BENCH, Env:CTRL_BENCH_REMAP, Env:CTRL_COMPARE

# Remap A to B over native raw HID and check it before and after a cold reboot
foreach ($layout in "flash", "shared", "see") {
    $env:CTRL_STORAGE = $layout
    & $emu $elf
    if ($LASTEXITCODE) { throw "Failed on $layout" }
}
# Repeat using VIA and wait for its idle save
$env:CTRL_STORAGE = "shared"
$env:CTRL_VIA_SAVE = "1"
& $emu $elf
Remove-Item Env:CTRL_VIA_SAVE

# Upload slot 0, bind it to A and verify its reports on both boots
$env:CTRL_VIA_MACRO = "1"
& $emu $elf
Remove-Item Env:CTRL_STORAGE, Env:CTRL_VIA_MACRO

# Use the native-only and VIA-only ELFs from the same build-check bundle.
# Persist in one protocol, then boot the other image on the same journal.
$env:CTRL_STORAGE = "shared"
$env:CTRL_REBOOT_ELF = "$bundle/via/isycat.elf"
& $emu "$bundle/native/isycat.elf"
$env:CTRL_VIA_SAVE = "1"
$env:CTRL_REBOOT_ELF = "$bundle/native/isycat.elf"
& $emu "$bundle/via/isycat.elf"
Remove-Item Env:CTRL_REBOOT_ELF, Env:CTRL_STORAGE, Env:CTRL_VIA_SAVE

# Test the saved layout through both interfaces on the combined build.
# Use "native" or "via" with the corresponding single-protocol build.
$env:CTRL_STORAGE = "shared"
$env:CTRL_VIA_EXPORT = "../keyboard-firmware/isycat/drop_ctrl_v1_isycat.layout.json"
foreach ($route in "both-native", "both-via") {
    $env:CTRL_LIVE_LAYOUT = $route
    & $emu "$bundle/both/isycat.elf" $qmk
}
Remove-Item Env:CTRL_STORAGE, Env:CTRL_VIA_EXPORT, Env:CTRL_LIVE_LAYOUT
```

The saved-layout replay uses the configurator importer when `CTRL_VIA_EXPORT` is set. Build-check discovers a local VIA export beside the v12 binary. Without the file, the replay reconstructs the same matrix and checks the pinned digest. In both cases it sends a transparent Fn+Esc override to the v12 callback and reads back all 352 original cells. The Rust host transfers all 440 translated cells plus brightness, speed and tap timings, checks each enabled interface, then repeats the reads on a cold boot with only the simulated NVM preserved. It also checks malformed writes, disabled interfaces and the native commit guard after a concurrent VIA edit. Fn+Esc and A must emit the same press and release reports in both images. This covers firmware packets and layout translation. It does not exercise a physical USB transport or an OS device chooser.

- The default trace covers A, Caps, F1, Home, Ctrl+Left, Alt+Left, AltGr+S, a GUI tap and Fn+P. Set `CTRL_TRACE=1` for timestamped packets on the default or extended trace. Set `CTRL_FRAME_US` to an integer from 0 to 999 to shift both hosts' frame phase.
- The boot traces default to the June 2018 version string. They check the SRAM cookie and reset key, then stop at the system reset request. Add `CTRL_BOOT_MARCH=1` to any boot trace to place the observed March 2019 `[ctrl]` version string at the address checked for the June marker. This checks watchdog configuration, synchronization and the absence of the June cookie and system reset request. It stops at watchdog enable. Neither mode runs a loader or verifies actual reset or USB re-enumeration. The v12 firmware adds about 250 ms of shutdown delay. Rust requests reset immediately after debounce. The Fn+B traces check 30, 470 and 560 ms presses, with reset only on the final release.
- Set `CTRL_EXPECT_PROTOCOL` to `native`, `via` or `both` on the default trace to verify the exact interfaces in the Rust image. This checks the native handshake against the configurator's layout and protocol versions. Single-protocol builds must reject reads and a write request for the disabled protocol with `0xff`. The build-check replay sets this option on all three baselines.
- `CTRL_BEHAVIOR` checks all 119 LEDs against the personal dark profile with lavender Esc and blue F1 in game mode, or the factory horizontal gradient with green F1. The emulator reads the LED positions from the v12 binary to validate the board description. Set `CTRL_TRACE=1` to print the timestamp, driver index and 192 PWM bytes per page.
- `CTRL_BENCH` and `CTRL_LIGHTING` use the first 100 ms for eight VIA setup packets to select the full-brightness horizontal gradient and clear paint. A brightness write of 255 on v12 yields a peak PWM value of 253. The v12 script therefore reads and verifies the factory brightness of 255 while Rust receives a write of 255. The benchmark excludes setup from scan and page counts. It infers phase from Esc and F2, checks speed and verifies all 119 RGB triplets in every complete measured frame.
- `CTRL_LIGHTING` delivers 39 VIA reports through the Rust endpoint banks and the v12 raw HID receive callback. The v12 path checks the response buffer before USB transmission. It does not model USB acknowledgements. Tests cover all four zones, Scroll Lock over Off, painting A without typing, paint visibility and underglow modes. The final sequence sets the reference solid effect at zero brightness, paints Esc and asserts exact RGB values for Esc, Scroll Lock and the F1 indicator after the host enables Num Lock.
- `CTRL_SYMBOLS` checks the Swedish letter presets, their bracket, semicolon and quote aliases, both dashes, and Right Alt fallbacks. Together with `CTRL_EXTENDED` it covers all seven AltGr text bindings with and without Shift.
- The behavior trace checks keyboard reports and 14 consumer usages. It decodes the v12 extra-key report ID 4 and the Rust dedicated consumer interface separately. The timestamps reflect firmware submission to each class.
- The HID trace switches to NKRO with Fn+N, holds Shift and eight letter keys, and checks the bitmap through both the interrupt endpoint and GET_REPORT. It requests boot protocol while A is down and verifies that the NKRO report clears before A is sent on the boot interface. It then returns to report protocol and checks another press and release.
- `CTRL_PORT_TWO` exchanges the ADC readings for CC1 and CC2. The test decodes the GPIO or SPI shift register, checks the port selection, hub reset, final power state and all 272 hub writes.
- `CTRL_SUSPEND` drives the SAMD51 USB state through L2 suspend and L1 sleep. The host initiates both resumes. A is released and S tapped while suspended. D is held through the second resume. The test checks the LED shutdown line, wake delays and all six reports. `CTRL_HID` separately resets and re-enumerates the Rust device while A is down.
- `CTRL_REMOTE` checks the Rust configuration descriptor and sends GET_STATUS, SET_FEATURE and CLEAR_FEATURE to endpoint zero. It observes upstream resume requests in CTRLB. The simulated host takes over signaling after 2 ms and finishes 20 ms later. A held key, a 3 ms bounce, a press after permission is revoked and a press in L1 sleep must all leave the bus asleep.
- `CTRL_POWER` injects a 30 ms dip from 2600 to 2100 ADC counts, then a 1.85 s drop to 2350. Each image must shut down the LEDs, wait for 20 healthy samples, recover both driver currents, reduce them again during the prolonged drop and cut downstream power until the simulated cable is unplugged and reinserted. Set `CTRL_TRACE` for timestamped current register changes.
- Native and VIA settings tests require the corresponding firmware feature. The simulated flash layouts use zero or one reserved SmartEEPROM block per sector. The `see` layout maps an 8 KiB virtual window and guards the first 1 KiB. Writes are checked for destination, sequence and command. Delays default to zero. The reboot reuses only the resulting storage bytes.
- The native replay compares the document directory, hashes, start and end chunks against the five YAML files in the emulator checkout. Build both artifacts from the same revision. It requests status during each staged upload, checks rejection of a stale settings digest, then resends against the original snapshot.
- The VIA macro replay checks that guarded multi-packet writes stay hidden until committed, reads back both slots, then verifies Ctrl+C, a 17 ms delay and the text `Ab` from the physical A switch.
- The Rust USB model exercises endpoint banks, enumeration, host lock output, raw HID and per-frame IN completion. The v12 path supplies the same polling delay via its class busy flag and updates the class lock bytes. Its USB stack itself is outside the comparison. The traffic run sends 644 raw HID requests to the Rust image after lighting setup. The firmware in v12 has no equivalent configurator traffic.

### Storage stalls and recovery

These example delays are synthetic. Each value is in whole microseconds per operation. Use the same ARM ELF for both protocols. For the native transaction, omit `CTRL_VIA_SAVE`.

```powershell
$env:CTRL_VIA_SAVE = "1"
$env:CTRL_STORAGE = "shared"
$env:CTRL_NVM_PAGE_US = "500"
& $emu $elf

# Fill the journal first so the next save needs an erase
$env:CTRL_NVM_ERASE_US = "12000"
& $emu $elf
Remove-Item Env:CTRL_NVM_PAGE_US, Env:CTRL_NVM_ERASE_US

$env:CTRL_STORAGE = "see"
$env:CTRL_NVM_WORD_US = "8"
$env:CTRL_NVM_FLUSH_US = "1500"
& $emu $elf
Remove-Item Env:CTRL_NVM_WORD_US, Env:CTRL_NVM_FLUSH_US, Env:CTRL_STORAGE, Env:CTRL_VIA_SAVE
```

In the A-to-B settings test, the controller holds STATUS.READY low during page programming or block erasure, or SEESTAT.BUSY high for each changed SmartEEPROM word or flush. The ARM image executes its own polling loop. The switch closes 1 µs after the first delayed operation begins and stays closed through the delay budget plus 25 ms. The run reports the longest scan gap and modeled host press and release latency. A press overlapping a native commit can resolve to the previous or new binding depending on debounce timing. A fresh press after acknowledgement and another after a cold reboot must both emit B and release it. VIA applies the binding before its idle save, so both presses must use B.

The host requires a full slot readback before the native commit reply. A positive erase delay starts with eight valid A-to-C records. The test protects the newest block and separately boots from each incomplete prefix of the four replacement pages after erasure. Each boot must still produce C without rewriting storage. This checks recovery at page boundaries only. The model does not simulate torn bits within a page, brownouts, instruction fetch stalls, real erase durations or SmartEEPROM wear leveling.

### Packed CTRL row timing

Run this diagnostic with one Rust ELF in a fresh shell. The default
scenarios continue to latch key inputs at row selection. Here the emulator
updates the active-low column bits at the firmware's PA.IN read. It checks
the order PB04–09, PA10–11, PB10–12 and requires each OUTCLR to be followed
by one PA.IN read and the matching OUTSET. Every measured read must follow
OUTCLR by at least 10 µs. The check starts with the first full-speed scan.
The timed stop may leave the last row or scan incomplete.

```powershell
$env:CTRL_SETTLE = "1"
$env:CTRL_MATRIX = "1"
& $emu $elf
Remove-Item Env:CTRL_MATRIX
$env:CTRL_BENCH = "1"
$env:CTRL_TRAFFIC = "1"
& $emu $elf
Remove-Item Env:CTRL_SETTLE, Env:CTRL_BENCH, Env:CTRL_TRAFFIC
```

The minimum, median, p99 and maximum OUTCLR-to-IN intervals use the
instruction clock before rounding to microseconds. The check models
the programmed wait. Physical propagation and contact bounce still need
board measurements. Do not mix this trace with `CTRL_EDGE_SWEEP`, which
uses the original row-selection convention for both images.

Benchmarks also report PWM frame spacing at median, p99 and maximum.
The second LED driver's equal-length DMA transfers mark successive full
frames. Spacing excludes setup and includes delays during HID processing.

### Balanced edge timing sweep

Use the combined ARM ELF, the original v12 application and a clean shell
with the variables from the first example. Keep the 5 ms debounce setting
in the linked image. This additional diagnostic runs all four USB phases
internally. Leave `CTRL_FRAME_US` and `CTRL_TRAFFIC` unset.

```powershell
$env:CTRL_BENCH = "1"
foreach ($load in "idle", "via") {
    $env:CTRL_EDGE_SWEEP = $load
    & $emu $elf $qmk
    if ($LASTEXITCODE) { throw "A sweep failed" }
    $env:CTRL_BENCH_REMAP = "1"
    & $emu $elf $qmk
    if ($LASTEXITCODE) { throw "Remap sweep failed" }
    Remove-Item Env:CTRL_BENCH_REMAP
}
Remove-Item Env:CTRL_BENCH, Env:CTRL_EDGE_SWEEP
```

For each group of 16 taps, the sweep uses the original millisecond of each
press and moves the sub-millisecond offset to the center of a different
sixteenth of the tick. It preserves the hold duration and physical modifier
sequence. Each image sees the same 64 taps at each USB frame offset of
0, 250, 500 and 750 µs. The sweep checks equal coverage of all 16 timer
bins, every HID packet, gradient and frame workload. It counts faster,
equal and slower deliveries for 256 matched presses and 256 releases.
The pooled median, p95 and maximum summarize the distribution. Setting
`CTRL_COMPARE=1` requires all original strict comparisons to pass at every
phase. A tie still misses the gate. Without it, the sweep lists misses
and enforces the correctness and workload checks.

Both modes run the usual lighting setup. After setup, `idle` sends no
configuration traffic. In `via`, each tap triggers a 28-byte read of the
first 14 base-layer keycodes on the first USB frame at least 4 ms after
the edge. Both images must return the same complete 32-byte reply.
The Rust image polls its emulated USB endpoints. The v12 path invokes
its original raw HID callback at the scheduled frame and inspects the
response buffer on return. The reported service interval ends there or
at Rust's IN submission. It excludes host acknowledgement and the v12
USB interrupt wrapper. The older `CTRL_TRAFFIC` exercises a different
mix including native requests on Rust.

The timing breakdown separates the wait for the modeled row strobe, time
to the first submitted keyboard packet, extra remap packets and the wait
for USB delivery of the target report. A first submission within 5 ms of
the strobe fails the Rust sweep. The v12 millisecond counter can produce
shorter elapsed intervals depending on tick alignment. Those measurements
remain in the results. The before/on/after counts use the first USB poll
after the row observation plus 5 ms as a diagnostic bound. Neither the
debounce code nor the measured latencies are adjusted.

The remap sweep also computes three optimistic arrival times for each
target report. The first assumes instantaneous sensing and 5 ms stability.
The second includes the observed row wait. The third uses the measured
submission time of the first packet. Each adds one 1 ms host poll per
preceding keyboard packet. These estimates omit deliberate waits between
packets, including the F22 hold. They describe the earliest possible
arrival with the same packet order. The actual timings still determine
every comparison.

Within each phase the report groups taps by their first F22 suppression,
other first press, change of direction or repeat. A second breakdown
groups the same taps by held modifiers. Counts compare corresponding
host arrivals. A few faster packets need not change a percentile.
The 64-tap sweep uses sorted samples 33 and 61 for the median and p95.
The reported shortfall counts how many more samples would have to arrive
strictly below each v12 time to pass. For example, with 16 equally
represented USB offsets the best release median at a full 5 ms debounce
is 5,532 µs. Only 32 of 64 ideal releases fall below that value. If v12
achieves that median, a tie is the best possible result under this model.

### Interpreting timing

`CTRL_BENCH_REMAP` adds four holds to the benchmark. Each of Alt, Ctrl, Ctrl+Alt and Ctrl+Shift remains down through four repetitions of Left, Left, Right, Right. The 16 ms taps begin 28,137 µs apart within a group. Latency ends at the report containing the transformed usage or its release. The full packet comparison also checks every intermediate modifier and F22 report. With both images supplied, `CTRL_COMPARE` requires lower scan instruction counts at median and p99 and lower modeled host press and release times at median and p95.

The remap comparison also checks that each driver on both images stays within 5% of the 100 fps target and that the difference between images stays within the same tolerance. Rust must produce at least as many frames as v12. The timing report prints the slowest transformed press and its intermediate keyboard packets, including submission and host arrival times. Shift `CTRL_FRAME_US` to test how often the USB frame boundary changes the outcome. A passing run covers only that phase and build.

`CTRL_REBOOT_ELF` selects a second ARM image and switches protocols after a keymap save. The host checks both the physical A switch and its new B binding through VIA or a fresh native snapshot with verified digest. No write is allowed on the second boot.

Startup runs at an accelerated rate until the LED shutdown line is released and the scanner has strobed row zero at least 24 times. Each subsequent emulated instruction costs two assumed core cycles at 120 MHz for Rust and 48 MHz for v12. An instruction skipped by its IT block costs nothing in this model. LED bus transactions use a 580 kHz clock model. The scanner sees the same active-low inputs. The benchmark reports instruction counts between row-zero strobes, time to firmware submission, then time to the next modeled 1 ms host poll. The minimum stack pointer covers the executed paths only.

These measurements guide optimization. Actual flash and bus stalls, USB interrupt latency, switch bounce, power integrity, oscillator startup and flash programming behavior require board-level validation.
