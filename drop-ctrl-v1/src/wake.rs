//! One remote resume request per host-authorized USB L2 suspend.
#[derive(Default)]
pub struct Wake {
    start: Option<u32>,
    pressed: Option<u32>,
    requested: bool,
}

impl Wake {
    pub fn poll(&mut self, now: u32, allowed: bool, new_press: bool, debounce: u32) -> bool {
        if !allowed {
            *self = Self::default();
            return false;
        }
        let start = *self.start.get_or_insert(now);
        if !new_press {
            self.pressed = None;
            return false;
        }
        let pressed = *self.pressed.get_or_insert(now);
        if self.requested || now.wrapping_sub(start) < 6 || now.wrapping_sub(pressed) < debounce {
            return false;
        }
        self.requested = true;
        true
    }
}

#[test]
fn host_permission_bounce_and_rollover() {
    let mut w = Wake::default();
    assert!(!w.poll(0, false, true, 5));
    assert!(!w.poll(u32::MAX - 4, true, true, 5));
    assert!(!w.poll(0, true, true, 5));
    assert!(w.poll(1, true, true, 5));
    assert!(!w.poll(10, true, true, 5));
    assert!(!w.poll(20, false, false, 5));
    assert!(!w.poll(30, true, true, 5));
    assert!(!w.poll(33, true, false, 5));
    assert!(!w.poll(38, true, true, 5));
    assert!(w.poll(43, true, true, 5));
}
