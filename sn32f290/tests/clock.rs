use sn32f290::{Clock, Register, Register::*, Registers};
use std::collections::VecDeque;

#[derive(Default)]
struct Controller {
    writes: Vec<(Register, u32)>,
    pll: bool,
    switched: bool,
    flags: VecDeque<u32>,
    ticks: VecDeque<u32>,
}

impl Registers for &mut Controller {
    fn read(&mut self, reg: Register) -> u32 {
        match reg {
            ClockStatus => u32::from(self.pll) << 6,
            ClockSelect => u32::from(self.switched) << 6,
            TickControl => self.flags.pop_front().unwrap(),
            TickValue => self.ticks.pop_front().unwrap(),
            _ => panic!("unexpected register read {reg:?}"),
        }
    }

    fn write(&mut self, reg: Register, value: u32) {
        self.writes.push((reg, value));
    }
}

#[test]
fn establishes_flash_timing_before_raising_clock_and_handles_timer_wrap() {
    let mut regs = Controller {
        pll: true,
        switched: true,
        flags: [0, 1 << 16, 0].into(),
        ticks: [3, 0, 47_999, 47_956, 47_955].into(),
        ..Default::default()
    };
    let mut clock = Clock::start(&mut regs).unwrap();
    assert_eq!(clock.millis(), 0);
    clock.delay_us(1);
    assert_eq!(clock.millis(), 1);
    assert_eq!(clock.millis(), 1);
    assert!(regs.ticks.is_empty());
    assert_eq!(
        regs.writes,
        [
            (FlashTiming, 0x5afa0039),
            (PllControl, 0x8002),
            (ClockSelect, 4),
            (Prescaler, 0),
            (FlashTiming, 0x5afa0029),
            (TickControl, 0),
            (TickReload, 47999),
            (TickValue, 0),
            (TickControl, 5)
        ]
    );
}

#[test]
fn timeout_never_continues_to_ticks_or_peripherals() {
    for pll in [false, true] {
        let mut regs = Controller {
            pll,
            ..Default::default()
        };
        assert!(Clock::start(&mut regs).is_err());
        assert_eq!(regs.writes.len(), if pll { 3 } else { 2 });
    }
}
