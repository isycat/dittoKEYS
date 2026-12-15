//! Material Expressive selection and press feedback. Only this modifier reads
//! the animated values. Hit testing, labels and measured bounds stay fixed.
use super::{color, editor};
use compost_components::{
    modifier::ModifierExt as _,
    shape_def::{RoundedCorner, Shape},
};
use compost_foundation::modifier::InteractionState;
use compost_ui::{
    BuildModifierNode, Dp, Modifier, ModifierBuildContext, State,
    modifier::ModifierCapabilityExt as _, with_frame_time,
};

pub fn indicator(
    m: Modifier,
    selected: bool,
    interaction: State<InteractionState>,
    active: u32,
    idle: u32,
    radius: f64,
) -> Modifier {
    m.push_build(Indicator {
        selected,
        interaction,
        active,
        idle,
        radius,
        ends: None,
        resting_radius: radius,
    })
}

pub fn segmented(
    m: Modifier,
    selected: bool,
    interaction: State<InteractionState>,
    active: u32,
    idle: u32,
    first: bool,
    last: bool,
) -> Modifier {
    m.push_build(Indicator {
        selected,
        interaction,
        active,
        idle,
        radius: 20.,
        ends: Some((first, last)),
        resting_radius: 8.,
    })
}

pub fn button(
    m: Modifier,
    selected: bool,
    interaction: State<InteractionState>,
    active: u32,
    idle: u32,
    radii: [f64; 2],
) -> Modifier {
    m.push_build(Indicator {
        selected,
        interaction,
        active,
        idle,
        radius: radii[1],
        resting_radius: radii[0],
        ends: Some((false, false)),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spring {
    value: f32,
    velocity: f32,
}
impl Spring {
    fn at(value: f32) -> Self {
        Self {
            value,
            velocity: 0.,
        }
    }
    // Analytic solution for a unit-mass damped spring. Retargeting keeps the
    // current velocity even if another selection arrives mid-transition.
    fn advance(&mut self, goal: f32, dt: f32, stiffness: f32, damping: f32) {
        let distance = self.value - goal;
        if distance == 0. && self.velocity == 0. {
            return;
        }
        let decay = stiffness.sqrt() * damping;
        let frequency = (stiffness - decay * decay).sqrt();
        let attenuation = (-decay * dt).exp();
        let (sin, cos) = (frequency * dt).sin_cos();
        let b = (self.velocity + decay * distance) / frequency;
        self.value = goal + attenuation * (distance * cos + b * sin);
        self.velocity =
            attenuation * (self.velocity * cos - (decay * b + frequency * distance) * sin);
        if (self.value - goal).abs() < 0.002 && self.velocity.abs() < 0.1 {
            *self = Self::at(goal);
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
struct Pose {
    selection: Spring,
    press: Spring,
}
impl Pose {
    fn at((selected, pressed): (bool, bool)) -> Self {
        Self {
            selection: Spring::at(selected as u8 as f32),
            press: Spring::at(pressed as u8 as f32),
        }
    }
    fn advance(&mut self, goal: Self, dt: f32) -> bool {
        // M3 Expressive fast spatial and button group press specs.
        self.selection.advance(goal.selection.value, dt, 800., 0.6);
        self.press.advance(goal.press.value, dt, 1400., 0.9);
        *self != goal
    }
}
struct Indicator {
    selected: bool,
    interaction: State<InteractionState>,
    active: u32,
    idle: u32,
    radius: f64,
    ends: Option<(bool, bool)>,
    resting_radius: f64,
}
impl BuildModifierNode for Indicator {
    fn materialize(&self, ctx: &mut ModifierBuildContext) -> Option<Modifier> {
        let enabled = ctx.state(editor::motion_enabled).get();
        let (pressed, hovered) = self.interaction.with(|s| (s.is_pressed(), s.is_hovered()));
        let target = Pose::at((self.selected, pressed));
        let goal = ctx.state(|| target);
        let pose = ctx.state(|| target);
        goal.set_if_changed(target);
        let current = if enabled { pose.get() } else { target };
        if current != target {
            // The context keeps a single task while attached. It reads the
            // latest goal each frame and exits as soon as both springs settle.
            ctx.launch(async move {
                let mut last = None;
                loop {
                    let running = with_frame_time(|now| {
                        let dt = last.replace(now).map_or(1. / 60., |then| {
                            now.saturating_duration_since(then).as_secs_f32()
                        });
                        let end = goal.get();
                        pose.with_mut(|p| p.advance(end, dt))
                    })
                    .await;
                    if !running {
                        break;
                    }
                }
            });
        }
        let selection = current.selection.value;
        let press = current.press.value.clamp(0., 1.);
        let t = selection.clamp(0., 1.);
        let mut fill = color(self.idle).lerp(&color(self.active), t);
        if hovered || pressed || press > 0. {
            fill = fill.lerp(
                &color(0xffffff),
                0.045 * hovered as u8 as f32 + 0.07 * press,
            );
        }
        let (first, last) = self.ends.unwrap_or((true, true));
        let corner = |cap: bool| {
            let end = if cap {
                self.radius
            } else {
                self.resting_radius + (self.radius - self.resting_radius) * selection as f64
            };
            RoundedCorner::relative(0., Dp((end * (1. - 0.38 * f64::from(press))).max(2.)), 2.)
        };
        let shape = Shape::RoundedRectangle {
            top_left: corner(first),
            bottom_left: corner(first),
            top_right: corner(last),
            bottom_right: corner(last),
        };
        let reveal = if self.ends.is_none() {
            0.32 * (1. - t)
        } else {
            0.
        };
        let scale = if enabled {
            [1. - reveal - 0.085 * press, 1. - 0.095 * press]
        } else {
            [1.; 2]
        };
        Some(Modifier::new().background_with_scaled_shape(fill, shape, scale))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_spatial_rebounds_then_settles_at_different_refresh_rates() {
        for hz in [30., 60., 120., 144.] {
            let mut p = Pose::at((false, false));
            let goal = Pose::at((true, true));
            let mut rebound = false;
            for _ in 0..hz as usize {
                let moving = p.advance(goal, 1. / hz);
                rebound |= p.selection.value > 1.;
                if !moving {
                    break;
                }
            }
            assert!(rebound && p == goal);
        }
    }
    #[test]
    fn reverse_at_speed_and_snap_after_long_frame() {
        let mut p = Pose::at((false, false));
        let on = Pose::at((true, true));
        p.advance(on, 1. / 60.);
        let initial = p.selection.value;
        let off = Pose::at((false, false));
        assert!(p.advance(off, 1. / 120.));
        assert!(p.selection.value > initial);
        assert!(!p.advance(off, 2.));
        assert!(p == off);
    }
}
