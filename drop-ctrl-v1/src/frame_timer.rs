/// Millisecond frame scheduling with the fractional part carried forward.
/// A delayed transfer skips missed frames instead of queuing catch-up work.
#[derive(Default)]
pub(crate) struct FrameTimer {
    pub(crate) last: u32,
    fraction: u32,
}

impl FrameTimer {
    pub(crate) fn due(&mut self, now: u32, fps: u8) -> bool {
        let elapsed = now.wrapping_sub(self.last);
        let frames = elapsed
            .saturating_mul(u32::from(fps))
            .saturating_add(self.fraction);
        if frames < 1000 {
            return false;
        }
        self.fraction = frames % 1000;
        self.last = now;
        true
    }
}

#[test]
fn fractional_intervals_across_wrap() {
    for fps in [1, 24, 30, 60, 90, 120, 255] {
        let start = u32::MAX - 500;
        let mut timer = FrameTimer {
            last: start,
            fraction: 0,
        };
        let mut count = 0;
        for ms in 1..=1000 {
            let now = start.wrapping_add(ms);
            count += u16::from(timer.due(now, fps));
            assert!(!timer.due(now, fps));
        }
        assert_eq!(count, u16::from(fps));
    }
}

#[test]
fn rate_changes_and_dma_stalls() {
    let mut timer = FrameTimer::default();
    assert!(timer.due(12, 90));
    assert!(!timer.due(23, 60));
    assert!(timer.due(28, 60));
    assert!(timer.due(100, 60));
    assert!(!timer.due(101, 60));
}
