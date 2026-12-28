//! Offline replay of the compiled Drop CTRL RAM helper, without any vendor
//! binary. From the repo root, after building target/ctrl-helper.bin:
//! cargo run --manifest-path emulator/Cargo.toml --example ctrl_helper -- target/ctrl-helper.bin
//! Append --read-only when replaying the read-only helper build.
use ctrl_emulator::cpu::{self, On, Reg, Rights};

const LOAD: u64 = 0x20018000;
const MAIL: u64 = LOAD + 0x40;
const BUFFER: u32 = 0x20019000;
const RETURN: u64 = 0x2001ffe0;
const SIZE: usize = 0x40000;
const BLOCK: usize = 8192;
const PAGE: usize = 512;
type Cpu = cpu::Cpu<Nvm>;

// Keep flash, page latch and address register independent. No CPU store
// reaches flash until the controller sees a valid WP command.
struct Nvm {
    flash: Vec<u8>,
    latch: Option<Vec<u8>>,
    addr: usize,
    busy: bool,
    commands: Vec<u64>,
    ctrl: u16,
    flags: u16,
    lock: u32,
    blocks: u8,
    status: u16,
    wrong_address: Option<usize>,
    corrupt_word: Option<usize>,
    stuck_after_write: bool,
    interrupts: u16,
}
impl Nvm {
    fn new() -> Self {
        Self {
            flash: (0..SIZE).map(|i| (i ^ (i >> 8)) as u8).collect(),
            latch: None,
            addr: 0,
            busy: false,
            commands: vec![],
            ctrl: 0xc504,
            flags: 1,
            lock: 0xfffffffc,
            blocks: 1,
            status: 0xd10,
            wrong_address: None,
            corrupt_word: None,
            stuck_after_write: false,
            interrupts: 0,
        }
    }
    fn read(&mut self, offset: u64, len: usize) -> u64 {
        match (offset, len) {
            (0x2018, 4) => 0x60060306,
            (0x4000, 2) => self.ctrl.into(),
            (0x4008, 4) => 0x80060200,
            (0x400e, 2) => self.interrupts.into(),
            (0x4010, 2) => self.flags.into(),
            (0x4012, 2) => {
                let ready = if self.stuck_after_write && self.commands.last() == Some(&0xa503) {
                    false
                } else {
                    !std::mem::take(&mut self.busy)
                };
                let loaded = self.latch.as_ref().is_some_and(|p| !p.is_empty());
                (self.status | (u16::from(loaded) << 2) | u16::from(ready)).into()
            }
            (0x4014, 4) if self.wrong_address == Some(self.addr) => (self.addr ^ 4) as u64,
            (0x4014, 4) => self.addr as u64,
            (0x4018, 4) => self.lock.into(),
            (0x402c, 4) => 0x40000 | (u64::from(self.blocks) << 8),
            _ => panic!("unexpected peripheral read {offset:#x}/{len}"),
        }
    }
    fn writable(&self, addr: usize) {
        assert!(!self.busy && (0x4000..0x38000).contains(&addr));
        assert!(addr < SIZE - 2 * BLOCK * usize::from(self.blocks));
        assert_ne!(self.lock & (1 << (addr / BLOCK)), 0);
    }
    fn write(&mut self, offset: u64, len: usize, value: u64) {
        assert!(!self.busy);
        assert_eq!(self.ctrl & 0xc030, 0xc000);
        if (offset, len) == (0x4014, 4) {
            self.writable(value as usize);
            self.addr = value as usize;
            return;
        }
        assert_eq!((offset, len), (0x4004, 2));
        match value {
            0xa501 => {
                self.writable(self.addr);
                assert_eq!(self.addr % BLOCK, 0);
                self.flash[self.addr..self.addr + BLOCK].fill(0xff);
            }
            0xa515 => self.latch = Some(Vec::with_capacity(PAGE)),
            0xa503 => {
                self.writable(self.addr);
                let page = self.latch.take().unwrap();
                assert_eq!(page.len(), PAGE);
                let start = self.addr / PAGE * PAGE;
                for (to, from) in self.flash[start..start + PAGE].iter_mut().zip(page) {
                    *to &= from;
                }
                if let Some(i) = self
                    .corrupt_word
                    .filter(|i| (start..start + PAGE).contains(i))
                {
                    self.flash[i] ^= 1;
                }
            }
            _ => panic!("unexpected NVM command {value:#x}"),
        }
        self.commands.push(value);
        self.busy = true;
    }
}
fn word(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}
fn checksum(data: &[u8]) -> u32 {
    data.chunks_exact(4)
        .fold(0u32, |sum, b| sum.rotate_left(5) ^ word(b))
}
fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0xedb88320
            };
        }
    }
    !crc
}
fn machine(image: &[u8]) -> Cpu {
    let mut c = Cpu::new(Nvm::new());
    c.mem_map(0x20000000, 128 * 1024, Rights::ALL);
    c.mem_write(LOAD, image).unwrap();
    // The hooks answer every access from the model. The mapped pages only
    // carry a loaded value to the CPU and never hold the flash contents.
    c.mem_map(0x41000000, 0x5000, Rights::READ_WRITE);
    c.hook_memory(On::Both, 0x41000000..=0x41004fff, |c, access| {
        let offset = access.address - 0x41000000;
        if access.write {
            c.get_data_mut()
                .write(offset, access.size, access.value.into());
        } else {
            let value = c.get_data_mut().read(offset, access.size);
            c.mem_write(access.address, &value.to_le_bytes()[..access.size])
                .unwrap();
        }
    });
    c.mem_map(0, SIZE, Rights::READ_WRITE);
    c.hook_memory(On::Read, 0..=SIZE as u64 - 1, |c, access| {
        assert!(!c.get_data().busy);
        assert_eq!(access.size, 4);
        let i = access.address as usize;
        assert!(i + 4 <= SIZE - 2 * BLOCK * usize::from(c.get_data().blocks));
        let value = word(&c.get_data().flash[i..]);
        c.mem_write(access.address, &value.to_le_bytes()).unwrap();
    });
    c.hook_memory(On::Write, 0..=SIZE as u64 - 1, |c, access| {
        assert_eq!(access.size, 4);
        let a = access.address as usize;
        let state = c.get_data_mut();
        state.writable(a);
        let page = state.latch.as_mut().expect("store before PBC");
        assert_eq!(a % PAGE, page.len());
        assert!(page.is_empty() || state.addr + 4 == a);
        page.extend_from_slice(&access.value.to_le_bytes());
        state.addr = a;
    });
    c
}
fn mail(cmd: u32, addr: u32, n: u32, sum: u32) -> [u32; 9] {
    [cmd, 5, BUFFER, n, addr, !addr, !n, !cmd, sum]
}
fn call(c: &mut Cpu, image: &[u8], m: [u32; 9], success: bool) -> u32 {
    c.mem_write(
        MAIL,
        &m.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>(),
    )
    .unwrap();
    let sp = u64::from(word(image)) - 4;
    for (r, v) in [
        (Reg::Sp, sp),
        (Reg::Primask, 0),
        (Reg::Lr, RETURN | 1),
        (Reg::R4, 0x1234abcd),
    ] {
        c.set_reg(r, v);
    }
    c.run(word(&image[4..]).into(), RETURN, Some(6_000_000))
        .unwrap();
    assert_eq!(c.reg(Reg::Pc), RETURN);
    assert_eq!(c.reg(Reg::Sp), sp);
    assert_eq!(c.reg(Reg::Primask), 0);
    assert_eq!(c.reg(Reg::R4), 0x1234abcd);
    let reply = c.mem_read_as_vec(MAIL, 36).unwrap();
    let r = reply.chunks_exact(4).map(word).collect::<Vec<_>>();
    assert_eq!(r[0], !m[0]);
    assert_eq!(r[1] == 0, success, "mail {m:x?} -> {r:x?}");
    assert_eq!(r[2], if success { m[3] } else { 0 });
    r[8]
}
fn batches(image: &[u8], read_only: bool) {
    assert_eq!(crc32(b"123456789"), 0xcbf43926);
    let data: Vec<u8> = (0..BLOCK).map(|i| ((i * 13) ^ (i >> 7)) as u8).collect();
    let request = |base, n: usize| mail(0x20, base, n as u32, crc32(&data[..n]));
    let setup = || {
        let mut c = machine(image);
        c.mem_write(BUFFER.into(), &data).unwrap();
        let nvm = c.get_data_mut();
        nvm.ctrl = 0xc004;
        nvm.status = 0xf10;
        nvm.lock = u32::MAX;
        nvm.flash[0x4000..0x38000].fill(0xff);
        c
    };
    let mut c = setup();
    let mut expected = c.get_data().flash.clone();
    if read_only {
        call(&mut c, image, request(0x6000, BLOCK), false);
        assert!(c.get_data().commands.is_empty() && c.get_data().flash == expected);
        println!("read-only helper rejected batch programming");
        return;
    }
    for (base, n) in [
        (0x4200, BLOCK - PAGE),
        (0x6000, BLOCK),
        (0x8200, PAGE),
        (0x36000, BLOCK),
    ] {
        let first = c.get_data().commands.len();
        call(&mut c, image, request(base as u32, n), true);
        assert_eq!(
            &c.get_data().commands[first..],
            [0xa515, 0xa503].repeat(n / PAGE)
        );
        expected[base..base + n].copy_from_slice(&data[..n]);
        assert!(c.get_data().flash == expected);
    }
    let mut c = setup();
    let original = c.get_data().flash.clone();
    let mut mismatch = request(0x6000, BLOCK);
    mismatch[8] ^= 1;
    for bad in [
        mismatch,
        request(0x4000, PAGE),
        request(0x4000, BLOCK),
        request(0x4200, BLOCK),
        request(0x5e00, PAGE * 2),
        request(0x6004, PAGE),
        request(0x6000, PAGE + 4),
        request(0x6000, 0),
        request(0x38000, PAGE),
        request(0x2000, BLOCK),
        mail(0x20, 0x6000, 8192 + 512, 0),
        mail(0x20, 0xfffffe00, 512, 0),
    ] {
        call(&mut c, image, bad, false);
    }
    let m = request(0x6000, BLOCK);
    c.mem_write(u64::from(BUFFER) + BLOCK as u64 - 1, &[data[BLOCK - 1] ^ 1])
        .unwrap();
    call(&mut c, image, m, false);
    c.mem_write(BUFFER.into(), &data).unwrap();
    c.get_data_mut().lock &= !(1 << 3);
    call(&mut c, image, m, false);
    c.get_data_mut().lock = u32::MAX;
    c.get_data_mut().interrupts = 1;
    call(&mut c, image, m, false);
    c.get_data_mut().interrupts = 0;
    c.get_data_mut().flash[0x7fff] = 0;
    call(&mut c, image, m, false);
    c.get_data_mut().flash[0x7fff] = 0xff;
    assert!(c.get_data().commands.is_empty() && c.get_data().flash == original);
    let mut c = setup();
    c.get_data_mut().wrong_address = Some(0x6208);
    call(&mut c, image, m, false);
    assert_eq!(c.get_data().commands, [0xa515, 0xa503, 0xa515]);
    assert_eq!(&c.get_data().flash[0x6200..], &original[0x6200..]);
    let mut c = setup();
    c.get_data_mut().corrupt_word = Some(0x63ff);
    call(&mut c, image, m, false);
    assert_eq!(c.get_data().commands, [0xa515, 0xa503, 0xa515, 0xa503]);
    assert_eq!(&c.get_data().flash[0x6400..], &original[0x6400..]);
    let mut c = setup();
    c.get_data_mut().stuck_after_write = true;
    call(&mut c, image, m, false);
    assert_eq!(c.get_data().commands, [0xa515, 0xa503]);
    println!("helper BATCH: whole blocks, CRC, bounds, latch, readback and timeout checks passed");
}

fn main() {
    let image = std::fs::read(std::env::args_os().nth(1).expect("helper.bin")).unwrap();
    assert_eq!(word(&image), 0x2001c610);
    assert!(image.len() <= 4096);
    batches(
        &image,
        std::env::args_os()
            .nth(2)
            .is_some_and(|s| s == "--read-only"),
    );
    let mut c = machine(&image);
    let mut expected = c.get_data().flash.clone();
    for base in (0..0x3c000).step_by(BLOCK) {
        let sum = call(&mut c, &image, mail(3, base as u32, BLOCK as u32, 0), true);
        let b = c.mem_read_as_vec(BUFFER.into(), BLOCK).unwrap();
        assert_eq!(b, &expected[base..base + BLOCK]);
        assert_eq!(sum, checksum(&b));
    }
    assert!(c.get_data().commands.is_empty());
    println!("helper READ: 30 blocks including address zero, bytes and checksums match");
    if std::env::args_os()
        .nth(2)
        .is_some_and(|s| s == "--read-only")
    {
        call(&mut c, &image, mail(0x13, 0x4000, 8192, 0), false);
        call(&mut c, &image, mail(2, 0x4000, 512, 0), false);
        assert!(c.get_data().commands.is_empty() && c.get_data().flash == expected);
        println!("read-only helper rejected EB and WP without issuing commands");
        return;
    }
    for base in [0x4000usize, 0x36000] {
        call(
            &mut c,
            &image,
            mail(0x13, base as u32, BLOCK as u32, 0),
            true,
        );
        expected[base..base + BLOCK].fill(0xff);
        assert!(expected == c.get_data().flash);
        for i in (0..BLOCK).step_by(PAGE).rev() {
            let data = (0..PAGE)
                .map(|k| ((k * 17 + i / PAGE) ^ (k >> 7)) as u8)
                .collect::<Vec<_>>();
            c.mem_write(BUFFER.into(), &data).unwrap();
            call(
                &mut c,
                &image,
                mail(2, (base + i) as u32, PAGE as u32, checksum(&data)),
                true,
            );
            expected[base + i..base + i + PAGE].copy_from_slice(&data);
            assert!(expected == c.get_data().flash);
        }
    }
    assert_eq!(c.get_data().commands.len(), 66);
    println!(
        "helper WRITE: first and last application blocks erased and programmed vectors last, protected bytes unchanged"
    );
    let mut c = machine(&image);
    let original = c.get_data().flash.clone();
    for m in [
        mail(0x13, 0, 8192, 0),
        mail(0x13, 0x38000, 8192, 0),
        mail(0x13, 0x4200, 8192, 0),
        mail(2, 0x4004, 512, 0),
        mail(2, 0x4000, 8192, 0),
        mail(3, 0x3c000, 512, 0),
        mail(3, 0, 0, 0),
        mail(3, 0, 8196, 0),
    ] {
        call(&mut c, &image, m, false);
    }
    for i in [2, 5, 6, 7] {
        let mut m = mail(0x13, 0x4000, 8192, 0);
        m[i] ^= 1;
        call(&mut c, &image, m, false);
    }
    c.get_data_mut().flags = 0x10;
    call(&mut c, &image, mail(3, 0, 512, 0), false);
    c.get_data_mut().flags = 1;
    c.get_data_mut().ctrl = 0x0534;
    call(&mut c, &image, mail(0x13, 0x4000, 8192, 0), false);
    c.get_data_mut().ctrl = 0xc504;
    c.get_data_mut().lock = 0;
    call(&mut c, &image, mail(0x13, 0x4000, 8192, 0), false);
    assert!(c.get_data().commands.is_empty());
    c.get_data_mut().lock = 0xfffffffc;
    call(&mut c, &image, mail(2, 0x4000, 512, 1), false);
    assert!(!c.get_data().commands.contains(&0xa503));
    assert!(c.get_data().flash == original);
    println!(
        "helper rejects protected, malformed and checksum-failed requests without programming"
    );
}
