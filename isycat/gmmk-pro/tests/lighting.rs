use isycat_gmmk_pro::{
    ORIGINAL,
    lighting::{Lighting, ScrollTarget},
};
use keyboard_core::Binding;

#[test]
fn indicator_follows_live_scroll_binding_or_falls_back_to_bars() {
    for leds in [&gmmk_pro_rev1::LEDS[..], &gmmk_pro_rev2::LEDS[..]] {
        let mut lights = Lighting::default();
        lights.action(0x7820);
        lights.action(0x7e09);
        lights.action(0x7820);
        assert_eq!(lights.light.zone, 3);
        let mut map = ORIGINAL;
        let count = |lights: &Lighting, map: &_| {
            lights
                .frames(map, leds, true, 0, None)
                .iter()
                .flat_map(|f| f.pwm())
                .filter(|&&b| b != 0)
                .count()
        };
        assert_eq!(count(&lights, &map), 16);
        let key = leds.iter().find_map(|led| led.key).unwrap();
        map.keys[0][key] = Binding {
            code: 0x47,
            name: "ScrollLock",
            shift: None,
        };
        assert_eq!(count(&lights, &map), 1);
        lights.target = ScrollTarget::Both;
        assert_eq!(count(&lights, &map), 17);
        lights.target = ScrollTarget::Bars;
        assert_eq!(count(&lights, &map), 16);
        lights.light.scroll = None;
        assert_eq!(count(&lights, &map), 0);
    }
}
