//! Touch controls for phones and tablets (twin-stick): a move stick on the left, an aim stick on the
//! right that fires while it is pushed, a tappable weapon row at the bottom and pause / detonate
//! buttons. All positions are window pixels.
//!
//! A finger landing on a drawn stick uses it as it is (touching its edge pushes it at once); a finger
//! landing elsewhere in the left half starts the move stick there, elsewhere in the right half the
//! aim stick. A quick tap on the right half fires once without changing the aim
//! (handy for barrels and mines).
//!
//! Whichever input was used last wins: a touch turns the controls on, a key press or mouse movement
//! turns them off again (`App::frame` calls `detect`), so hybrid devices need no setting.
//!
//! `update` takes the touches as plain data and draws nothing, so the logic is unit-tested below.

use crate::input::{Letterbox, VIEW_W};
use macroquad::prelude::{Rect, Touch, TouchPhase, Vec2, vec2};
use sim::input::btn;

/// Stick deflection below this fraction of the radius is ignored.
const DEAD_ZONE: f32 = 0.25;
/// A touch on the right half that ends within this time without leaving the dead zone is a tap.
const TAP_SECS: f64 = 0.3;
/// Mouse movement only switches back to mouse/keyboard this long after the last touch (some mobile
/// browsers send a fake mouse event after a touch).
const MOUSE_GRACE_SECS: f64 = 0.5;
/// Aim distance (cells) at a barely pushed / fully pushed aim stick; sets the grenade throw distance.
const AIM_DIST_MIN: f64 = 1.5;
const AIM_DIST_MAX: f64 = 8.0;
pub const WEAPON_SLOTS: usize = 10;

/// Where the controls are on the current screen.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub radius: f32,
    pub move_home: Vec2,
    pub aim_home: Vec2,
    pub pause: Rect,
    pub detonate: Rect,
    pub weapons: Rect,
    width: f32,
}

impl Layout {
    pub fn new(w: f32, h: f32, lb: &Letterbox) -> Layout {
        // relative to the height, so the controls are the same size on every screen
        let radius = h * 0.14;
        // in the letterbox side bars if they are wide enough (landscape phones), else in the corners
        let side = (lb.x / 2.0).max(radius * 1.3);
        let game_w = VIEW_W * lb.scale;
        let row_h = radius * 0.6;
        let weapons = Rect::new(lb.x, h - row_h - 4.0, game_w, row_h);
        let stick_y = weapons.y - radius * 1.1;
        let b = radius * 0.8;
        Layout {
            radius,
            move_home: vec2(side, stick_y),
            aim_home: vec2(w - side, stick_y),
            pause: Rect::new(w - side - b / 2.0, radius * 0.3, b, b),
            detonate: Rect::new(w - side - b / 2.0, stick_y - radius * 2.5, b, b),
            weapons,
            width: w,
        }
    }

    /// The layout for the current window.
    pub fn current() -> Layout {
        use macroquad::prelude::{screen_height, screen_width};
        Layout::new(screen_width(), screen_height(), &Letterbox::current())
    }

    /// The weapon slot at `p`, if `p` is on the weapon row.
    pub fn weapon_at(&self, p: Vec2) -> Option<u8> {
        if !self.weapons.contains(p) {
            return None;
        }
        let i = ((p.x - self.weapons.x) / (self.weapons.w / WEAPON_SLOTS as f32)) as usize;
        Some(i.min(WEAPON_SLOTS - 1) as u8)
    }
}

/// One finger on a stick.
#[derive(Clone, Copy, Debug)]
pub struct Stick {
    pub id: u64,
    pub origin: Vec2,
    pub pos: Vec2,
    started: f64,
    left_dead_zone: bool,
}

impl Stick {
    /// Deflection as a vector of length 0..=1 (1 = pushed to the rim).
    pub fn deflection(&self, radius: f32) -> Vec2 {
        let d = (self.pos - self.origin) / radius;
        if d.length() > 1.0 { d.normalize() } else { d }
    }
}

#[derive(Default)]
pub struct TouchControls {
    /// Touch mode: controls shown, mouse ignored.
    pub active: bool,
    pub move_stick: Option<Stick>,
    pub aim_stick: Option<Stick>,
    /// Fingers that started on a button; they're ignored until they lift.
    buttons: Vec<u64>,
    /// Last aim direction (radians, 0 = east, clockwise on screen); kept when the stick is let go.
    pub aim: f64,
    pub aim_dist: f64,
    firing: bool,
    // edges, collected until `Sampler` takes them
    pub fire_pressed: bool,
    pub fire_released: bool,
    pub detonate: bool,
    pub pause: bool,
    pub weapon: Option<u8>,
    last_touch: f64,
    last_mouse: Vec2,
}

impl TouchControls {
    /// Every frame, on every screen: switch between touch and mouse/keyboard mode.
    pub fn detect(&mut self, now: f64) {
        use macroquad::prelude::*;
        let touching = !touches().is_empty();
        let mouse = Vec2::from(mouse_position());
        let mouse_moved = mouse != self.last_mouse;
        self.last_mouse = mouse;
        if touching {
            self.active = true;
            self.last_touch = now;
        } else if self.active && (!get_keys_pressed().is_empty() || (mouse_moved && now - self.last_touch > MOUSE_GRACE_SECS)) {
            self.active = false;
            self.release_all();
        }
    }

    /// Feeds this frame's touches. `paused`: only track fingers, don't move, aim or fire.
    pub fn update(&mut self, touches: &[Touch], layout: &Layout, now: f64, paused: bool) {
        for t in touches {
            match t.phase {
                TouchPhase::Started => self.start(t.id, t.position, layout, now, paused),
                TouchPhase::Moved | TouchPhase::Stationary => {
                    for s in [&mut self.move_stick, &mut self.aim_stick].into_iter().flatten() {
                        if s.id == t.id {
                            s.pos = t.position;
                        }
                    }
                }
                TouchPhase::Ended | TouchPhase::Cancelled => {
                    if !self.knows(t.id) {
                        // started and ended within one frame (a very quick tap)
                        self.start(t.id, t.position, layout, now, paused);
                    }
                    self.end(t.id, now);
                }
            }
        }
        if touches.is_empty() {
            // no finger left: nothing can still be held (guards against a lost "ended")
            self.release_all();
        }
        let r = layout.radius;
        let moving = self.move_stick.map(|s| s.deflection(r)).filter(|d| d.length() >= DEAD_ZONE);
        let aiming = self.aim_stick.map(|s| s.deflection(r)).filter(|d| d.length() >= DEAD_ZONE);
        if let Some(d) = aiming {
            self.aim = (d.y as f64).atan2(d.x as f64);
            self.aim_dist = AIM_DIST_MIN + (AIM_DIST_MAX - AIM_DIST_MIN) * ((d.length() - DEAD_ZONE) / (1.0 - DEAD_ZONE)) as f64;
            if let Some(s) = self.aim_stick.as_mut() {
                s.left_dead_zone = true;
            }
        } else if let Some(d) = moving
            && self.aim_stick.is_none()
        {
            // no thumb on the aim side: face where you walk (as in the original), so a tap fires ahead
            self.aim = (d.y as f64).atan2(d.x as f64);
        }
        self.set_firing(aiming.is_some());
    }

    fn start(&mut self, id: u64, p: Vec2, layout: &Layout, now: f64, paused: bool) {
        let on_button = layout.pause.contains(p) || layout.detonate.contains(p) || layout.weapons.contains(p);
        if paused || on_button {
            self.buttons.push(id);
            if paused {
                return;
            }
            if layout.pause.contains(p) {
                self.pause = true;
            } else if layout.detonate.contains(p) {
                self.detonate = true;
            } else if let Some(i) = layout.weapon_at(p) {
                self.weapon = Some(i);
            }
            return;
        }
        // inside the drawn stick: it stays put, so touching its edge moves at once; elsewhere it
        // floats and starts under the finger
        let stick = |home: Vec2| {
            let origin = if p.distance(home) <= layout.radius { home } else { p };
            Some(Stick { id, origin, pos: p, started: now, left_dead_zone: false })
        };
        if p.x < layout.width / 2.0 {
            if self.move_stick.is_none() {
                self.move_stick = stick(layout.move_home);
            }
        } else if self.aim_stick.is_none() {
            self.aim_stick = stick(layout.aim_home);
        }
    }

    fn knows(&self, id: u64) -> bool {
        self.buttons.contains(&id) || [self.move_stick, self.aim_stick].iter().flatten().any(|s| s.id == id)
    }

    fn end(&mut self, id: u64, now: f64) {
        self.buttons.retain(|&b| b != id);
        if self.move_stick.is_some_and(|s| s.id == id) {
            self.move_stick = None;
        }
        if let Some(s) = self.aim_stick.filter(|s| s.id == id) {
            self.aim_stick = None;
            if !s.left_dead_zone && now - s.started < TAP_SECS {
                // a tap: one shot in the current aim direction
                self.fire_pressed = true;
                self.fire_released = true;
            }
        }
    }

    fn release_all(&mut self) {
        self.move_stick = None;
        self.aim_stick = None;
        self.buttons.clear();
        self.set_firing(false);
    }

    fn set_firing(&mut self, on: bool) {
        if on && !self.firing {
            self.fire_pressed = true;
        } else if !on && self.firing {
            self.fire_released = true;
        }
        self.firing = on;
    }

    /// Aim distance in cells for the `InputFrame` (the sim's default of 4 until the stick was used).
    pub fn aim_distance(&self) -> f64 {
        if self.aim_dist > 0.0 { self.aim_dist } else { 4.0 }
    }

    /// True while the aim stick is pushed out of its dead zone.
    pub fn firing(&self) -> bool {
        self.firing
    }

    /// Movement buttons (`btn::UP` …) for the move stick: 8 directions, 45° each.
    pub fn move_buttons(&self, radius: f32) -> u8 {
        let Some(s) = self.move_stick else { return 0 };
        let d = s.deflection(radius);
        if d.length() < DEAD_ZONE {
            return 0;
        }
        let n = d.normalize();
        // sin 22.5°: the boundary between a straight and a diagonal sector
        const S: f32 = 0.382_683_43;
        let mut b = 0;
        if n.x > S {
            b |= btn::RIGHT;
        }
        if n.x < -S {
            b |= btn::LEFT;
        }
        if n.y > S {
            b |= btn::DOWN;
        }
        if n.y < -S {
            b |= btn::UP;
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2340×1080 landscape phone: 4:3 game in the middle, side bars of 450 px.
    fn layout() -> Layout {
        let lb = Letterbox { x: 450.0, y: 0.0, scale: 2.25 };
        Layout::new(2340.0, 1080.0, &lb)
    }

    fn touch(id: u64, phase: TouchPhase, x: f32, y: f32) -> Touch {
        Touch { id, phase, position: vec2(x, y) }
    }

    /// Starts a finger at `from`, moves it to `to`; returns the controls after both frames.
    fn drag(from: Vec2, to: Vec2) -> TouchControls {
        let l = layout();
        let mut c = TouchControls::default();
        c.update(&[touch(1, TouchPhase::Started, from.x, from.y)], &l, 0.0, false);
        c.update(&[touch(1, TouchPhase::Moved, to.x, to.y)], &l, 0.1, false);
        c
    }

    #[test]
    fn sticks_go_in_the_side_bars_on_a_landscape_phone() {
        let l = layout();
        assert!(l.move_home.x + l.radius < 450.0 && l.aim_home.x - l.radius > 1890.0);
    }

    #[test]
    fn touching_the_edge_of_a_drawn_stick_moves_at_once() {
        let l = layout();
        let p = l.move_home + vec2(l.radius * 0.8, 0.0);
        let mut c = TouchControls::default();
        c.update(&[touch(1, TouchPhase::Started, p.x, p.y)], &l, 0.0, false);
        assert_eq!(c.move_buttons(l.radius), btn::RIGHT, "no drag needed");
        // outside the drawn stick it floats: the same touch doesn't move yet
        let q = l.move_home + vec2(0.0, -l.radius * 1.5);
        let mut c = TouchControls::default();
        c.update(&[touch(1, TouchPhase::Started, q.x, q.y)], &l, 0.0, false);
        assert_eq!(c.move_buttons(l.radius), 0);
    }

    #[test]
    fn move_stick_gives_eight_directions() {
        let l = layout();
        let o = l.move_home;
        let r = l.radius;
        let cases = [
            (vec2(r, 0.0), btn::RIGHT),
            (vec2(0.0, -r), btn::UP),
            (vec2(r, r), btn::RIGHT | btn::DOWN),
            (vec2(-r, -r * 0.3), btn::LEFT),
            (vec2(-r * 0.7, -r * 0.7), btn::LEFT | btn::UP),
            (vec2(r * 0.1, 0.0), 0), // inside the dead zone
        ];
        for (d, want) in cases {
            assert_eq!(drag(o, o + d).move_buttons(r), want, "deflection {d}");
        }
    }

    #[test]
    fn aim_stick_aims_and_fires_while_pushed() {
        let l = layout();
        let o = l.aim_home;
        let mut c = drag(o, o + vec2(0.0, l.radius));
        assert!(c.firing() && c.fire_pressed && !c.fire_released);
        assert!((c.aim - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "aims down");
        assert!((c.aim_dist - AIM_DIST_MAX).abs() < 1e-6, "fully pushed = farthest throw");
        c.fire_pressed = false;
        c.update(&[touch(1, TouchPhase::Ended, o.x, o.y + l.radius)], &l, 1.0, false);
        assert!(!c.firing() && c.fire_released && !c.fire_pressed, "releasing the stick is not a tap");
        assert!((c.aim - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "aim is kept after letting go");
    }

    #[test]
    fn walking_turns_the_aim_until_the_aim_stick_is_used() {
        let l = layout();
        let (m, a) = (l.move_home, l.aim_home);
        let mut c = drag(m, m + vec2(0.0, -l.radius));
        assert!((c.aim + std::f64::consts::FRAC_PI_2).abs() < 1e-6, "faces up while walking up");
        assert!(!c.firing(), "walking alone doesn't fire");
        // aim stick pushed right while still walking up: the aim stick wins
        c.update(&[touch(1, TouchPhase::Stationary, m.x, m.y - l.radius), touch(2, TouchPhase::Started, a.x, a.y)], &l, 0.2, false);
        c.update(&[touch(1, TouchPhase::Stationary, m.x, m.y - l.radius), touch(2, TouchPhase::Moved, a.x + l.radius, a.y)], &l, 0.3, false);
        assert!(c.aim.abs() < 1e-6, "aims right");
    }

    #[test]
    fn a_quick_tap_on_the_right_fires_once() {
        let l = layout();
        let p = l.aim_home;
        let mut c = TouchControls::default();
        c.update(&[touch(1, TouchPhase::Started, p.x, p.y)], &l, 0.0, false);
        assert!(!c.fire_pressed);
        c.update(&[touch(1, TouchPhase::Ended, p.x, p.y)], &l, 0.1, false);
        assert!(c.fire_pressed && c.fire_released);
    }

    #[test]
    fn a_tap_within_one_frame_still_counts() {
        let l = layout();
        let p = l.aim_home;
        let mut c = TouchControls::default();
        c.update(&[touch(1, TouchPhase::Ended, p.x, p.y)], &l, 0.0, false);
        assert!(c.fire_pressed && c.fire_released && c.aim_stick.is_none());
        let w = l.weapons;
        c.update(&[touch(2, TouchPhase::Ended, w.x + 1.0, w.y + 1.0)], &l, 0.1, false);
        assert_eq!(c.weapon, Some(0));
    }

    #[test]
    fn two_fingers_move_and_aim_at_once() {
        let l = layout();
        let (m, a) = (l.move_home, l.aim_home);
        let mut c = TouchControls::default();
        c.update(&[touch(1, TouchPhase::Started, m.x, m.y), touch(2, TouchPhase::Started, a.x, a.y)], &l, 0.0, false);
        c.update(&[touch(1, TouchPhase::Moved, m.x + l.radius, m.y), touch(2, TouchPhase::Moved, a.x - l.radius, a.y)], &l, 0.1, false);
        assert_eq!(c.move_buttons(l.radius), btn::RIGHT);
        assert!(c.firing() && (c.aim.abs() - std::f64::consts::PI).abs() < 1e-6, "aims left");
    }

    #[test]
    fn buttons_and_weapon_row_dont_start_sticks() {
        let l = layout();
        let mut c = TouchControls::default();
        let w = l.weapons;
        let slot3 = vec2(w.x + w.w * 0.35, w.y + w.h / 2.0);
        c.update(&[touch(1, TouchPhase::Started, slot3.x, slot3.y)], &l, 0.0, false);
        let p = l.pause.center();
        c.update(&[touch(1, TouchPhase::Stationary, slot3.x, slot3.y), touch(2, TouchPhase::Started, p.x, p.y)], &l, 0.0, false);
        let d = l.detonate.center();
        c.update(&[touch(1, TouchPhase::Stationary, slot3.x, slot3.y), touch(3, TouchPhase::Started, d.x, d.y)], &l, 0.0, false);
        assert_eq!(c.weapon, Some(3));
        assert!(c.pause && c.detonate);
        assert!(c.move_stick.is_none() && c.aim_stick.is_none() && !c.fire_pressed);
    }

    #[test]
    fn paused_touches_do_nothing() {
        let l = layout();
        let p = l.aim_home;
        let mut c = TouchControls::default();
        c.update(&[touch(1, TouchPhase::Started, p.x, p.y)], &l, 0.0, true);
        c.update(&[touch(1, TouchPhase::Moved, p.x + l.radius, p.y)], &l, 0.1, true);
        c.update(&[touch(1, TouchPhase::Ended, p.x + l.radius, p.y)], &l, 0.2, true);
        assert!(!c.fire_pressed && !c.firing() && c.aim_stick.is_none());
    }

    #[test]
    fn lifting_all_fingers_releases_everything() {
        let l = layout();
        let o = l.aim_home;
        let mut c = drag(o, o + vec2(l.radius, 0.0));
        c.update(&[], &l, 0.2, false);
        assert!(!c.firing() && c.aim_stick.is_none() && c.fire_released);
    }
}
