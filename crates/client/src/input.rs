//! Keyboard/mouse/touch sampling into per-tick `InputFrame`s, and the screen → world unprojection of
//! the mouse onto the aim plane (SPEC §2.3).

use crate::touch::{Layout, TouchControls};
use macroquad::prelude::*;
use sim::consts::{AIM_PLANE_Z, CELL_PX, PROJ_K};
use sim::input::{InputFrame, WeaponCmd, btn};
use sim::math::{V3, angle_to_u16, atan2};

/// Logical view size (20×15 cells at 32 px, as the original).
pub const VIEW_W: f32 = 640.0;
pub const VIEW_H: f32 = 480.0;

/// Letterbox mapping from the window to the 640×480 logical view. Window units are macroquad's
/// `screen_width()` units (browser pixels); the GL viewport and touches use physical pixels, which
/// are `screen_dpi_scale()` times as many.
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
        let d = screen_dpi_scale();
        Camera2D {
            zoom: vec2(2.0 / VIEW_W, 2.0 / VIEW_H),
            target: vec2(VIEW_W / 2.0, VIEW_H / 2.0),
            viewport: Some(((self.x * d) as i32, (self.y * d) as i32, (VIEW_W * self.scale * d) as i32, (VIEW_H * self.scale * d) as i32)),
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
    pause: bool,
    seq: u32,
    pub enabled: bool,
    pub touch: TouchControls,
}

impl Sampler {
    /// Call every rendered frame. `paused`: touches don't move, aim or fire.
    pub fn poll(&mut self, paused: bool) {
        if !self.enabled {
            return;
        }
        if self.touch.active {
            // touches also arrive as mouse events: ignore the mouse while in touch mode
            let t = &mut self.touch;
            // touches come in physical pixels, everything else in window units
            let d = screen_dpi_scale();
            let ts: Vec<Touch> = touches().into_iter().map(|t| Touch { position: t.position / d, ..t }).collect();
            t.update(&ts, &Layout::current(), get_time(), paused);
            self.pressed |= std::mem::take(&mut t.fire_pressed);
            self.released |= std::mem::take(&mut t.fire_released);
            self.detonate |= std::mem::take(&mut t.detonate);
            self.pause |= std::mem::take(&mut t.pause);
            if let Some(i) = t.weapon.take() {
                self.weapon = WeaponCmd::Select(i);
            }
        } else {
            if is_mouse_button_pressed(MouseButton::Left) {
                self.pressed = true;
            }
            if is_mouse_button_released(MouseButton::Left) {
                self.released = true;
            }
            if is_mouse_button_pressed(MouseButton::Right) {
                self.detonate = true;
            }
            let (_, wy) = mouse_wheel();
            if wy > 0.0 {
                self.weapon = WeaponCmd::Prev;
            } else if wy < 0.0 {
                self.weapon = WeaponCmd::Next;
            }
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
    }

    /// True once after the touch pause button was tapped.
    pub fn take_pause(&mut self) -> bool {
        std::mem::take(&mut self.pause)
    }

    /// Build the frame for the next simulation tick (consumes edges). `repeat`: the current weapon
    /// fires once per press (pistol, shotgun, rockets), so a held aim stick presses again every tick.
    pub fn frame(&mut self, player: Option<V3>, aim_world: V3, repeat: bool) -> InputFrame {
        let mut b = 0u8;
        if self.enabled {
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
            if self.touch.active {
                b |= self.touch.move_buttons(Layout::current().radius);
                if self.touch.firing() {
                    b |= btn::FIRE_HELD;
                    if repeat {
                        b |= btn::FIRE_PRESSED;
                    }
                }
            } else if is_mouse_button_down(MouseButton::Left) {
                b |= btn::FIRE_HELD;
            }
        }
        if std::mem::take(&mut self.pressed) {
            b |= btn::FIRE_PRESSED | btn::FIRE_HELD;
        }
        if std::mem::take(&mut self.released) {
            b |= btn::FIRE_RELEASED;
        }
        if std::mem::take(&mut self.detonate) {
            b |= btn::DETONATE;
        }
        let (aim, dist) = match player {
            _ if self.touch.active => (self.touch.aim, self.touch.aim_distance()),
            Some(p) => {
                let m = sim::fire::muzzle(p, aim_angle(p, aim_world));
                let a = if aim_world.dist2d(p) < 0.6 { aim_angle(p, aim_world) } else { atan2(aim_world.y - m.y, aim_world.x - m.x) };
                (a, aim_world.dist2d(p))
            }
            None => (0.0, 4.0),
        };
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
