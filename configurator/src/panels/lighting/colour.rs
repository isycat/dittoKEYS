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
        setting_amount(
            "LED brightness",
            (
                hsv[2].into(),
                ui.with(|s| s.info().defaults.under_hsv[2].into()),
            ),
            least..=most,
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
    // The brush's colour is what the Paint tab is for, so it lies open.
    if which == 2 {
        use compost_ui::{DownRequirement, PointerEventPass, PressKeyEventType};
        // Observe the press before the picker edits and the release after
        // it finishes. A pause mid-drag must not split an undo step.
        let drag = remember(|| None::<Arc<()>>);
        let strokes = Modifier::new().pointer_input_once(move |mut input| async move {
            input
                .await_each_gesture(move |mut scope| async move {
                    let Some(down) = scope
                        .await_first_down(
                            PointerEventPass::Initial,
                            Some(PressKeyEventType::Left),
                            DownRequirement::Any,
                        )
                        .await
                    else {
                        return;
                    };
                    drag.set(Some(Arc::new(())));
                    scope
                        .wait_for_up_or_cancellation(
                            PointerEventPass::Final,
                            down.change.pointer_id,
                        )
                        .await;
                    drag.set(None);
                })
                .await;
        });
        colour_picker(colour, move |to: Color| {
            change(to.to_srgba8(), drag.get().unwrap_or_default())
        })
        .modifier(strokes)
        .opacity(true);
        return;
    }
    let gesture = remember(|| Rc::new(RefCell::new(Arc::new(())))).get();
    let default = ui.with(|s| {
        let d = &s.info().defaults;
        match which {
            0 => d.hsv,
            1 => d.under_hsv,
            3 | 4 => d.locks[which - 3].colour,
            5 => d.game_colour,
            _ => unreachable!(),
        }
    });
    let set = move |v| {
        draft.set(None);
        set_colour(ui, which, v, Arc::new(()));
    };
    property_row("Colour", move || {
        let (live, ends) = (gesture.clone(), gesture.clone());
        // A colour picker has no initial text focus. Give its popup the
        // keyboard so Compost can dismiss it on Escape even after a drag.
        use compost_ui::{FocusRequester, modifier::FocusModifierExt as _};
        let layers = ditto::Layers::default().frame(|content| {
            let focus = remember(FocusRequester::new).get();
            compost_ui::launch((), async move {
                focus.request_focus();
            });
            boxed()
                .modifier(Modifier::new().focus_requester(focus).focus_target())
                .propagate_min_constraints(true)
                .children(move || content.render());
        });
        ditto::with_layers(layers, move || {
            colour_field(
                colour,
                move |to: Color| change(to.to_srgba8(), ends.replace(Arc::new(()))),
                label,
            )
            .modifier(weight(1.))
            .opacity(true)
            .on_live(move |to: Color| change(to.to_srgba8(), live.borrow().clone()));
        });
    })
    .changed_optional((hsv != default).then(|| hsv_text(default)))
    .on_back(move || set(default))
    .menu(move || {
        setting_menu(
            hsv,
            Some(default),
            hsv_text(hsv),
            move |s| {
                let mut values = s.strip_prefix("HSV(")?.strip_suffix(')')?.split(',');
                let mut channel = || values.next()?.trim().parse::<u8>().ok();
                let value = [channel()?, channel()?, channel()?];
                (values.next().is_none() && (least..=most).contains(&u32::from(value[2])))
                    .then_some(value)
            },
            set,
        )
    });
}
// Preserve the hue even for a dark LED and avoid an RGB round trip.
fn hsv_text([h, s, v]: [u8; 3]) -> String {
    format!("HSV({h}, {s}, {v})")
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
