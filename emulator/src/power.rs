//! Synthetic VBUS and unplug/replug challenge. ADC units are raw board counts.
use crate::Machine;
pub(super) const END_US: u64 = 3_600_000;
#[derive(Default)]
pub(super) struct Samples {
    vbus: Vec<u64>,
    cc: Vec<u64>,
}
impl Samples {
    pub(super) fn voltage(&mut self, us: u64) -> u16 {
        if us != 0 {
            self.vbus.push(us);
        }
        match us {
            250_000..280_000 => 2100,
            1_000_000..2_850_000 => 2350,
            _ => 2600,
        }
    }
    pub(super) fn extra(&mut self, us: u64) -> u16 {
        if us != 0 {
            self.cc.push(us);
        }
        if (3_000_000..3_230_000).contains(&us) {
            1800
        } else {
            0
        }
    }
}
// Permit one display frame of bus latency between a power decision and
// the corresponding write to each chip. GCR values are sampled at frame
// boundaries, so adjacent writes can span several 6 ms supply samples.
fn verify_current(history: &[(u64, u8)], wake: u64) {
    let milestones: Vec<_> = history
        .iter()
        .copied()
        .skip_while(|&(_, v)| v != 165)
        .filter(|&(_, v)| v == 0 || v == 165)
        .collect();
    let [(start, 165), (off, 0), (peak, 165), (min, 0), (end, 165)] = milestones[..] else {
        panic!("unexpected GCR extrema {milestones:?}");
    };
    assert!(
        start < 12_000 && (wake..wake + 13_000).contains(&off),
        "{milestones:?}"
    );
    assert!((890_000..915_000).contains(&peak), "{milestones:?}");
    assert!((1_520_000..1_545_000).contains(&min), "{milestones:?}");
    assert!((3_425_000..3_455_000).contains(&end), "{milestones:?}");
    for pair in history.windows(2) {
        let [(_, old), (us, new)] = *pair else {
            unreachable!()
        };
        if us <= off {
            continue;
        }
        let falling = (1_030_000..=min).contains(&us);
        let rising = (wake + 6_000..=peak).contains(&us) || (2_928_000..=end).contains(&us);
        assert!(
            old.abs_diff(new) <= 6 && (falling && old > new || rising && old < new),
            "unexpected GCR transition {pair:?}"
        );
    }
    println!("GCR extrema {milestones:?} (µs, register)");
}
pub(super) fn verify(m: &Machine) {
    let Samples { vbus, cc } = &m.power;
    assert!(
        (599..=601).contains(&vbus.len()),
        "VBUS samples {}",
        vbus.len()
    );
    assert!((326..=328).contains(&cc.len()), "CC samples {}", cc.len());
    let (normal, disabled) = if m.port_two {
        (0xe350, 0xe550)
    } else {
        (0xcb90, 0xce90)
    };
    let mut changes = m.shift.latches.clone();
    changes.dedup_by_key(|s| s.1);
    let transitions: Vec<_> = changes
        .into_iter()
        .skip_while(|&(_, word)| word != normal)
        .skip(1)
        .collect();
    let [(off, a), (wake, b), (cut, c), (replug, d)] = transitions[..] else {
        panic!("unexpected power transitions {transitions:?}");
    };
    assert_eq!([a, b, c, d], [normal & !16, normal, disabled, normal]);
    // The shift register must change immediately after the first catastrophic
    // conversion and after exactly 20 healthy samples, without a port reset.
    let first = |us| vbus.partition_point(|&t| t < us);
    for (time, idx) in [(off, first(250_000)), (wake, first(280_000) + 19)] {
        assert!(
            (vbus[idx]..vbus[idx] + 1_000).contains(&time),
            "latch {time} vs sample {}",
            vbus[idx]
        );
    }
    // The slow drop must exhaust LED current and then spend 201 ticks
    // at minimum before the port cuts out. Recovery requires unplug/replug.
    // In v12 the first five samples stay above threshold. There are 82
    // two-count decrements from 165 to 1 before the first underflow.
    assert_eq!(
        vbus.partition_point(|&t| t <= cut) - first(1_000_000),
        5 + 82 + 201
    );
    assert!(
        (3_280_000..3_300_000).contains(&replug),
        "port restored at {replug}"
    );
    println!(
        "{} VBUS and {} CC samples. LED shutdown/wake {off}/{wake} µs, port off/on {cut}/{replug} µs",
        vbus.len(),
        cc.len()
    );
    for history in m.led.current() {
        if std::env::var_os("CTRL_TRACE").is_some() {
            println!("GCR {history:?}");
        }
        verify_current(history, wake);
    }
    assert!(m.reports.is_empty() && m.consumer.is_empty());
}
