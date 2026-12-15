//! Drop CTRL v1 supply monitoring. Thresholds are raw ADC counts.
use crate::CURRENT_LIMIT;

#[derive(Default)]
pub struct Power {
    average: Option<u16>,
    cc: Option<u16>,
    current: u8,
    recovering: u8,
    at_minimum: u8,
    until_unplug: bool,
    extra: bool,
}
fn average(previous: Option<u16>, sample: u16) -> u16 {
    previous.map_or(sample, |old| {
        ((9 * u32::from(old) + u32::from(sample)) / 10) as u16
    })
}
impl Power {
    pub fn new() -> Self {
        Self {
            current: CURRENT_LIMIT,
            ..Self::default()
        }
    }
    pub fn current(&self) -> u8 {
        self.current
    }
    pub fn enabled(&self) -> bool {
        self.recovering == 0
    }
    pub fn extra(&self) -> bool {
        self.extra
    }
    pub fn adc(&self) -> Option<u16> {
        self.average
    }
    pub fn millivolts(&self, at_5v: u16) -> u16 {
        if !(2200..=4095).contains(&at_5v) {
            return 0;
        }
        let reference = u32::from(at_5v);
        ((u32::from(self.average.unwrap_or(0)) * 5000 + reference / 2) / reference) as u16
    }
    pub fn port(&mut self, cc: u16, manual: bool) {
        let reading = average(self.cc, cc);
        self.cc = Some(reading);
        if self.until_unplug {
            if reading > 900 {
                self.until_unplug = false;
            }
            return;
        }
        self.extra = manual || reading < 900 || (reading == 900 && self.extra);
    }
    pub fn sample(&mut self, raw: u16, limit: &mut bool, manual: &mut bool) {
        let filtered = average(self.average, raw);
        self.average = Some(filtered);
        if raw < 2200 {
            self.recovering = 20;
            self.current = 0;
            self.at_minimum = 0;
            *limit = true;
            return;
        }
        if self.recovering != 0 {
            self.recovering -= 1;
            return;
        }
        if *limit && filtered < 2480 {
            if self.current < 2 && self.extra {
                self.at_minimum = self.at_minimum.saturating_add(1);
                if self.at_minimum > 200 {
                    self.extra = false;
                    self.until_unplug = true;
                    *manual = false;
                }
            } else {
                self.at_minimum = 0;
            }
            self.current = self.current.saturating_sub(2);
        } else {
            self.at_minimum = 0;
            if !*limit || filtered > 2540 {
                self.current = self.current.saturating_add(2).min(CURRENT_LIMIT);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn voltage_requires_a_measured_reference() {
        let mut p = Power::new();
        p.sample(2450, &mut true, &mut false);
        assert_eq!(p.millivolts(0), 0);
        assert_eq!(p.millivolts(2500), 4900);
    }
    #[test]
    fn catastrophic_reading_restarts_recovery() {
        let mut p = Power::new();
        let (mut limit, mut manual) = (false, false);
        assert_eq!(p.current(), 165);
        for _ in 0..2 {
            p.sample(2199, &mut limit, &mut manual);
            assert!(limit);
            for _ in 0..19 {
                p.sample(2700, &mut limit, &mut manual);
                assert!(!p.enabled());
                assert_eq!(p.current(), 0);
            }
        }
        p.sample(2700, &mut limit, &mut manual);
        assert!(p.enabled());
        assert_eq!(p.current(), 0);
        p.sample(2700, &mut limit, &mut manual);
        assert_eq!(p.current(), 2);
    }
    #[test]
    fn cut_port_only_after_sustained_low_power() {
        let mut p = Power::new();
        let (mut limit, mut manual) = (true, true);
        p.port(500, manual);
        for _ in 0..282 {
            p.sample(2400, &mut limit, &mut manual);
        }
        assert!(p.extra());
        p.sample(2400, &mut limit, &mut manual);
        assert!(!p.extra() && !manual);
        p.port(500, true);
        assert!(!p.extra());
        for _ in 0..10 {
            p.port(2300, false);
        }
        assert!(!p.extra());
        for _ in 0..25 {
            p.port(500, false);
        }
        assert!(p.extra());
    }
}
