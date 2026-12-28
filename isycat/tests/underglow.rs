use isycat::{Config, EdgePaint, Text, board::edge_index, lighting::rgb};

#[test]
fn all_edge_positions_round_trip_and_respect_the_zone() {
    let mut c = Config::default();
    let old = c.encode().unwrap();
    c.light.show_paint = true;
    c.light.under = 0;
    c.light.hsv[2] = 0;
    c.light.zone = 0;
    let mut seen = [false; 32];
    for led in isycat::board::LEDS.iter().filter(|l| l.key.is_none()) {
        let i = edge_index(led.perimeter);
        assert!(!seen[i]);
        seen[i] = true;
        c.edge_paint[i] = EdgePaint::Custom([led.perimeter, 255, 190]);
    }
    assert!(seen.into_iter().all(|v| v));
    c.edge_paint[0] = EdgePaint::Palette(15);
    c.palette[14] = [9, 128, 180];
    let loaded = Config::decode(&c.encode().unwrap()).unwrap();
    assert_eq!(loaded, c);
    assert_eq!(loaded.edge_colours()[0], Some(c.palette[14]));
    for led in isycat::board::LEDS.iter().filter(|l| l.key.is_none()) {
        let paint = loaded.edge_colours()[edge_index(led.perimeter)];
        for zone in 0..4 {
            let mut l = loaded.light;
            l.zone = zone;
            let actual = l.pixel(*led, 0, None, paint, None);
            assert_eq!(
                actual,
                if zone % 2 == 0 {
                    rgb(paint.unwrap())
                } else {
                    [0; 3]
                }
            );
            l.under = 4;
            assert_eq!(l.pixel(*led, 0, None, paint, None), [0; 3]);
        }
    }
    assert!(c.restore_or_default(&old));
    assert!(!c.has_edge_paint());
    assert_eq!(c.encode(), Some(old));
}

#[test]
fn full_pool_never_truncates_paint_or_macros() {
    let mut c = Config::default();
    c.texts.fill(Text::EMPTY);
    c.edge_paint.fill(EdgePaint::Custom([1, 2, 3]));
    let n = c.macro_capacity() - 8;
    assert!(c.macros.replace(0, &vec![b'a'; n]));
    let bytes = c.encode().unwrap();
    assert_eq!(Config::decode(&bytes), Some(c.clone()));
    assert!(c.macros.replace(0, &vec![b'a'; n + 1]));
    assert!(c.encode().is_none());
}
