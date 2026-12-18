//! Optional electrical timing trace for the packed Drop CTRL v1 scanner.
//! Supply switch levels at the actual PA.IN read, not at row selection.
use crate::{Cpu, peripherals};

const A: u64 = 0x41008000;
const B: u64 = A + 0x80;
const MIN_US: u64 = 10;

#[derive(Default)]
pub(super) struct Rows {
    row: u32,
    start: Option<u64>,
    sampled: bool,
    delays: Vec<u64>,
    error: Option<String>,
}

impl Rows {
    // Validate the observed bus operations independently of how the
    // emulator maps pin writes back to matrix indices. Record failures
    // for the Rust caller rather than unwinding through Unicorn's FFI.
    fn observe(&mut self, now: u64, write: bool, address: u64, value: u32) -> Option<u32> {
        if self.error.is_some() {
            return None;
        }
        let (port, pin) = match self.row {
            0..=5 => (B, self.row + 4),
            6..=7 => (A, self.row + 4),
            _ => (B, self.row + 2),
        };
        if !write {
            if address != A + 0x20 {
                return None;
            }
            if let Some(start) = self.start
                && !self.sampled
            {
                self.delays.push(now - start);
                self.sampled = true;
                return Some(self.row);
            }
            self.error = Some(format!(
                "unexpected PA.IN read at instruction {now}, row {}",
                self.row
            ));
            return None;
        }
        let mask = match address {
            0x41008014 | 0x41008018 => 0x0c00,
            0x41008094 | 0x41008098 => 0x1ff0,
            _ => return None,
        };
        if value & mask == 0 {
            return None;
        }
        if self.start.is_none() && address == port + 0x14 && value == 1 << pin {
            self.start = Some(now);
        } else if self.sampled && address == port + 0x18 && value == 1 << pin {
            self.row = (self.row + 1) % 11;
            self.start = None;
            self.sampled = false;
        } else {
            self.error = Some(format!(
                "invalid row {} write {address:#x} = {value:#x} at instruction {now}, start {:?}, sampled {}",
                self.row, self.start, self.sampled
            ));
        }
        None
    }

    pub fn verify(&self, rate: u64) {
        if let Some(error) = &self.error {
            panic!("{error}");
        }
        // The global trace deadline may cut off the last scan or row.
        let complete = (self.delays.len() - usize::from(self.sampled)) / 11;
        assert!(complete > 0, "no complete packed scans");
        let mut times = self.delays.clone();
        times.sort_unstable();
        let n = times.len();
        let summary = [times[0], times[n / 2], times[n * 99 / 100], times[n - 1]]
            .map(|t| t as f64 / rate as f64);
        println!(
            "{complete} ordered scans, {n} OUTCLR to PA.IN delays, min/median/p99/max µs {summary:.3?}"
        );
        for (i, &elapsed) in self.delays.iter().enumerate() {
            assert!(
                elapsed >= MIN_US * rate,
                "short settle in scan {} row {}: {elapsed} instructions at {rate} instructions/µs",
                i / 11,
                i % 11
            );
        }
    }
}

pub(super) fn access(cpu: &mut Cpu, write: bool, address: u64, value: u32) {
    let m = cpu.get_data_mut();
    if let Some(row) = m
        .settle
        .as_mut()
        .unwrap()
        .observe(m.count, write, address, value)
    {
        peripherals::sample(cpu, row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(delay: u64) -> Rows {
        let mut rows = Rows::default();
        let mut time = 0;
        for port in [B, A, B].into_iter().zip([4..10, 10..12, 10..13]) {
            for pin in port.1 {
                rows.observe(time, true, port.0 + 0x14, 1 << pin);
                time += delay;
                rows.observe(time, false, A + 0x20, 0).unwrap();
                rows.observe(time + 1, true, port.0 + 0x18, 1 << pin);
                time += 2;
            }
        }
        rows
    }

    #[test]
    fn accept_exact_ten_microseconds() {
        scan(600).verify(60);
    }

    #[test]
    #[should_panic(expected = "short settle")]
    fn reject_one_instruction_short() {
        scan(599).verify(60);
    }

    #[test]
    fn fail_on_out_of_order_or_missing_sample() {
        for (port, mask) in [(B, 32), (A, 1024), (B, 48)] {
            let mut rows = Rows::default();
            rows.observe(0, true, port + 0x14, mask);
            assert!(rows.error.is_some());
        }
        let mut rows = Rows::default();
        rows.observe(0, true, B + 0x14, 16);
        rows.observe(610, true, B + 0x18, 16);
        assert!(rows.error.is_some());
        let mut rows = Rows::default();
        rows.observe(0, true, B + 0x14, 16);
        assert_eq!(rows.observe(610, false, A + 0x20, 0), Some(0));
        rows.observe(620, false, A + 0x20, 0);
        assert!(rows.error.is_some());
    }
}
