use keyboard_core::{engine::Engine, typing::Typing};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameMode {
    pub active: bool,
    pub follow: bool,
    pub swap: bool,
    pub target: u16,
    pub bypass: bool,
    pub led: bool,
}
impl GameMode {
    pub fn sync<const N: usize>(
        &mut self,
        engine: &mut Engine<N>,
        typing: &Typing,
        locks: u8,
        now: u32,
    ) {
        if self.follow && !typing.owns_lock(now) {
            self.active = locks & 1 != 0
        }
        engine.substitute = (self.swap && !self.active).then_some((0x3a, self.target));
        engine.bypass = self.bypass && self.active;
    }
    /// True requests a physical Num Lock tap once modifiers are released.
    pub fn toggle(&mut self, typing: &mut Typing) -> bool {
        if !self.follow {
            self.active = !self.active;
            false
        } else {
            !typing.keep_lock()
        }
    }
}
#[test]
fn game_and_alt_codes() {
    let mut game = crate::GAME;
    let mut engine = Engine::<88>::new(crate::SETTINGS);
    let mut t = Typing::new(crate::TIMING);
    game.sync(&mut engine, &t, 0, 0);
    assert_eq!(engine.substitute, Some((58, 0x472)));
    t.start("å");
    for now in 0..100 {
        t.poll(now, u8::from(now > 10), engine.report(), |_| true);
        game.sync(&mut engine, &t, u8::from(now > 10), now);
        assert!(!game.active);
    }
    assert!(!game.toggle(&mut t));
    game.sync(&mut engine, &t, 1, 100);
    assert!(game.active);
    assert!(engine.substitute.is_none());
}
