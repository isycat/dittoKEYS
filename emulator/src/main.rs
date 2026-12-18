//! Offline Cortex-M image comparison. No device I/O.
mod altgr;
mod behavior;
mod bench;
mod boot;
mod elf;
mod held;
mod hid;
mod led;
mod lighting;
mod live;
mod matrix;
mod navigation;
mod peripherals;
mod power;
mod pwm;
mod remote;
mod settle;
mod storage;
mod suspend;
mod sweep;
mod symbols;
mod text_overlap;
mod transfer;
mod usb;
// The importer's unit tests depend on other app modules and run in the
// configurator crate. Exercise its production path in the replay executable.
#[cfg(not(test))]
#[path = "../../configurator/src/via_layout.rs"]
mod via_layout;
mod via_macro;
use std::{env, ffi::OsStr, fs};
use unicorn_engine::{
    RegisterARM as Reg, Unicorn,
    unicorn_const::{Arch, HookType, MemType, Mode, Permission},
};
type Cpu<'a> = Unicorn<'a, Machine>;
type Packet = [u8; 8];

// Matrix position and half-open press time in milliseconds from the same
// (post-initialization) epoch for both firmwares.
const TRACE: &[(u32, u64, u64)] = &[
    (25, 10, 26),  // A
    (24, 35, 51),  // Caps → F24
    (1, 60, 76),   // F1 → Alt+F23
    (63, 85, 101), // Home
    (40, 110, 150),
    (84, 122, 138), // Ctrl+Left
    (42, 160, 200),
    (84, 172, 188), // Alt+Left
    (44, 210, 250),
    (26, 222, 238), // AltGr+S
    (41, 260, 280), // tap Left GUI
    (45, 290, 330),
    (66, 302, 318), // Fn+P
];
const TEXT: &[(u32, u64, u64)] = &[
    (44, 350, 495), // AltGr
    (25, 368, 396), // å
    (65, 449, 480), // ö
];
const WARMUP_SCANS: usize = 24;
#[derive(Clone, Copy, PartialEq, Default)]
enum Scenario {
    #[default]
    Basic,
    Extended,
    Behavior,
    Navigation,
    Recovery,
    Held,
    TextOverlap,
    TextRelease,
    Bench,
    Symbols,
    BootHold,
    BootB,
    BootFactory,
    BootFactoryHold,
    Matrix,
    AltGr,
    Power,
    Lighting,
    Suspend,
    Remote,
    Hid,
}
impl Scenario {
    fn boot(self) -> bool {
        matches!(
            self,
            Self::BootHold | Self::BootB | Self::BootFactory | Self::BootFactoryHold
        )
    }

    fn selected() -> Self {
        let mut active = Self::Basic;
        for (flag, scenario) in [
            ("CTRL_EXTENDED", Self::Extended),
            ("CTRL_BEHAVIOR", Self::Behavior),
            ("CTRL_NAVIGATION", Self::Navigation),
            ("CTRL_NAV_RECOVERY", Self::Recovery),
            ("CTRL_HELD", Self::Held),
            ("CTRL_TEXT_OVERLAP", Self::TextOverlap),
            ("CTRL_TEXT_RELEASE", Self::TextRelease),
            ("CTRL_BENCH", Self::Bench),
            ("CTRL_BOOT_HOLD", Self::BootHold),
            ("CTRL_BOOT_B", Self::BootB),
            ("CTRL_BOOT_FACTORY", Self::BootFactory),
            ("CTRL_BOOT_FACTORY_HOLD", Self::BootFactoryHold),
            ("CTRL_SYMBOLS", Self::Symbols),
            ("CTRL_MATRIX", Self::Matrix),
            ("CTRL_ALTGR", Self::AltGr),
            ("CTRL_POWER", Self::Power),
            ("CTRL_LIGHTING", Self::Lighting),
            ("CTRL_SUSPEND", Self::Suspend),
            ("CTRL_REMOTE", Self::Remote),
            ("CTRL_HID", Self::Hid),
        ] {
            if env::var_os(flag).is_some() {
                assert!(
                    active == Self::Basic && env::var_os("CTRL_STORAGE").is_none(),
                    "set only one replay mode"
                );
                active = scenario;
            }
        }
        active
    }
    fn end_us(self) -> u64 {
        match self {
            Self::Basic => 345_000,
            Self::Extended => 1_020_000,
            Self::Behavior => behavior::END_US,
            Self::Navigation => navigation::END_US,
            Self::Recovery => navigation::RECOVERY_US,
            Self::Held => held::END_US,
            Self::TextOverlap | Self::TextRelease => text_overlap::END_US,
            Self::Bench => bench::end_us(),
            Self::BootHold => 2_300_000,
            Self::BootB => 1_600_000,
            Self::BootFactory | Self::BootFactoryHold => 750_000,
            Self::Symbols => symbols::END_US,
            Self::Matrix => matrix::END_US,
            Self::AltGr => altgr::END_US,
            Self::Power => power::END_US,
            Self::Lighting => lighting::END_US,
            Self::Suspend => suspend::END_US,
            Self::Remote => remote::END_US,
            Self::Hid => hid::END_US,
        }
    }
    fn inputs(self) -> impl Iterator<Item = &'static (u32, u64, u64)> {
        let trace = match self {
            Self::Behavior => behavior::TRACE,
            Self::Navigation => navigation::TRACE,
            Self::Recovery => navigation::RECOVERY,
            Self::Held => held::TRACE,
            Self::TextOverlap => text_overlap::TRACE,
            Self::TextRelease => text_overlap::RELEASE_TRACE,
            Self::BootHold => boot::TRACE,
            Self::BootB => boot::B_ONLY,
            Self::BootFactory => &[(45, 85, 730), (0, 110, 140)],
            Self::BootFactoryHold => &[(45, 85, 730), (0, 110, 660)],
            Self::Symbols => symbols::TRACE,
            Self::Matrix => matrix::TRACE,
            Self::AltGr => altgr::TRACE,
            Self::Hid => hid::TRACE,
            Self::Lighting => lighting::TRACE,
            Self::Suspend => suspend::TRACE,
            Self::Remote => remote::TRACE,
            Self::Basic | Self::Extended => TRACE,
            Self::Bench | Self::Power => &[],
        };
        trace
            .iter()
            .chain(if self == Self::Extended { TEXT } else { &[] })
    }
}

#[derive(Default)]
struct Machine {
    qmk: bool,
    sweep: Option<sweep::Sweep>,
    settle: Option<settle::Rows>,
    via_interrupt: u64,
    remap_bench: bool,
    scenario: Scenario,
    consumer: Vec<(u64, u16)>,
    seen: [u8; 11],
    port_two: bool,
    shift: peripherals::Shift,
    power: power::Samples,
    count: u64, // emulated instructions
    rate: u64,  // post-warmup instructions per microsecond
    epoch: u64,
    warmup: usize,
    stop_at: u64,
    low_sp: u64,
    irq_deadline: u64,
    scans: Vec<u64>,
    reports: Vec<(u64, Packet)>,
    hub: Vec<u8>,
    led: led::Bus,
    pwm: pwm::Capture,
    dma: peripherals::Dma,
    usb: usb::Host,
    nvm: storage::Nvm,
    watchdog: boot::Watchdog,
}
impl Machine {
    fn new(qmk: bool, phase: Option<u64>) -> Self {
        let scenario = Scenario::selected();
        let march = env::var_os("CTRL_BOOT_MARCH").is_some();
        assert!(
            !march || scenario.boot(),
            "CTRL_BOOT_MARCH requires a boot trace"
        );
        assert!(
            !qmk || !matches!(scenario, Scenario::Hid | Scenario::Remote),
            "CTRL_HID and CTRL_REMOTE expect only the Rust ARM ELF"
        );
        let traffic = env::var_os("CTRL_TRAFFIC").is_some();
        let remap_bench = env::var_os("CTRL_BENCH_REMAP").is_some();
        assert!(
            !remap_bench || scenario == Scenario::Bench,
            "use CTRL_BENCH_REMAP with CTRL_BENCH"
        );
        assert!(
            !traffic || scenario == Scenario::Bench,
            "use CTRL_TRAFFIC with CTRL_BENCH"
        );
        let frame = phase.unwrap_or_else(|| {
            env::var("CTRL_FRAME_US")
                .map(|v| v.parse::<u64>().expect("USB frame offset"))
                .unwrap_or(0)
        });
        assert!(frame < 1000);
        let sweep = phase.map(|us| sweep::Sweep::new(remap_bench, us));
        let settle = env::var_os("CTRL_SETTLE").map(|_| {
            assert!(
                !qmk && sweep.is_none(),
                "CTRL_SETTLE expects a single packed CTRL ELF"
            );
            settle::Rows::default()
        });
        let mut usb = usb::Host::new(frame, traffic, scenario);
        if let Some(s) = &sweep {
            usb.sweep(s);
        }
        Self {
            qmk,
            sweep,
            settle,
            via_interrupt: u64::MAX,
            remap_bench,
            scenario,
            watchdog: boot::Watchdog::new(march),
            usb,
            port_two: env::var_os("CTRL_PORT_TWO").is_some(),
            rate: if qmk { 24 } else { 60 },
            stop_at: 8_000_000,
            low_sp: 0x20020000,
            ..Self::default()
        }
    }
    // Before the measurement epoch, advance clocks at one microsecond per
    // instruction to avoid spending most of the test in the power-up delay.
    fn elapsed_us(&self) -> u64 {
        if self.epoch == 0 {
            0
        } else {
            (self.count - self.epoch) / self.rate
        }
    }
    fn time_us(&self) -> u64 {
        if self.epoch == 0 {
            self.count
        } else {
            self.epoch + self.elapsed_us()
        }
    }
    fn deadline(&self, after_us: u64) -> u64 {
        self.count + after_us * if self.epoch == 0 { 1 } else { self.rate }
    }
    fn arrived(&self, queued: u64) -> u64 {
        self.usb.arrival(self.epoch + queued) - self.epoch
    }
    fn consumer(&mut self, usage: u16) {
        if self.epoch != 0 {
            self.consumer.push((self.elapsed_us(), usage));
        }
    }
    fn report(&mut self, packet: Packet) {
        if self.epoch != 0 {
            self.usb.observe(packet, self.usb.arrival(self.time_us()));
            self.reports.push((self.elapsed_us(), packet))
        }
    }
}
fn main() {
    let path = env::args_os()
        .nth(1)
        .expect("path to an ARM ELF or v12 .bin");
    let macros = env::var_os("CTRL_VIA_MACRO").is_some();
    let storage = env::var_os("CTRL_STORAGE").is_some();
    if env::var_os("CTRL_EDGE_SWEEP").is_some() {
        assert!(Scenario::selected() == Scenario::Bench && !storage && !macros);
        assert!(
            env::var_os("CTRL_TRAFFIC").is_none() && env::var_os("CTRL_FRAME_US").is_none(),
            "CTRL_EDGE_SWEEP controls both frame phase and VIA traffic"
        );
        return sweep::run(
            &path,
            &env::args_os()
                .nth(2)
                .expect("supply the owner's v12 reference"),
        );
    }
    if let Some(mode) = env::var_os("CTRL_LIVE_LAYOUT") {
        assert!(storage && !macros && Scenario::selected() == Scenario::Basic);
        assert!(env::var_os("CTRL_REBOOT_ELF").is_none() && !storage::reclaim());
        let qmk = env::args_os()
            .nth(2)
            .expect("live layout needs the owner's v12 reference");
        let (reference, _) = run(&qmk, &mut vec![], false);
        let mut bytes = vec![];
        for reboot in [false, true] {
            let saved = bytes.clone();
            let (reports, _) = run(&path, &mut bytes, false);
            assert!(!bytes.is_empty(), "expected persisted ARM configuration");
            if reboot {
                assert_eq!(saved, bytes, "unexpected NVM change on cold reboot");
            }
            assert!(
                reference
                    .iter()
                    .map(|p| p.1)
                    .eq(reports.iter().map(|p| p.1)),
                "saved layout differs from v12: {reports:?} vs {reference:?}"
            );
        }
        println!(
            "{mode:?}: {} reports match the saved v12 layout before and after cold reboot",
            reference.len()
        );
        return;
    }
    let reboot_image = env::var_os("CTRL_REBOOT_ELF");
    if reboot_image.is_some() {
        assert!(
            storage && !macros,
            "CTRL_REBOOT_ELF requires a keymap storage replay"
        );
    }
    assert!(storage || !macros, "use CTRL_VIA_MACRO with CTRL_STORAGE");
    if storage {
        assert!(
            env::args_os().nth(2).is_none(),
            "settings mode takes one ARM ELF"
        );
        let mut bytes = vec![];
        run(&path, &mut bytes, false);
        let saved = bytes.clone();
        run(reboot_image.as_deref().unwrap_or(&path), &mut bytes, false);
        assert_eq!(saved, bytes);
        let binding = if macros {
            "A → VIA macro 0"
        } else {
            "A → B"
        };
        println!("{binding} verified before and after cold reboot");
        if storage::reclaim() {
            // Reboot with each possible prefix of complete page writes after
            // erasing the older block. The preceding A → C record must win.
            for pages in 0..4 {
                let mut interrupted = saved.clone();
                interrupted[pages * 512..2048].fill(0xff);
                let before = interrupted.clone();
                run(&path, &mut interrupted, true);
                assert_eq!(interrupted, before, "recovery changed the journal");
                println!("Recovered A → C after {pages}/4 pages");
            }
        }
        return;
    }
    let (first, metrics) = run(&path, &mut vec![], false);
    if let Some(other) = env::args_os().nth(2) {
        let (second, baseline) = run(&other, &mut vec![], false);
        let mut same = true;
        for i in 0..first.len().max(second.len()) {
            if first.get(i).map(|p| p.1) != second.get(i).map(|p| p.1) {
                eprintln!("report {i}: {:?} vs {:?}", first.get(i), second.get(i));
                same = false;
            }
        }
        if Scenario::selected() == Scenario::TextRelease {
            // The blocking v12 sender can observe the AltGr release after
            // the next physical press. Keep every packet difference visible.
            for (image, trace) in [(&path, &first), (&other, &second)] {
                let mut held = false;
                let mut edges = Vec::new();
                for &(us, packet) in trace {
                    if held != (packet[0] & 0x40 != 0) {
                        held = !held;
                        edges.push((us, if held { "down" } else { "up" }));
                    }
                }
                println!("{image:?} RAlt transitions (µs) {edges:?}");
            }
            println!(
                "AltGr release matched each image's expected reports. Keyboard packet streams differ: {}",
                !same
            );
            return;
        }
        assert!(same, "HID traces differ");
        println!("{} identical keyboard reports", first.len());
        if env::var_os("CTRL_COMPARE").is_some() {
            metrics
                .expect("enable CTRL_BENCH")
                .compare(&baseline.unwrap());
        }
    }
}
type Trace = (Vec<(u64, Packet)>, Option<bench::Metrics>);
fn run(path: &OsStr, persisted: &mut Vec<u8>, recovery: bool) -> Trace {
    run_phase(path, persisted, recovery, None)
}
fn run_phase(path: &OsStr, persisted: &mut Vec<u8>, recovery: bool, phase: Option<u64>) -> Trace {
    let file = fs::read(path).unwrap();
    let elf = file.starts_with(b"\x7fELF");
    let (mut image, ram_end) = if elf {
        elf::load_elf(&file)
    } else {
        (file, 0x20000000)
    };
    if env::var_os("CTRL_DEFAULTS").is_some() {
        assert!(elf && env::var_os("CTRL_STORAGE").is_some());
        let mut config = isycat::Config::default();
        config.map.keys[0][25] = isycat::binding(6);
        isycat::defaults::populate(&mut image, &config).expect("first-boot defaults");
    }
    let qmk = image.get(0x6784..0x6790)
        == Some(&[1, 0x4b, 0xd3, 0xe9, 0, 1, 0x70, 0x47, 0xb0, 0x29, 0, 0x20]);
    assert!(
        elf || qmk,
        "Use a linked Rust ELF or the v12_emdash reference .bin"
    );
    println!(
        "{} ({} application bytes)",
        path.to_string_lossy(),
        image.len()
    );
    samd51j18a::check_image(&image, 0x4000, if elf { 0x38000 } else { 0x40000 })
        .expect("invalid CTRL application");
    let word = |i: usize| u32::from_le_bytes(image[i..i + 4].try_into().unwrap()) as u64;
    let mut cpu = Unicorn::new_with_data(
        Arch::ARM,
        Mode::THUMB | Mode::MCLASS,
        Machine::new(qmk, phase),
    )
    .unwrap();
    let rw = Permission::READ | Permission::WRITE;
    cpu.mem_map(0, 0x40000, Permission::READ | Permission::EXEC)
        .unwrap();
    cpu.mem_write(0x4000, &image).unwrap();
    cpu.mem_map(0x20000000, 128 * 1024, rw).unwrap();
    cpu.mem_map(0x00800000, 0x10000, Permission::READ).unwrap();
    for (base, len) in [
        (0x40000000, 0x10000),
        (0x41000000, 0x20000),
        (0x42000000, 0x10000),
        (0x43000000, 0x10000),
        (0xe0000000, 0x10000),
    ] {
        cpu.mem_map(base, len, rw).unwrap();
    }
    peripherals::reset(&mut cpu);
    if cpu.get_data().scenario.boot() {
        boot::init(&mut cpu);
    }
    if !qmk {
        let layout = env::var("CTRL_STORAGE");
        storage::configure(&mut cpu, layout.as_deref().unwrap_or("shared"), persisted);
        let macros = env::var_os("CTRL_VIA_MACRO").is_some();
        if layout.is_ok() && env::var_os("CTRL_LIVE_LAYOUT").is_none() {
            let cross =
                !recovery && !persisted.is_empty() && env::var_os("CTRL_REBOOT_ELF").is_some();
            let via = env::var_os("CTRL_VIA_SAVE").is_some();
            cpu.get_data_mut().usb.transfer = Some(transfer::Transfer::new(
                !recovery && (via != cross),
                macros,
                !persisted.is_empty(),
                cross,
            ));
        }
    } else if env::var_os("CTRL_LIVE_LAYOUT").is_none() {
        assert!(env::var_os("CTRL_STORAGE").is_none());
    }
    if let Ok(mode) = env::var("CTRL_LIVE_LAYOUT") {
        cpu.get_data_mut().usb.transfer =
            Some(transfer::Transfer::live(qmk, &mode, !persisted.is_empty()));
    }
    cpu.reg_write(Reg::SP, word(0)).unwrap();
    if qmk {
        pwm::check_positions(&image);
        // send_extra copies a packed [report ID, usage lo, usage hi] to
        // udi_hid_exk_report. Compare its consumer usage with the Rust
        // interface, which is dedicated to consumer controls and has no ID.
        assert_eq!(
            &image[0x81e8..0x81f2],
            &[7, 0x4b, 2, 0x88, 0x1a, 0x80, 0x82, 0x78, 0x9a, 0x70]
        );
        cpu.add_code_hook(0xc1e8, 0xc1e8, |cpu, _, _| {
            let ptr = cpu.reg_read(Reg::R0).unwrap();
            let mut packet = [0; 3];
            cpu.mem_read(ptr, &mut packet).unwrap();
            assert_eq!(packet[0], 4);
            cpu.get_data_mut()
                .consumer(u16::from_le_bytes([packet[1], packet[2]]));
        })
        .unwrap();
        // send_keyboard tests udi_hid_kbd_b_report_trans_ongoing, calling
        // main_subtasks while it waits. Give the class the same next-frame
        // completion as Rust's endpoint bank. No synthetic busy-loop skips.
        assert_eq!(
            &image[0x8374..0x837e],
            &[0x38, 0xb5, 0xd, 0x4d, 4, 0x46, 0x2b, 0x78, 0x9b, 0xb9]
        );
        assert_eq!(word(0x83ac), 0x20002f39);
        cpu.add_mem_hook(
            HookType::MEM_READ,
            0x20002f39,
            0x20002f39,
            |cpu, _, address, _, _| {
                let m = cpu.get_data();
                let busy = m.usb.keyboard_busy(m.time_us());
                cpu.mem_write(address, &[u8::from(busy)]).unwrap();
                true
            },
        )
        .unwrap();
        // send_keyboard copies these eight bytes immediately before submission.
        assert_eq!(
            &image[0x8388..0x8392],
            &[0x09, 0x4a, 0x23, 0x68, 0x13, 0x60, 0x63, 0x68, 0x53, 0x60]
        );
        cpu.add_code_hook(0xc388, 0xc388, |cpu, _, _| {
            let ptr = cpu.reg_read(Reg::R4).unwrap();
            let mut packet = [0; 8];
            cpu.mem_read(ptr, &mut packet).unwrap();
            let m = cpu.get_data_mut();
            m.usb.queue_in(1, m.time_us());
            m.report(packet);
        })
        .unwrap();
        // v12 keyboard_leds reads one of these two class outputs.
        assert_eq!(
            &image[0x81d0..0x81d8],
            &[0xa4, 0x2f, 0, 0x20, 0xa8, 0x2f, 0, 0x20]
        );
        // timer_read64 loads this software counter. Stand in for the TC ISR.
        cpu.add_mem_hook(
            HookType::MEM_READ,
            0x200029b0,
            0x200029b3,
            |cpu, _, _, _, _| {
                let now = cpu.get_data().time_us();
                let millis = now / 1000;
                let h = &mut cpu.get_data_mut().usb;
                if h.due.is_some_and(|t| t <= now) {
                    h.due = None;
                    h.lock_writes += 1;
                    let bits = h.locks;
                    cpu.mem_write(0x20002fa4, &[bits]).unwrap();
                    cpu.mem_write(0x20002fa8, &[bits]).unwrap();
                }
                cpu.mem_write(0x200029b0, &millis.to_le_bytes()).unwrap();
                true
            },
        )
        .unwrap();
    }
    cpu.add_code_hook(1, 0, move |cpu, _, _| {
        let sp = cpu.reg_read(Reg::SP).unwrap();
        if sp <= ram_end || sp > 0x20020000 {
            cpu.get_data_mut().low_sp = 0;
            cpu.emu_stop().unwrap();
            return;
        }
        cpu.get_data_mut().low_sp = cpu.get_data().low_sp.min(sp);
        let m = cpu.get_data_mut();
        m.count += 1;
        let stop = if m.irq_deadline != 0 {
            m.count >= m.irq_deadline
        } else {
            m.count >= m.stop_at
                || m.dma.due != 0 && m.count >= m.dma.due
                || m.count >= m.via_interrupt
        };
        if stop {
            cpu.emu_stop().unwrap();
        }
    })
    .unwrap();
    cpu.add_mem_hook(
        HookType::MEM_READ | HookType::MEM_WRITE,
        0x40000000,
        0xffffffff,
        |cpu, kind, address, size, value| {
            if (boot::WDT..=boot::WDT + 12).contains(&address) && cpu.get_data().scenario.boot() {
                boot::access(cpu, kind == MemType::WRITE, address, size, value as u32);
                return true;
            }
            if cpu.get_data().scenario.boot()
                && kind == MemType::WRITE
                && address == 0xe000_ed0c
                && value & 4 != 0
            {
                assert_eq!(value >> 16, 0x05fa);
                let m = cpu.get_data_mut();
                m.stop_at = m.count;
            }
            peripherals::access(cpu, kind == MemType::WRITE, address, value as u32);
            if cpu.get_data().settle.is_some() && cpu.get_data().epoch != 0 {
                settle::access(cpu, kind == MemType::WRITE, address, value as u32);
            }
            true
        },
    )
    .unwrap();
    let mut pc = word(4);
    loop {
        // The instruction hook enforces stop_at even through a firmware stall.
        // A wall-clock timeout creates a watchdog thread per DMA transaction.
        let result = cpu.emu_start(pc, 0, 0, 0);
        pc = cpu.reg_read(Reg::PC).unwrap() | 1;
        assert_ne!(
            cpu.get_data().low_sp,
            0,
            "stack collision at PC {pc:08x}, SP {:08x}, static end {ram_end:08x}",
            cpu.reg_read(Reg::SP).unwrap()
        );
        if result.is_err() || cpu.get_data().count >= cpu.get_data().stop_at {
            println!(
                "Stopped {result:?} at {pc:08x}, {} instructions",
                cpu.get_data().count
            );
            result.unwrap();
            break;
        }
        if cpu.get_data().count >= cpu.get_data().via_interrupt {
            sweep::read_via(&mut cpu);
            continue;
        }
        assert!(cpu.get_data().dma.due != 0, "unexpected stop at {pc:08x}");
        peripherals::complete_dma(&mut cpu, word(188));
        if qmk && cpu.get_data().usb.transfer.is_some() {
            live::qmk(&mut cpu);
        }
        if qmk && cpu.get_data().scenario.boot() {
            boot::qmk(&mut cpu);
        }
        if qmk
            && matches!(
                cpu.get_data().scenario,
                Scenario::Lighting | Scenario::Bench
            )
        {
            lighting::qmk(&mut cpu);
        }
    }
    let m = cpu.get_data();
    assert_ne!(m.epoch, 0, "startup timed out");
    if let Some(rows) = &m.settle {
        rows.verify(m.rate);
    }
    println!(
        "SP minimum {:08x}, stack used {} bytes",
        m.low_sp,
        word(0) - m.low_sp
    );
    if elf {
        println!(
            "{} bytes between static RAM end and stack",
            m.low_sp - ram_end
        );
    }
    peripherals::check_hub(&m.hub);
    m.led.verify();
    m.shift.verify(
        m.port_two,
        matches!(
            m.scenario,
            Scenario::Power | Scenario::Suspend | Scenario::Hid | Scenario::Remote
        ),
    );
    if !qmk {
        m.usb.verify();
    }
    println!("PWM pages {:?}", m.dma.pwm);
    assert!(
        m.dma.pwm.iter().all(|n| *n > 1),
        "lighting workload incomplete"
    );
    let mut scans: Vec<_> = m
        .scans
        .windows(2)
        .filter(|p| {
            m.scenario != Scenario::Bench || p[0] >= m.epoch + crate::lighting::SETUP_US * m.rate
        })
        .map(|p| p[1] - p[0])
        .collect();
    assert!(!scans.is_empty(), "no complete scan");
    scans.sort_unstable();
    println!(
        "{} row-zero intervals, median {} p99 {} ARM instructions",
        scans.len(),
        scans[scans.len() / 2],
        scans[scans.len() * 99 / 100]
    );
    if m.usb.transfer.is_some() {
        if m.usb.transfer.as_ref().unwrap().script.is_some() {
            if qmk {
                m.usb.transfer.as_ref().unwrap().verify();
            } else {
                *persisted = storage::snapshot(&cpu, persisted.is_empty());
            }
            live::verify(m);
            return (m.reports.clone(), None);
        }
        *persisted = storage::snapshot(&cpu, persisted.is_empty());
        if env::var_os("CTRL_VIA_MACRO").is_some() {
            via_macro::verify(m);
            return (m.reports.clone(), None);
        }
        if m.nvm.extra_us() != 0 {
            // The NVM replay checks both the overlapping and post-commit taps.
            return (m.reports.clone(), None);
        }
        assert_eq!(
            m.reports.len(),
            2,
            "unexpected keyboard reports {:?}",
            m.reports
        );
        assert_eq!(
            m.reports[0].1,
            [0, 0, if recovery { 6 } else { 5 }, 0, 0, 0, 0, 0],
            "unexpected remap from the journal"
        );
        assert_eq!(m.reports[1].1, [0; 8]);
        return (m.reports.clone(), None);
    }
    match m.scenario {
        Scenario::Bench => return (m.reports.clone(), Some(bench::verify(m, &scans))),
        Scenario::Behavior => behavior::verify(m),
        Scenario::Navigation => navigation::verify(m),
        Scenario::Recovery => navigation::verify_recovery(m),
        Scenario::Held => held::verify(m),
        Scenario::TextOverlap | Scenario::TextRelease => text_overlap::verify(m),
        Scenario::BootHold
        | Scenario::BootB
        | Scenario::BootFactory
        | Scenario::BootFactoryHold => boot::verify(&cpu),
        Scenario::Symbols => symbols::verify(m),
        Scenario::Matrix => matrix::verify(m),
        Scenario::AltGr => altgr::verify(m),
        Scenario::Power => power::verify(m),
        Scenario::Lighting => lighting::verify(m),
        Scenario::Suspend => suspend::verify(m),
        Scenario::Remote => remote::verify(m),
        Scenario::Hid => hid::verify(m),
        Scenario::Basic | Scenario::Extended => verify_basic(m),
    }
    (m.reports.clone(), None)
}
fn verify_basic(m: &Machine) {
    let expected = if m.scenario == Scenario::Extended {
        60
    } else {
        36
    };
    if m.reports.len() != expected || env::var_os("CTRL_TRACE").is_some() {
        for (at, p) in &m.reports {
            println!("{at:7} us {p:02x?}")
        }
    }
    assert_eq!(m.reports.len(), expected, "incomplete report trace");
    // Measure the first emitted report for each action. Layer keys by
    // themselves are silent, and the GUI tap is resolved on release.
    let mut latency = [
        (0, 0),
        (1, 2),
        (2, 4),
        (3, 8),
        (4, 12),
        (5, 13),
        (6, 16),
        (7, 17),
        (9, 24),
        (10, 28),
        (12, 32),
    ]
    .map(|(i, report)| {
        let (_, press, release) = TRACE[i];
        let onset = if i == 10 { release } else { press };
        m.reports[report]
            .0
            .checked_sub(onset * 1000)
            .expect("report before physical input")
    });
    latency.sort_unstable();
    println!(
        "Modeled first report (µs) median {}, max {}, samples {latency:?}",
        latency[5], latency[10]
    );
    if m.scenario == Scenario::Extended {
        verify_text(m)
    }
}

fn verify_text(m: &Machine) {
    assert_eq!(m.usb.lock_writes, 2);
    assert_eq!(m.usb.locks, 0);
    let reports = &m.reports[36..];
    let key = |mods, k| [mods, 0, k, 0, 0, 0, 0, 0];
    for i in [0, 22] {
        assert_eq!(reports[i].1, key(0, 0x53));
        assert_eq!(reports[i + 1].1, key(0, 0));
    }
    for (i, digits) in [[0x62, 0x5a, 0x5a, 0x61], [0x62, 0x5a, 0x5c, 0x5e]]
        .into_iter()
        .enumerate()
    {
        let seq = &reports[2 + 10 * i..12 + 10 * i];
        for (pair, digit) in seq.as_chunks::<2>().0.iter().zip(digits) {
            assert_eq!(pair[0].1, key(4, 0));
            assert_eq!(pair[1].1, key(4, digit));
        }
        assert_eq!(seq[8].1, key(4, 0));
        assert_eq!(seq[9].1, key(0, 0));
        println!(
            "{} Alt held for {} µs at submission, {} µs at host",
            ["å", "ö"][i],
            seq[9].0 - seq[0].0,
            m.arrived(seq[9].0) - m.arrived(seq[0].0)
        );
    }
    let restore = reports[22].0 - reports[21].0;
    assert!(
        (398_000..420_000).contains(&restore),
        "unexpected Num Lock restore delay {restore} µs"
    );
}
fn word(cpu: &Cpu, address: u64) -> u32 {
    let mut b = [0; 4];
    cpu.mem_read(address, &mut b).unwrap();
    u32::from_le_bytes(b)
}
