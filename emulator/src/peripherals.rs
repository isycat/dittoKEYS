use crate::{Cpu, Reg, Scenario, WARMUP_SCANS, usb, word};

#[derive(Default)]
pub(super) struct Shift {
    data: bool,
    value: u16,
    bits: usize,
    pub(super) latches: Vec<(u64, u16)>,
}
impl Shift {
    pub(super) fn verify(&self, port_two: bool, check_startup_only: bool) {
        let (route, final_state) = if port_two {
            (0xe560u16, 0xe350)
        } else {
            (0xcea0, 0xcb90)
        };
        let mut states: Vec<_> = self.latches.iter().map(|&(_, word)| word).collect();
        if check_startup_only && let Some(i) = states.iter().position(|&s| s == final_state) {
            states.truncate(i + 1)
        }
        states.dedup();
        assert_eq!(self.bits, 0, "partial shift transaction");
        // v12 changes the downstream port and LED shutdown in two latches.
        // Rust may apply both bits in a single transaction.
        assert!(
            states.starts_with(&[
                0x1ce0,
                0xdce0,
                route | 0x1000,
                route,
                route & !0x4000,
                route,
                route & !0x20
            ]),
            "incorrect port route {states:04x?}"
        );
        assert!(
            states[7..] == [final_state] || states[7..] == [final_state & !16, final_state],
            "unexpected downstream power states {states:04x?}"
        );
        println!("Shift register {:04x?}", states);
    }
    fn write(&mut self, address: u64, v: u32, us: u64) {
        match address {
            0x41008014 | 0x41008018 if v & 0x1000 != 0 => self.data = address == 0x41008018,
            0x41008018 if v & 0x2000 != 0 => {
                self.value = (self.value >> 1) | (u16::from(self.data) << 15);
                self.bits += 1;
            }
            0x41012028 => {
                self.value = (self.value >> 8) | ((v as u16) << 8);
                self.bits += 8;
            }
            0x41008098 if v & 0x4000 != 0 && self.bits != 0 => {
                assert_eq!(self.bits, 16);
                self.latches.push((us, self.value));
                self.bits = 0;
            }
            _ => {}
        }
    }
}
#[derive(Default)]
pub(super) struct Dma {
    pub(super) due: u64,
    pub(super) pwm: [usize; 2],
    pub(super) measured: [usize; 2],
}
pub(super) fn reset(cpu: &mut Cpu) {
    // Synthetic SAMD51 serial words in HAL order. The HID reset replay
    // represents a second board, with the same ID before and after reset.
    if !cpu.get_data().qmk {
        let second = u32::from(cpu.get_data().scenario == crate::Scenario::Hid);
        for (address, word) in [
            (0x0080_61fc, 0x0001_0203u32),
            (0x0080_6010, 0x0405_0607),
            (0x0080_6014, 0x0809_0a0b),
            (0x0080_6018, 0x0c0d_0e0f + second),
        ] {
            cpu.mem_write(address, &word.to_le_bytes()).unwrap();
        }
    }
    // External oscillator and both DPLLs locked, shift SPI ready, hub active,
    // all switches open. The powered USB device starts in the ON state.
    for (address, bits) in [
        (0x40001010, 0x101u32),
        (0x40001040, 3),
        (0x40001054, 3),
        (0x41012018, 3),
        (0x41008020, 0x400ff),
    ] {
        cpu.mem_write(address, &bits.to_le_bytes()).unwrap();
    }
    cpu.mem_write(0x4100000d, &[2]).unwrap();
}
pub(super) fn access(cpu: &mut Cpu, write: bool, address: u64, value: u32) {
    if !write {
        if matches!(
            address,
            0x42001400
                | 0x40003800
                | 0x40003000
                | 0x40003400
                | 0x41000000
                | 0x43001c00
                | 0x40001c00
                | 0x4100a000
                | 0x41012000
                | 0x43002000
                | 0x41004000
                | 0x4100a040
        ) {
            let mut reg = [0];
            cpu.mem_read(address, &mut reg).unwrap();
            reg[0] &= !1;
            cpu.mem_write(address, &reg).unwrap();
        }
        match address {
            0xe0001004 => {
                let m = cpu.get_data();
                let ticks = if m.epoch == 0 {
                    m.count * 120
                } else {
                    m.epoch * 120 + 2 * (m.count - m.epoch)
                };
                cpu.mem_write(address, &(ticks as u32).to_le_bytes())
                    .unwrap()
            }
            0x43001c2e => cpu.mem_write(address, &[1]).unwrap(),
            0x43001c40 => {
                let input = word(cpu, 0x43001c04) & 31;
                let m = cpu.get_data_mut();
                let us = m.elapsed_us();
                let v: u16 = match input {
                    12 if m.scenario == Scenario::Power => m.power.voltage(us),
                    12 => 2600,
                    14 if !m.port_two => 1200,
                    13 if m.port_two => 1200,
                    13 | 14 if m.scenario == Scenario::Power => m.power.extra(us),
                    _ => 0,
                };
                cpu.mem_write(address, &v.to_le_bytes()).unwrap();
            }
            _ => {}
        }
    } else {
        let us = cpu.get_data().elapsed_us();
        cpu.get_data_mut().shift.write(address, value, us);
        if address == 0x40003424 {
            cpu.get_data_mut().led.select(value as u8);
            if value & 0x2000 != 0 {
                start_dma(cpu, value)
            }
        }
        match address {
            0x40003024 | 0x40003424 => cpu.mem_write(address - 12, &[1]).unwrap(),
            0x40003004 | 0x40003404 if value & 0x30000 == 0x30000 => {
                cpu.mem_write(address + 20, &[0]).unwrap()
            }
            0x40003028 => cpu.get_data_mut().hub.push(value as u8),
            0x40003428 => cpu.get_data_mut().led.write(value as u8, us),
            0x41008014 | 0x41008094 if value.count_ones() == 1 => matrix(cpu, address, value),
            _ => {}
        }
    }
    if (0x41000000..0x41000200).contains(&address) {
        usb::access(cpu, write, address, value)
    }
}

fn matrix(cpu: &mut Cpu, address: u64, value: u32) {
    let row = match (address, value.trailing_zeros()) {
        (0x41008094, n @ 4..=9) => n - 4,
        (0x41008014, n @ 10..=11) => n - 4,
        (0x41008094, n @ 10..=12) => n - 2,
        _ => return,
    };
    let m = cpu.get_data_mut();
    if row == 0 && m.scans.last().is_none_or(|&prev| m.count - prev > 8) {
        if m.epoch == 0 {
            m.warmup += 1;
            // Wait for USB wake and the actual LED shutdown line as well
            // as the minimum scan count. This keeps both benchmarks lit.
            if m.warmup >= WARMUP_SCANS
                && m.shift
                    .latches
                    .last()
                    .is_some_and(|&(_, word)| word & 16 != 0)
            {
                m.epoch = m.count;
                m.usb.start(m.epoch);
                if m.qmk
                    && let Some(sweep) = &m.sweep
                {
                    m.via_interrupt = sweep.interrupt(m);
                }
                m.stop_at = m.deadline(m.scenario.end_us());
                if let Some(t) = &m.usb.transfer {
                    m.stop_at = m.deadline(t.end_us + m.nvm.extra_us());
                }
                if m.dma.due > m.count {
                    m.dma.due = m.deadline(m.dma.due - m.count)
                }
            }
        }
        if m.epoch != 0 {
            m.scans.push(m.count)
        }
    }
    if m.settle.is_none() {
        sample(cpu, row);
    }
}

pub(super) fn sample(cpu: &mut Cpu, row: u32) {
    let m = cpu.get_data_mut();
    let ms = m.elapsed_us() / 1000;
    let mut pins = 255u8;
    if let Some(t) = &m.usb.transfer {
        if t.script.is_some() {
            pins &= !crate::live::keys(row, ms, t.press_ms);
        } else if row == 3 && m.nvm.down(m.elapsed_us(), t) {
            pins &= !2;
        }
    } else if m.scenario == Scenario::Bench {
        let now = m.elapsed_us();
        if let Some(sweep) = &mut m.sweep {
            pins &= !sweep.sample(row, now);
        } else if m.remap_bench {
            pins &= !crate::bench::remap_keys(row, m.elapsed_us());
        } else if row == 3 && crate::bench::down(m.elapsed_us()) {
            pins &= !2;
        }
    } else {
        for &(key, from, until) in m.scenario.inputs() {
            if key / 8 == row && (from..until).contains(&ms) {
                pins &= !(1 << (key % 8))
            }
        }
    }
    m.seen[row as usize] |= !pins;
    cpu.mem_write(0x41008020, &[pins]).unwrap();
}

fn start_dma(cpu: &mut Cpu, value: u32) {
    let desc = u64::from(word(cpu, 0x4100a034));
    let len = (value >> 16) & 255;
    assert_eq!(word(cpu, desc + 8), 0x40003428);
    assert_eq!(word(cpu, desc) >> 16, len);
    let payload = cpu
        .mem_read_as_vec(u64::from(word(cpu, desc + 4) - len), len as usize)
        .unwrap();
    let m = cpu.get_data_mut();
    assert_eq!(m.dma.due, 0, "overlapping LED transfers");
    let us = m.elapsed_us();
    for &byte in &payload {
        m.led.write(byte, us);
    }
    if len == 193 {
        assert_eq!(payload[0], 0);
        let chip = match value & 255 {
            0xa0 => 0,
            0xbe => 1,
            _ => panic!("invalid LED address"),
        };
        m.dma.pwm[chip] += 1;
        if matches!(
            m.scenario,
            Scenario::Behavior | Scenario::Lighting | Scenario::Bench
        ) && m.epoch != 0
        {
            m.pwm.record(us, chip, &payload[1..]);
        }
        if m.epoch != 0 && (m.scenario != Scenario::Bench || us >= crate::lighting::SETUP_US) {
            m.dma.measured[chip] += 1;
        }
    }
    // 580 kHz SCL, including address, ACK clocks and START/STOP allowance.
    m.dma.due = m.deadline((((u64::from(len) + 1) * 9 + 2) * 1000).div_ceil(580));
}

pub(super) fn complete_dma(cpu: &mut Cpu, vector: u64) {
    let control = word(cpu, 0x4100a040) & !2;
    cpu.mem_write(0x4100a040, &control.to_le_bytes()).unwrap();
    cpu.mem_write(0x4100a04e, &[2]).unwrap();
    cpu.get_data_mut().dma.due = 0;
    if cpu.get_data().qmk {
        // Invoke the firmware's channel-zero handler. Preserve register state,
        // including the interrupted PC, but retain memory and peripheral writes.
        let context = cpu.context();
        // The instruction hook bounds the ISR and keeps counting its time.
        cpu.get_data_mut().irq_deadline = cpu.get_data().count + 20_000;
        cpu.set_reg(Reg::Lr, 0x1001);
        cpu.run(vector, 0x1000, None).unwrap();
        assert_eq!(cpu.reg(Reg::Pc), 0x1000, "DMA handler did not return");
        cpu.restore(context);
        cpu.get_data_mut().irq_deadline = 0;
    }
}
pub(super) fn check_hub(bytes: &[u8]) {
    let hub = usb2422::Config {
        ids: [0x04d8, 0xeec5, 0x0101],
        strings: ["Massdrop Inc.", "Massdrop Hub", "Unavailable"],
        self_powered: true,
        full_speed_only: true,
        bus_power_ma: 40,
        controller_ma: 40,
        include_terminator: true,
    };
    let mut expected = Vec::new();
    for (i, chunk) in hub.registers().as_chunks::<32>().0.iter().enumerate() {
        expected.extend([(i * 32) as u8, 32]);
        expected.extend(chunk);
    }
    assert_eq!(expected, bytes);
    println!("All 272 hub bytes match v12.");
}
