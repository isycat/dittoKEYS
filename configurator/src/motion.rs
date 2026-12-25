//! Material Expressive selection and press feedback. Only this modifier reads
//! the animated values. Hit testing, labels and measured bounds stay fixed.
use super::{controls::*, editor};
use compost_components::modifier::ModifierExt as _;
use compost_foundation::modifier::InteractionState;
use compost_ui::{
    BuildModifierNode, Modifier, ModifierBuildContext, State, modifier::ModifierCapabilityExt as _,
    with_frame_time,
};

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
