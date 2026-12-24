//! Material Expressive selection and press feedback. Only this modifier reads
//! the animated values. Hit testing, labels and measured bounds stay fixed.
use super::{controls::*, editor};
use compost_components::{
    canvas::{DrawScope, draw_behind},
    modifier::ModifierExt as _,
    shape_def::{RoundedCorner, Shape},
};
use compost_foundation::modifier::InteractionState;
use compost_ui::{
    BuildModifierNode, Dp, Modifier, ModifierBuildContext, State,
    modifier::ModifierCapabilityExt as _, with_frame_time,
};

/// The mark behind a place in the rail.
pub fn indicator(
    m: Modifier,
    selected: bool,
    interaction: State<InteractionState>,
    radius: f64,
) -> Modifier {
    m.push_build(Indicator {
        selected,
        interaction,
        active: ACCENT_BG,
        idle: None,
        radius,
        resting_radius: radius,
        ends: None,
    })
}

/// The line under a chosen tab. It grows from its middle.
pub fn underline(
    m: Modifier,
    chosen: bool,
    interaction: State<InteractionState>,
    shape: Shape,
) -> Modifier {
    m.push_build(Underline {
        chosen,
        interaction,
        shape,
    })
}
/// One option of a connected group. The chosen one is round all over.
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
        idle: Some(idle),
        radius: 16.,
        resting_radius: 4.,
        ends: Some((first, last)),
    })
}

/// A pill that squares its corners while it is pressed.
pub fn squaring(
    m: Modifier,
    interaction: State<InteractionState>,
    ground: u32,
    radii: [f64; 2],
) -> Modifier {
    m.push_build(Squaring {
        interaction,
        ground,
        radii,
    })
}

/// The track and knob of a switch.
pub fn knob(m: Modifier, on: bool, interaction: State<InteractionState>) -> Modifier {
    m.push_build(Knob { on, interaction })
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
/// Follow the target with the shared springs. Only the modifier that reads
/// the result repaints.
fn follow(ctx: &mut ModifierBuildContext, target: Pose) -> Pose {
    let enabled = ctx.state(editor::motion_enabled).get();
    let goal = ctx.state(|| target);
    let pose = ctx.state(|| target);
    goal.set_if_changed(target);
    if !enabled {
        return target;
    }
    let current = pose.get();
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
    current
}
struct Indicator {
    selected: bool,
    interaction: State<InteractionState>,
    active: u32,
    idle: Option<u32>,
    radius: f64,
    ends: Option<(bool, bool)>,
    resting_radius: f64,
}
impl BuildModifierNode for Indicator {
    fn materialize(&self, ctx: &mut ModifierBuildContext) -> Option<Modifier> {
        let pressed = self.interaction.with(InteractionState::is_pressed);
        let current = follow(ctx, Pose::at((self.selected, pressed)));
        let selection = current.selection.value;
        let press = current.press.value.clamp(0., 1.);
        let t = selection.clamp(0., 1.);
        let rest = state_ground(self.idle, self.interaction);
        let fill = rest.lerp(&state_ground(Some(self.active), self.interaction), t);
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
        let reveal = if self.ends.is_none() && self.selected {
            0.32 * (1. - t)
        } else {
            0.
        };
        Some(Modifier::new().background_with_scaled_shape(fill, shape, [1. - reveal, 1.]))
    }
}
struct Underline {
    chosen: bool,
    interaction: State<InteractionState>,
    shape: Shape,
}
impl BuildModifierNode for Underline {
    fn materialize(&self, ctx: &mut ModifierBuildContext) -> Option<Modifier> {
        let pressed = self.interaction.with(InteractionState::is_pressed);
        let t = follow(ctx, Pose::at((self.chosen, pressed)))
            .selection
            .value
            .clamp(0., 1.);
        (t > 0.).then(|| {
            Modifier::new().background_with_scaled_shape(faint(ACCENT, t), self.shape, [t, 1.])
        })
    }
}
struct Squaring {
    interaction: State<InteractionState>,
    ground: u32,
    radii: [f64; 2],
}
impl BuildModifierNode for Squaring {
    fn materialize(&self, ctx: &mut ModifierBuildContext) -> Option<Modifier> {
        let pressed = self.interaction.with(InteractionState::is_pressed);
        let press = follow(ctx, Pose::at((false, pressed))).press.value;
        let [rest, end] = self.radii;
        let radius = (rest + (end - rest) * f64::from(press)).max(0.);
        Some(Modifier::new().background_with_shape(
            state_ground(Some(self.ground), self.interaction),
            rounded(radius),
        ))
    }
}
struct Knob {
    on: bool,
    interaction: State<InteractionState>,
}
impl BuildModifierNode for Knob {
    fn materialize(&self, ctx: &mut ModifierBuildContext) -> Option<Modifier> {
        let t = follow(ctx, Pose::at((self.on, false)))
            .selection
            .value
            .clamp(0., 1.);
        let track = state_ground(Some(ACCENT_BG), self.interaction)
            .lerp(&state_ground(Some(ACCENT), self.interaction), t);
        let knob = color(INK).lerp(&color(HIGH), t);
        Some(draw_behind(Modifier::new(), move |scope: DrawScope| {
            let (w, h) = (scope.width, scope.height);
            // The knob keeps a twelfth of the height round it on every side.
            let inset = h / 12.;
            scope.draw_round_rect([0., 0.], [w, h], h / 2., track);
            scope.draw_circle([h / 2. + (w - h) * t, h / 2.], h / 2. - inset, knob);
        }))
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
