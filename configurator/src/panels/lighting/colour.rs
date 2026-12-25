use super::*;
use ditto::{colour_field, colour_picker};
use std::{cell::RefCell, rc::Rc, sync::Arc};

// Keep the exact channels while editing. The wire format folds RGB intensity
// and the LED brightness multiplier into one value.
fn encode([r, g, b, a]: [u8; 4], previous: [u8; 3], brightness_only: bool) -> [u8; 3] {
    let high = r.max(g).max(b);
    let v = ((u16::from(high) * u16::from(a) + 127) / 255) as u8;
    if brightness_only || high == 0 {
        return [previous[0], previous[1], v];
    }
    let delta = f32::from(high - r.min(g).min(b));
    if delta == 0. {
        return [previous[0], 0, v];
    }
    let [red, green, blue] = [r, g, b].map(f32::from);
    let sector = if high == r {
        (green - blue) / delta
    } else if high == g {
        2. + (blue - red) / delta
    } else {
        4. + (red - green) / delta
    };
    [
        (sector.rem_euclid(6.) * 42.5).round() as u8,
        (delta * 255. / f32::from(high)).round() as u8,
        v,
    ]
}

pub(in crate::panels) fn colour_selector(ui: Ui, which: usize, hsv: [u8; 3]) {
    let slot = if which == 2 {
        ui.with(|s| s.slot)
    } else {
        None
    };
    let rainbow = which == 1 && ui.with(|s| s.config.light.under == 3);
    compost_ui::key((which, slot, rainbow), || picker(ui, which, hsv, rainbow));
}

fn picker(ui: Ui, which: usize, hsv: [u8; 3], rainbow: bool) {
    let label = [
        "Effect colour",
        "Underglow colour",
        "Paint colour",
        "Caps Lock colour",
        "Scroll Lock colour",
        "F1 colour",
    ][which];
    let bounds = if which == 5 {
        ui.with(|s| {
            s.info()
                .game
                .items
                .iter()
                .find(|f| f.id == "led_brightness" && f.visible(&s.config))
                .map(|f| f.bounds)
        })
    } else {
        None
    };
    let draft = remember(|| None::<([u8; 3], [u8; 4])>);
    let [r, g, b] = isycat::lighting::rgb([hsv[0], hsv[1], 255]);
    let rgba = draft
        .get()
        .filter(|(stored, _)| *stored == hsv)
        .map_or([r, g, b, hsv[2]], |(_, raw)| raw);
    let [least, most] = bounds.map_or([0, 255], |b| [b.min, b.max]);
    // The colour itself. Its opacity says how bright the LED shows it.
    let change = move |to: [u8; 4], gesture| {
        if to == rgba {
            return;
        }
        let mut output = encode(to, hsv, to[..3] == rgba[..3]);
        output[2] = u32::from(output[2]).clamp(least, most) as u8;
        draft.set(Some((output, to)));
        set_colour(ui, which, output, gesture);
        if let 3 | 4 = which {
            // Point at the key this light belongs to.
            ui.with_mut(|s| {
                if let Some(key) = s.info().defaults.locks[which - 3].key {
                    s.key = key
                }
            })
        }
    };
    if rainbow {
        amount(
            "LED brightness",
            hsv[2].into(),
            least,
            most,
            1,
            None,
            move |v, id| {
                let [r, g, b, _] = rgba;
                change([r, g, b, v as u8], id)
            },
        );
        return;
    }
    let [r, g, b, a] = rgba;
    let colour = Color::from_srgba8(r, g, b, a);
    let gesture = remember(|| Rc::new(RefCell::new(Arc::new(())))).get();
    // The brush's colour is what the Paint tab is for, so it lies open.
    if which == 2 {
        // The picker doesn't say where a change ends. A pause does.
        const PAUSE: std::time::Duration = std::time::Duration::from_millis(600);
        let last = remember(|| Rc::new(RefCell::new(None::<compost_ui::time::Instant>))).get();
        colour_picker(colour, move |to: Color| {
            let now = compost_ui::time::Instant::now();
            if last
                .replace(Some(now))
                .is_none_or(|t| now.duration_since(t) > PAUSE)
            {
                gesture.replace(Arc::new(()));
            }
            change(to.to_srgba8(), gesture.borrow().clone())
        })
        .opacity(true);
        return;
    }
    property_row("Colour", move || {
        let (live, ends) = (gesture.clone(), gesture.clone());
        colour_field(
            colour,
            move |to: Color| change(to.to_srgba8(), ends.replace(Arc::new(()))),
            label,
        )
        .modifier(weight(1.))
        .opacity(true)
        .on_live(move |to: Color| change(to.to_srgba8(), live.borrow().clone()));
    });
}
#[test]
fn led_brightness_and_rgb() {
    for (rgb, hue) in [([255, 0, 0], 0), ([0, 255, 0], 85), ([0, 0, 255], 170)] {
        let [r, g, b] = rgb;
        for a in [0, 1, 128, 255] {
            assert_eq!(encode([r, g, b, a], [0; 3], false), [hue, 255, a]);
        }
    }
    assert_eq!(encode([128, 0, 0, 128], [0; 3], false), [0, 255, 64]);
    assert_eq!(
        encode([255, 255, 255, 120], [96, 20, 255], false),
        [96, 0, 120]
    );
    assert_eq!(encode([0, 0, 0, 255], [96, 20, 255], false), [96, 20, 0]);
    for h in 0..=255 {
        let [r, g, b] = isycat::lighting::rgb([h, 127, 255]);
        assert_eq!(encode([r, g, b, 0], [h, 127, 255], true), [h, 127, 0]);
    }
}
