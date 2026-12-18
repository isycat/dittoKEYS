//! Balanced key-edge and USB phases. Run the actual debounce paths and
//! report sub-5 ms observations separately, without correcting timestamps.
use crate::{Cpu, Machine, Packet, bench::*, run_phase, usb};
use std::{env, ffi::OsStr};

#[derive(Default)]
pub(super) struct Sweep {
    pub onsets: Vec<u64>,
    pub requests: Vec<u64>,
    service: Vec<u64>,
    observations: Vec<u64>,
    remap: bool,
}

impl Sweep {
    pub fn new(remap: bool, frame: u64) -> Self {
        let via = match env::var("CTRL_EDGE_SWEEP").as_deref() {
            Ok("idle") => false,
            Ok("via") => true,
            _ => panic!("expected CTRL_EDGE_SWEEP=idle or via"),
        };
        Self::schedule(remap, frame, via)
    }

    fn schedule(remap: bool, frame: u64, via: bool) -> Self {
        let mut s = Self {
            remap,
            ..Self::default()
        };
        for i in 0..COUNT {
            let t = if remap {
                FIRST + i / GROUP * CYCLE + i % GROUP * INTERVAL
            } else {
                START + i * PERIOD
            };
            // Visit all 16 bin centers once per modifier, with the
            // permutation rotated to vary each arrow's relative phase.
            let bin = (5 * i + 3 * (i / GROUP)) % GROUP;
            let edge = t / 1000 * 1000 + (2 * bin + 1) * 1000 / (2 * GROUP);
            s.onsets.push(edge);
            if via {
                // One read on the first frame >= 4 ms after each closure.
                s.requests
                    .push((edge + 4000 - frame).div_ceil(1000) * 1000 + frame);
            }
        }
        s
    }

    fn hold(&self) -> u64 {
        if self.remap { TAP_US } else { HOLD }
    }

    pub fn sample(&mut self, row: u32, now: u64) -> u8 {
        if row != if self.remap { 10 } else { 3 } {
            return if self.remap { remap_keys(row, now) } else { 0 };
        }
        let i = self.onsets.partition_point(|&us| us <= now);
        let down = i != 0 && now - self.onsets[i - 1] < self.hold();
        if down != (self.observations.len() % 2 == 1) {
            self.observations.push(now);
        }
        match (down, self.remap) {
            (false, _) => 0,
            (true, false) => 2,
            (true, true) if (i - 1) % 4 < 2 => 1 << 4,
            (true, true) => 1 << 6,
        }
    }

    pub fn due(&self, now: u64) -> bool {
        self.requests
            .get(self.service.len())
            .is_some_and(|&t| now >= t)
    }
    pub fn interrupt(&self, m: &Machine) -> u64 {
        self.requests
            .get(self.service.len())
            .map_or(u64::MAX, |&us| m.epoch + us * m.rate)
    }
    pub fn respond(&mut self, us: u64) {
        self.service
            .push(us.checked_sub(self.requests[self.service.len()]).unwrap());
    }

    pub fn diagnostics(
        &self,
        m: &Machine,
        samples: &[[(u64, Packet); 2]],
        scans: &[u64],
    ) -> Vec<[u64; 2]> {
        assert_eq!(self.service.len(), self.requests.len());
        assert_eq!(self.observations.len(), 2 * samples.len());
        if !self.service.is_empty() {
            println!(
                "{} matched VIA reads, scheduled OUT to response ready µs {:?}",
                self.service.len(),
                stats(&self.service)
            );
        }
        println!(
            "row-zero median/p99/max µs [{}, {}, {}], epoch modulo 1 ms {} µs",
            scans[scans.len() / 2] / m.rate,
            scans[scans.len() * 99 / 100] / m.rate,
            scans.last().unwrap() / m.rate,
            m.epoch % 1000
        );
        let mut edges = vec![[0; 2]; samples.len()];
        for k in 0..2 {
            let mut columns = [const { Vec::new() }; 4];
            let mut early = 0;
            let mut first_poll = [0usize; 3];
            let mut floors = [const { Vec::new() }; 3];
            let mut bins = [0; 16];
            for (i, pair) in samples.iter().enumerate() {
                let edge = self.onsets[i] + k as u64 * self.hold();
                bins[((m.epoch + edge) % 1000 * 16 / 1000) as usize] += 1;
                let observed = self.observations[2 * i + k];
                let begin = m.reports.partition_point(|p| p.0 < edge);
                let first = m.reports[begin].0;
                let target = pair[k].0;
                let host = m.arrived(target);
                assert!(edge <= observed && observed <= first && first <= target);
                let times = [
                    observed - edge,
                    first - observed,
                    target - first,
                    host - target,
                ];
                early += usize::from(first - observed < 5000);
                // This is a lower bound, not a replacement measurement.
                // It includes the actual row wait but no scan or USB cost.
                let earliest = m.arrived(observed + 5000);
                count(&mut first_poll, m.arrived(first), earliest);
                if self.remap && !m.qmk {
                    // The host can consume only one keyboard packet per poll.
                    // Even instant processing has to serialize every preceding
                    // packet. Omit deliberate tap waits to keep this optimistic.
                    let preceding = m.reports.partition_point(|p| p.0 < target) - begin;
                    let serial = preceding as u64 * 1000;
                    for (data, instant) in
                        floors.iter_mut().zip([edge + 5000, observed + 5000, first])
                    {
                        let due = m.arrived(instant) + serial;
                        assert!(due <= host, "keyboard packets shared a USB poll");
                        data.push(due - edge);
                    }
                }
                edges[i][k] = host - edge;
                for (col, t) in columns.iter_mut().zip(times) {
                    col.push(t);
                }
            }
            assert_eq!(bins, [4; 16], "unbalanced time strata");
            if !m.qmk {
                assert_eq!(
                    early, 0,
                    "Rust submitted a packet inside the 5 ms stability window"
                );
            }
            let label = ["press", "release"][k];
            if self.remap && !m.qmk {
                let [edge, row, first] = floors.map(|times| stats(&times));
                println!(
                    "{label} optimistic target median/p95 µs with identical packet order: edge+5ms {:?}, row+5ms {:?}, actual first submit {:?}",
                    &edge[..2],
                    &row[..2],
                    &first[..2]
                );
            }
            println!(
                "{label} median/p95/max µs: edge→row {:?}, row→first submit {:?}, first→target submit {:?}, target→USB {:?}; {early}/64 first submits <5 ms after row",
                stats(&columns[0]),
                stats(&columns[1]),
                stats(&columns[2]),
                stats(&columns[3])
            );
            println!(
                "{label} first packet before/on/after the first USB poll following row + 5 ms: {first_poll:?}"
            );
        }
        edges
    }
}

fn count(counts: &mut [usize; 3], a: u64, b: u64) {
    use std::cmp::Ordering::*;
    counts[match a.cmp(&b) {
        Less => 0,
        Equal => 1,
        Greater => 2,
    }] += 1;
}

fn stats(values: &[u64]) -> [u64; 3] {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    [sorted[n / 2], sorted[n * 95 / 100], sorted[n - 1]]
}

// Each cohort contains indices of the actual transformed arrow taps.
// The first two cohorts describe deliberate host-visible packet sequences.
// A change of direction is classified separately from a repeated arrow.
fn cohorts(frame: u64, packets: &[(u64, Packet)], rust: &[[u64; 2]], reference: &[[u64; 2]]) {
    let s = Sweep::schedule(true, frame, false);
    let mut groups = [const { Vec::new() }; 8];
    for (i, &edge) in s.onsets.iter().enumerate() {
        let first = packets.partition_point(|p| p.0 < edge);
        let kind = if i % GROUP as usize == 0 {
            if packets[first].1[2] == 0x71 { 0 } else { 1 }
        } else if i % 2 == 0 {
            2
        } else {
            3
        };
        groups[kind].push(i);
        groups[4 + i / GROUP as usize].push(i);
    }
    for (label, indices) in [
        "F22 first",
        "other first",
        "direction switch",
        "repeat",
        "Alt",
        "Ctrl",
        "Ctrl+Alt",
        "Ctrl+Shift",
    ]
    .into_iter()
    .zip(groups)
    {
        let mut counts = [[0; 3]; 2];
        for &i in &indices {
            for (k, c) in counts.iter_mut().enumerate() {
                count(c, rust[i][k], reference[i][k]);
            }
        }
        println!(
            "{label} n={} Rust faster/equal/slower press {:?} release {:?}",
            indices.len(),
            counts[0],
            counts[1]
        );
    }
    for (k, label) in ["press", "release"].into_iter().enumerate() {
        let limits = stats(&reference.iter().map(|p| p[k]).collect::<Vec<_>>());
        let need = [rust.len() / 2, rust.len() * 95 / 100].map(|rank| rank + 1);
        let shortfall = [0, 1]
            .map(|i| need[i].saturating_sub(rust.iter().filter(|p| p[k] < limits[i]).count()));
        println!(
            "{label} additional samples needed below v12 median/p95 {:?} µs: {shortfall:?}",
            &limits[..2]
        );
    }
}

pub(super) fn request() -> [u8; 32] {
    let mut p = [0; 32];
    p[..4].copy_from_slice(&[0x12, 0, 0, 28]);
    p
}
pub(super) fn reply() -> [u8; 32] {
    let mut p = request();
    for (out, key) in p[4..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(isycat::DEFAULT.keys[0])
    {
        *out = key.code.to_be_bytes();
    }
    p
}

pub(super) fn read_via(cpu: &mut Cpu) {
    let m = cpu.get_data();
    assert!(m.qmk);
    assert_eq!(m.usb.raw_count, crate::lighting::SETUP_PACKETS);
    usb::qmk_exchange(cpu, request(), reply());
    let m = cpu.get_data_mut();
    let now = m.elapsed_us();
    m.sweep.as_mut().unwrap().respond(now);
    m.via_interrupt = m.sweep.as_ref().unwrap().interrupt(m);
}

pub(super) fn run(rust: &OsStr, qmk: &OsStr) {
    assert_eq!(isycat::Config::default().settings.debounce, 5);
    let mut misses = Vec::new();
    let mut pairs = Vec::new();
    for frame in [0, 250, 500, 750] {
        println!("Balanced sweep, USB phase {frame} µs");
        let (a, r) = run_phase(rust, &mut vec![], false, Some(frame));
        let (b, q) = run_phase(qmk, &mut vec![], false, Some(frame));
        assert!(
            a.iter().map(|p| p.1).eq(b.iter().map(|p| p.1)),
            "HID traces differ at phase {frame}"
        );
        println!("{} identical keyboard reports", a.len());
        let (r, q) = (r.unwrap(), q.unwrap());
        for name in r.missed(&q) {
            misses.push((frame, name));
        }
        if env::var_os("CTRL_BENCH_REMAP").is_some() {
            cohorts(frame, &a, &r.edges, &q.edges);
        }
        pairs.extend(r.edges.into_iter().zip(q.edges));
    }
    for k in 0..2 {
        let label = ["press", "release"][k];
        let mut counts = [0usize; 3];
        let mut rust = Vec::new();
        let mut reference = Vec::new();
        for (r, q) in &pairs {
            count(&mut counts, r[k], q[k]);
            rust.push(r[k]);
            reference.push(q[k]);
        }
        println!(
            "Paired {label} Rust faster/equal/slower {counts:?}; USB median/p95/max µs Rust {:?} v12 {:?}",
            stats(&rust),
            stats(&reference)
        );
    }
    println!("Strict gates missed (USB phase µs, metric): {misses:?}");
    if env::var_os("CTRL_COMPARE").is_some() {
        assert!(misses.is_empty(), "did not beat v12 in every phase");
    }
}

#[test]
fn release_floor_includes_all_sixteen_usb_offsets() {
    // With no row or processing cost the release still has to wait for
    // debounce and then one USB poll. The upper median is sample 33.
    for frame in [0, 250, 500, 750] {
        let s = Sweep::schedule(true, frame, true);
        let floor = s
            .onsets
            .iter()
            .map(|&start| {
                let edge = start + s.hold();
                let next = frame + ((edge + 5000 - frame) / 1000 + 1) * 1000;
                next - edge
            })
            .collect::<Vec<_>>();
        assert_eq!(stats(&floor), [5532, 5969, 5969]);
        assert_eq!(floor.iter().filter(|&&t| t < 5532).count(), 32);
    }
}

#[test]
fn all_modifiers_cover_the_entire_tick_at_each_poll_phase() {
    for frame in [0, 250, 500, 750] {
        for remap in [false, true] {
            let mut test = Sweep::schedule(remap, frame, true);
            let row = if remap { 10 } else { 3 };
            for group in 0..4 {
                let mut bins = [0; 16];
                for i in group * 16..(group + 1) * 16 {
                    let edge = test.onsets[i];
                    bins[((edge + 1000 - frame) % 1000 * 16 / 1000) as usize] += 1;
                    assert_eq!(test.requests[i] % 1000, frame);
                    assert!((4000..5000).contains(&(test.requests[i] - edge)));
                    assert_eq!(test.sample(row, edge - 1), 0);
                    let bit = if !remap {
                        2
                    } else if i % 4 < 2 {
                        16
                    } else {
                        64
                    };
                    assert_eq!(test.sample(row, edge), bit);
                    assert_eq!(test.sample(row, edge + test.hold() - 1), bit);
                    assert_eq!(test.sample(row, edge + test.hold()), 0);
                }
                assert_eq!(bins, [1; 16]);
            }
            assert_eq!(test.observations.len(), 128);
        }
    }
}
