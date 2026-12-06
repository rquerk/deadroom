//! Gamepad mapping (twin-stick): left stick or d-pad moves, right stick aims, RT fires, LB/RB
//! switch weapons, A detonates charge packs, Start pauses. Reading the hardware is in
//! `platform.rs` (gilrs on desktop, the browser's Gamepad API on the web); both deliver
//! `PadState`s in the browser's "standard gamepad" button order, so everything here is shared.
//!
//! The aim is a direction only: the aim point (crosshair, grenade target) sits `AIM_DIST` cells
//! from the player in the direction of the right stick, and stays there when the stick is let go.

use macroquad::math::Vec2;
use sim::consts::AIM_PLANE_Z;
use sim::input::btn;
use sim::math::V3;

/// Gamepad buttons as bits, in the browser's "standard gamepad" order (gilrs buttons are mapped
/// onto the same bits).
pub mod pad_btn {
    pub const SOUTH: u32 = 1 << 0; // A / Cross
    pub const EAST: u32 = 1 << 1; // B / Circle
    pub const WEST: u32 = 1 << 2; // X / Square
    pub const NORTH: u32 = 1 << 3; // Y / Triangle
    pub const LB: u32 = 1 << 4; // L1
    pub const RB: u32 = 1 << 5; // R1
    pub const LT: u32 = 1 << 6; // L2
    pub const RT: u32 = 1 << 7; // R2
    pub const SELECT: u32 = 1 << 8;
    pub const START: u32 = 1 << 9; // Options
    pub const UP: u32 = 1 << 12;
    pub const DOWN: u32 = 1 << 13;
    pub const LEFT: u32 = 1 << 14;
    pub const RIGHT: u32 = 1 << 15;
}
use pad_btn::*;

/// Distance (cells) of the aim point from the player: where grenades land. The grenade range is
/// about 3.3 to 15.3 cells (SPEC §2.2); this is a comfortable middle.
pub const AIM_DIST: f64 = 6.0;
/// Stick deflection below this is ignored (worn sticks rest a little off centre).
const MOVE_DEAD_ZONE: f32 = 0.35;
/// The aim keeps its direction until the stick is pushed this far, so letting go of it (the
/// stick springs back through smaller deflections) does not swing the aim around.
const AIM_DEAD_ZONE: f32 = 0.5;

/// All gamepads together this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    /// Sticks, -1..1, y pointing down (as on screen).
    pub left: Vec2,
    pub right: Vec2,
    /// Buttons held down (`pad_btn` bits).
    pub held: u32,
    /// Buttons pressed since the last frame even if already released again (desktop only: gilrs
    /// reports press events; the browser only has held states).
    pub pressed: u32,
}

impl PadState {
    /// Several gamepads act as one: buttons of all, the stick pushed furthest.
    pub fn merge(pads: &[PadState]) -> PadState {
        let further = |a: Vec2, b: Vec2| if b.length() > a.length() { b } else { a };
        pads.iter().fold(PadState::default(), |m, p| PadState {
            left: further(m.left, p.left),
            right: further(m.right, p.right),
            held: m.held | p.held,
            pressed: m.pressed | p.pressed,
        })
    }
}

/// What the gamepad did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadFrame {
    /// `btn::UP|DOWN|LEFT|RIGHT|FIRE_HELD` while held.
    pub held: u8,
    pub fire_pressed: bool,
    pub fire_released: bool,
    pub detonate: bool,
    pub prev: bool,
    pub next: bool,
    pub pause: bool,
    /// The player touched the gamepad (a button went down or a stick is pushed): it takes over
    /// from the mouse.
    pub active: bool,
}

#[derive(Default)]
pub struct Gamepad {
    before: PadState,
    /// Aim direction (radians, 0 = east, clockwise on screen); kept when the stick is let go.
    pub aim: f64,
}

impl Gamepad {
    pub fn update(&mut self, now: PadState) -> PadFrame {
        let down = (now.held & !self.before.held) | now.pressed;
        let up = self.before.held & !now.held;
        let is = |bits: u32, b: u32| bits & b != 0;
        let aiming = now.right.length() >= AIM_DEAD_ZONE;
        if aiming {
            self.aim = (now.right.y as f64).atan2(now.right.x as f64);
        }
        let mut held = move_bits(now.left, now.held);
        if is(now.held, RT) {
            held |= btn::FIRE_HELD;
        }
        let f = PadFrame {
            held,
            fire_pressed: is(down, RT),
            // a tap gilrs saw between two frames is a press and a release at once
            fire_released: is(up, RT) || (is(now.pressed, RT) && !is(now.held, RT)),
            detonate: is(down, SOUTH),
            prev: is(down, LB),
            next: is(down, RB),
            pause: is(down, START),
            active: down != 0 || aiming || now.left.length() >= MOVE_DEAD_ZONE,
        };
        self.before = now;
        f
    }
}

/// Movement buttons from the left stick (snapped to 8 directions, like the keyboard: the
/// simulation only knows the four direction buttons) and the d-pad.
fn move_bits(stick: Vec2, held: u32) -> u8 {
    let mut b = 0;
    let len = stick.length();
    if len >= MOVE_DEAD_ZONE {
        // a component counts once the stick is within 67.5° of its axis (sin 22.5° ≈ 0.383)
        let t = 0.383 * len;
        if stick.y < -t {
            b |= btn::UP;
        }
        if stick.y > t {
            b |= btn::DOWN;
        }
        if stick.x < -t {
            b |= btn::LEFT;
        }
        if stick.x > t {
            b |= btn::RIGHT;
        }
    }
    for (pad, bit) in [(UP, btn::UP), (DOWN, btn::DOWN), (LEFT, btn::LEFT), (RIGHT, btn::RIGHT)] {
        if held & pad != 0 {
            b |= bit;
        }
    }
    b
}

/// The aim point on the aim plane for a gamepad aim direction.
pub fn aim_point(player: V3, aim: f64) -> V3 {
    V3::new(player.x + aim.cos() * AIM_DIST, player.y + aim.sin() * AIM_DIST, AIM_PLANE_Z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use macroquad::math::vec2;

    fn stick(x: f32, y: f32) -> PadState {
        PadState { left: vec2(x, y), ..Default::default() }
    }

    #[test]
    fn left_stick_snaps_to_eight_directions() {
        assert_eq!(move_bits(vec2(0.0, -1.0), 0), btn::UP);
        assert_eq!(move_bits(vec2(0.9, 0.2), 0), btn::RIGHT, "slightly off the axis is still straight");
        assert_eq!(move_bits(vec2(0.7, 0.7), 0), btn::RIGHT | btn::DOWN);
        assert_eq!(move_bits(vec2(-0.6, -0.6), 0), btn::LEFT | btn::UP);
        assert_eq!(move_bits(vec2(0.2, -0.2), 0), 0, "inside the dead zone");
        assert_eq!(move_bits(Vec2::ZERO, UP | LEFT), btn::UP | btn::LEFT, "d-pad");
    }

    #[test]
    fn right_stick_sets_the_direction_and_keeps_it_when_let_go() {
        let mut g = Gamepad::default();
        g.update(PadState { right: vec2(0.0, 1.0), ..Default::default() });
        assert!((g.aim - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "down on screen");
        g.update(PadState { right: vec2(-0.3, 0.0), ..Default::default() });
        assert!((g.aim - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "springing back does not turn");
    }

    #[test]
    fn trigger_fires_with_press_hold_and_release() {
        let mut g = Gamepad::default();
        let rt = PadState { held: RT, ..Default::default() };
        let f = g.update(rt);
        assert!(f.fire_pressed && f.held & btn::FIRE_HELD != 0 && !f.fire_released);
        let f = g.update(rt);
        assert!(!f.fire_pressed && f.held & btn::FIRE_HELD != 0);
        let f = g.update(PadState::default());
        assert!(f.fire_released && f.held & btn::FIRE_HELD == 0);
    }

    #[test]
    fn a_tap_between_frames_still_fires_once() {
        let mut g = Gamepad::default();
        let f = g.update(PadState { pressed: RT, ..Default::default() });
        assert!(f.fire_pressed && f.fire_released);
    }

    #[test]
    fn buttons_are_edges_not_repeats() {
        let mut g = Gamepad::default();
        let all = PadState { held: LB | RB | SOUTH | START, ..Default::default() };
        let f = g.update(all);
        assert!(f.prev && f.next && f.detonate && f.pause);
        let f = g.update(all);
        assert!(!f.prev && !f.next && !f.detonate && !f.pause);
    }

    #[test]
    fn activity_hands_control_to_the_gamepad() {
        let mut g = Gamepad::default();
        assert!(!g.update(stick(0.1, 0.0)).active, "a resting stick is not activity");
        assert!(g.update(stick(1.0, 0.0)).active);
        assert!(g.update(PadState { held: SELECT, ..Default::default() }).active);
    }

    #[test]
    fn merged_pads_take_the_furthest_stick_and_all_buttons() {
        let m = PadState::merge(&[
            PadState { left: vec2(0.2, 0.0), held: LB, ..Default::default() },
            PadState { left: vec2(0.0, -0.9), held: RT, ..Default::default() },
        ]);
        assert_eq!(m.left, vec2(0.0, -0.9));
        assert_eq!(m.held, LB | RT);
    }

    #[test]
    fn aim_point_is_at_the_fixed_distance() {
        let p = aim_point(V3::new(10.0, 5.0, 0.0), 0.0);
        assert!((p.x - (10.0 + AIM_DIST)).abs() < 1e-9 && (p.y - 5.0).abs() < 1e-9 && p.z == AIM_PLANE_Z);
    }
}
