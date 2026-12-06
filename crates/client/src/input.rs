//! Keyboard/mouse/gamepad sampling into per-tick `InputFrame`s, and the screen → world
//! unprojection of the mouse onto the aim plane (SPEC §2.3).

use crate::gamepad::{AIM_DIST, Gamepad, PadState, aim_point, grenade_dist};
use crate::platform::Pads;
use macroquad::prelude::*;
use sim::consts::{AIM_PLANE_Z, CELL_PX, PROJ_K};
use sim::input::{InputFrame, WeaponCmd, btn};
use sim::math::{V3, angle_to_u16, atan2};

/// Logical view size (20×15 cells at 32 px, as the original).
pub const VIEW_W: f32 = 640.0;
pub const VIEW_H: f32 = 480.0;

/// Letterbox mapping from the window to the 640×480 logical view.
#[derive(Clone, Copy, Debug)]
pub struct Letterbox {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

impl Letterbox {
    pub fn current() -> Letterbox {
        let (w, h) = (screen_width(), screen_height());
        let scale = (w / VIEW_W).min(h / VIEW_H);
        Letterbox { x: (w - VIEW_W * scale) / 2.0, y: (h - VIEW_H * scale) / 2.0, scale }
    }
    /// Mouse in logical view pixels.
    pub fn mouse(&self) -> Vec2 {
        let (mx, my) = mouse_position();
        vec2((mx - self.x) / self.scale, (my - self.y) / self.scale)
    }
    /// y-down logical 640×480 camera, letterboxed into the window.
    pub fn camera(&self) -> Camera2D {
        Camera2D {
            zoom: vec2(2.0 / VIEW_W, 2.0 / VIEW_H),
            target: vec2(VIEW_W / 2.0, VIEW_H / 2.0),
            viewport: Some((self.x as i32, self.y as i32, (VIEW_W * self.scale) as i32, (VIEW_H * self.scale) as i32)),
            ..Default::default()
        }
    }
}

/// Screen (logical view px) → world cells on the plane z = `AIM_PLANE_Z`.
/// Forward: Sx = 32·x − Cx, Sy = 32·(y − k·z) − Cy  ⇒  x = (Sx+Cx)/32, y = (Sy+Cy)/32 + k·h.
pub fn unproject(screen: Vec2, cam: Vec2) -> V3 {
    let x = (screen.x as f64 + cam.x as f64) / CELL_PX;
    let y = (screen.y as f64 + cam.y as f64) / CELL_PX + PROJ_K * AIM_PLANE_Z;
    V3::new(x, y, AIM_PLANE_Z)
}

/// World → screen (logical view px).
#[inline]
pub fn project(p: V3, cam: Vec2) -> Vec2 {
    vec2((p.x * CELL_PX) as f32 - cam.x, ((p.y - p.z * PROJ_K) * CELL_PX) as f32 - cam.y)
}

/// Accumulates edges between simulation ticks so short presses are never lost.
#[derive(Default)]
pub struct Sampler {
    pressed: bool,
    released: bool,
    detonate: bool,
    weapon: WeaponCmd,
    seq: u32,
    pub enabled: bool,
    pads: Pads,
    pad: Gamepad,
    /// Movement and fire buttons the gamepad holds down (`btn` bits).
    pad_held: u8,
    pause: bool,
    /// Whoever was touched last aims: the gamepad (right stick direction) or the mouse.
    pub using_pad: bool,
    last_mouse: Vec2,
    /// The grenade is the selected weapon (set by the session from the snapshot): RT charges the
    /// throw distance.
    pub grenade: bool,
}

impl Sampler {
    /// Call every rendered frame.
    pub fn poll(&mut self) {
        // read the gamepads even when disabled, so a button held over a menu is no press later
        let pf = self.pad.update(PadState::merge(&self.pads.read()), get_time());
        if !self.enabled {
            self.pad_held = 0;
            return;
        }
        self.pad_held = pf.held;
        self.pressed |= pf.fire_pressed;
        self.released |= pf.fire_released;
        self.detonate |= pf.detonate;
        self.pause |= pf.pause;
        if pf.prev {
            self.weapon = WeaponCmd::Prev;
        }
        if pf.next {
            self.weapon = WeaponCmd::Next;
        }
        let (mx, my) = mouse_position();
        let mouse = vec2(mx, my);
        if pf.active {
            self.using_pad = true;
        } else if mouse.distance(self.last_mouse) > 2.0 || is_mouse_button_pressed(MouseButton::Left) || is_mouse_button_pressed(MouseButton::Right) {
            self.using_pad = false;
        }
        self.last_mouse = mouse;
        if is_mouse_button_pressed(MouseButton::Left) {
            self.pressed = true;
        }
        if is_mouse_button_released(MouseButton::Left) {
            self.released = true;
        }
        if is_mouse_button_pressed(MouseButton::Right) {
            self.detonate = true;
        }
        let keys = [
            KeyCode::Key1,
            KeyCode::Key2,
            KeyCode::Key3,
            KeyCode::Key4,
            KeyCode::Key5,
            KeyCode::Key6,
            KeyCode::Key7,
            KeyCode::Key8,
            KeyCode::Key9,
            KeyCode::Key0,
        ];
        for (i, k) in keys.iter().enumerate() {
            if is_key_pressed(*k) {
                self.weapon = WeaponCmd::Select(i as u8);
            }
        }
        if is_key_pressed(KeyCode::E) {
            self.weapon = WeaponCmd::Next;
        }
        if is_key_pressed(KeyCode::Q) {
            self.weapon = WeaponCmd::Prev;
        }
        let (_, wy) = mouse_wheel();
        if wy > 0.0 {
            self.weapon = WeaponCmd::Prev;
        } else if wy < 0.0 {
            self.weapon = WeaponCmd::Next;
        }
    }

    /// Start was pressed since the last call (pause toggle).
    pub fn take_pause(&mut self) -> bool {
        std::mem::take(&mut self.pause)
    }

    /// Gamepad aim point for a player at `p`, or `None` while the mouse aims. With the grenade
    /// selected and RT held, it moves out with the charge: where the grenade will land.
    pub fn pad_aim(&self, p: V3) -> Option<V3> {
        let dist = match self.pad.charge() {
            Some(secs) if self.grenade => grenade_dist(secs),
            _ => AIM_DIST,
        };
        self.using_pad.then(|| aim_point(p, self.pad.aim, dist))
    }

    /// Build the frame for the next simulation tick (consumes edges). `aim_world` is the mouse's
    /// aim point; it is ignored while the gamepad aims.
    pub fn frame(&mut self, player: Option<V3>, aim_world: V3) -> InputFrame {
        let aim_world = player.and_then(|p| self.pad_aim(p)).unwrap_or(aim_world);
        let mut b = 0u8;
        if self.enabled {
            b |= self.pad_held;
            if is_key_down(KeyCode::W) || is_key_down(KeyCode::Up) {
                b |= btn::UP;
            }
            if is_key_down(KeyCode::S) || is_key_down(KeyCode::Down) {
                b |= btn::DOWN;
            }
            if is_key_down(KeyCode::A) || is_key_down(KeyCode::Left) {
                b |= btn::LEFT;
            }
            if is_key_down(KeyCode::D) || is_key_down(KeyCode::Right) {
                b |= btn::RIGHT;
            }
            if is_mouse_button_down(MouseButton::Left) {
                b |= btn::FIRE_HELD;
            }
        }
        if std::mem::take(&mut self.pressed) {
            b |= btn::FIRE_PRESSED | btn::FIRE_HELD;
        }
        let releasing = std::mem::take(&mut self.released);
        if releasing {
            b |= btn::FIRE_RELEASED;
        }
        if std::mem::take(&mut self.detonate) {
            b |= btn::DETONATE;
        }
        let (aim, dist) = match player {
            Some(p) => {
                let m = sim::fire::muzzle(p, aim_angle(p, aim_world));
                let a = if aim_world.dist2d(p) < 0.6 { aim_angle(p, aim_world) } else { atan2(aim_world.y - m.y, aim_world.x - m.x) };
                (a, aim_world.dist2d(p))
            }
            None => (0.0, 4.0),
        };
        if releasing {
            self.pad.throw_sent();
        }
        self.seq = self.seq.wrapping_add(1);
        InputFrame {
            seq: self.seq,
            buttons: b,
            aim: angle_to_u16(aim),
            aim_dist: (dist * 256.0).clamp(0.0, 65535.0) as u16,
            weapon: std::mem::take(&mut self.weapon),
        }
    }
}

/// Angle from the player centre to the aim point.
pub fn aim_angle(p: V3, aim: V3) -> f64 {
    atan2(aim.y - p.y, aim.x - p.x)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unproject_inverts_project_on_aim_plane() {
        let cam = vec2(100.0, 57.0);
        let p = V3::new(7.25, 3.5, AIM_PLANE_Z);
        let s = project(p, cam);
        let q = unproject(s, cam);
        assert!((q.x - p.x).abs() < 1e-4 && (q.y - p.y).abs() < 1e-4);
    }
}
