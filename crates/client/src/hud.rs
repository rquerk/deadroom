//! HUD (score, multiplier, weapons, messages, per-player labels), crosshair and the small
//! immediate-mode UI used by menus and the lobby. All coordinates are logical 640×480 px.

use crate::input::{Letterbox, VIEW_H, VIEW_W, project};
use crate::session::Session;
use macroquad::prelude::*;
use sim::consts::{AIM_PLANE_Z, CELL_PX, PROJ_K};
use sim::event::MsgColor;
use sim::math::V3;
use sim::upgrades::{UNLOCKS, unlock_text};
use sim::weapons::WeaponId;
use sim::world::Mode;

pub const ACCENT: Color = Color::new(0.17, 0.70, 0.66, 1.0);
pub const ACCENT2: Color = Color::new(0.88, 0.63, 0.20, 1.0);
pub const PANEL: Color = Color::new(0.06, 0.07, 0.09, 0.85);

/// Text rasterised at window resolution (crisp under the letterbox scale).
pub fn text(s: &str, x: f32, y: f32, size: f32, color: Color) {
    let sc = Letterbox::current().scale.max(0.5);
    draw_text_ex(s, x, y, TextParams { font_size: (size * sc) as u16, font_scale: 1.0 / sc, color, ..Default::default() });
}

pub fn text_w(s: &str, size: f32) -> f32 {
    let sc = Letterbox::current().scale.max(0.5);
    measure_text(s, None, (size * sc) as u16, 1.0 / sc).width
}

pub fn text_c(s: &str, cx: f32, y: f32, size: f32, color: Color) {
    text(s, cx - text_w(s, size) / 2.0, y, size, color);
}

pub struct Ui {
    pub mouse: Vec2,
    pub clicked: bool,
}

impl Ui {
    pub fn new(lb: &Letterbox) -> Ui {
        Ui { mouse: lb.mouse(), clicked: is_mouse_button_pressed(MouseButton::Left) }
    }
    pub fn button(&self, r: Rect, label: &str, enabled: bool) -> bool {
        let hover = enabled && r.contains(self.mouse);
        let bg = if !enabled {
            Color::new(0.15, 0.16, 0.18, 0.9)
        } else if hover {
            Color::new(0.20, 0.45, 0.44, 0.95)
        } else {
            Color::new(0.12, 0.14, 0.17, 0.95)
        };
        draw_rectangle(r.x, r.y, r.w, r.h, bg);
        draw_rectangle_lines(r.x, r.y, r.w, r.h, 2.0, if enabled { ACCENT } else { GRAY });
        let size = (r.h * 0.5).min(20.0);
        text_c(label, r.x + r.w / 2.0, r.y + r.h / 2.0 + size * 0.35, size, if enabled { WHITE } else { GRAY });
        hover && self.clicked
    }
    /// "< value >" selector; returns -1/+1 when an arrow is clicked.
    pub fn stepper(&self, x: f32, y: f32, w: f32, label: &str, value: &str, enabled: bool) -> i32 {
        text(label, x, y + 17.0, 15.0, LIGHTGRAY);
        let bx = x + 150.0;
        let mut r = 0;
        if self.button(Rect::new(bx, y, 26.0, 24.0), "<", enabled) {
            r = -1;
        }
        text_c(value, bx + 26.0 + (w - 52.0) / 2.0, y + 17.0, 15.0, WHITE);
        if self.button(Rect::new(bx + w - 26.0, y, 26.0, 24.0), ">", enabled) {
            r = 1;
        }
        r
    }
}

/// Crosshair at `m` (logical view px): the mouse, or the gamepad's aim point.
pub fn draw_crosshair(m: Vec2) {
    let c = Color::new(1.0, 1.0, 1.0, 0.9);
    draw_circle_lines(m.x, m.y, 7.0, 1.5, c);
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        draw_line(m.x + dx * 4.0, m.y + dy * 4.0, m.x + dx * 11.0, m.y + dy * 11.0, 1.5, c);
    }
    // ground marker: the aim point dropped to the floor (where grenades land)
    let gy = m.y + (PROJ_K * AIM_PLANE_Z * CELL_PX) as f32;
    draw_ellipse_lines(m.x, gy, 6.0, 2.5, 0.0, 1.0, Color::new(1.0, 1.0, 1.0, 0.35));
}

fn msg_color(c: MsgColor) -> Color {
    match c {
        MsgColor::Info => WHITE,
        MsgColor::Upgrade => Color::from_hex(0x4dff7a),
        MsgColor::Critical => Color::from_hex(0xff4d4d),
    }
}

/// In-game HUD. `online` = (room code, rtt ms).
pub fn draw_hud(s: &Session, alpha: f32, online: Option<(&str, f64)>) {
    let g = &s.cur.global;
    let cam = s.cam;
    // per-player life bar + weapon label above the head
    for ps in s.cur.players.iter().flatten() {
        if ps.dead || ps.respawning {
            continue;
        }
        let pos = if ps.slot == s.my_slot { s.my_pos(alpha) } else { s.cur.entities.get(&ps.uid).map(|e| e.pos()) };
        let Some(p) = pos else { continue };
        let h = project(V3::new(p.x, p.y, 2.15), cam);
        let ratio = (ps.life / ps.max_life).clamp(0.0, 1.0);
        draw_rectangle(h.x - 16.0, h.y, 32.0, 4.0, Color::new(0.0, 0.0, 0.0, 0.6));
        let col = Color::new(1.0 - ratio, 0.25 + ratio * 0.7, 0.2, 1.0);
        draw_rectangle(h.x - 16.0, h.y, 32.0 * ratio, 4.0, col);
        let wi = ps.current as usize;
        let w = WeaponId::from_index(wi);
        let lab = match ps.weapons.get(wi) {
            Some(wv) if wv.total != sim::weapons::INFINITE_AMMO => format!("{}:{}", w.def().short_name, wv.ammo.max(0)),
            _ => w.def().short_name.to_string(),
        };
        text_c(&lab, h.x, h.y - 3.0, 11.0, if ps.slot == 0 { ACCENT } else { ACCENT2 });
    }
    // score panel (not in deathmatch)
    if s.settings.mode != Mode::Deathmatch {
        draw_rectangle(VIEW_W / 2.0 - 110.0, 0.0, 220.0, 38.0, PANEL);
        text_c(&format!("{:012}", g.score), VIEW_W / 2.0, 17.0, 18.0, WHITE);
        text(&format!("x{}", g.multiplier), VIEW_W / 2.0 + 62.0, 33.0, 15.0, ACCENT2);
        draw_rectangle(VIEW_W / 2.0 - 100.0, 26.0, 150.0, 5.0, Color::new(0.2, 0.2, 0.2, 1.0));
        draw_rectangle(VIEW_W / 2.0 - 100.0, 26.0, 150.0 * g.mult_ratio as f32 / 255.0, 5.0, ACCENT2);
        text(&format!("LEVEL {}", g.level), 8.0, 16.0, 14.0, LIGHTGRAY);
        text(&format!("{} undead", g.zombies + g.devils), 8.0, 31.0, 12.0, GRAY);
    } else {
        let lim = s.settings.death_limit_value();
        text(&format!("P1 deaths {}/{}", g.deaths[0], lim), 8.0, 16.0, 15.0, ACCENT);
        let t = format!("P2 deaths {}/{}", g.deaths[1], lim);
        text(&t, VIEW_W - 8.0 - crate::hud::text_w(&t, 15.0), 16.0, 15.0, ACCENT2);
    }
    // weapon bar (my player)
    if let Some(ps) = s.cur.players[s.my_slot as usize].as_ref() {
        let n = 10;
        let bw = 58.0;
        let x0 = VIEW_W / 2.0 - bw * n as f32 / 2.0;
        let y0 = VIEW_H - 24.0;
        for i in 0..n {
            let wv = ps.weapons.get(i).cloned().unwrap_or_default();
            let x = x0 + i as f32 * bw;
            let sel = i == ps.current as usize;
            draw_rectangle(x + 1.0, y0, bw - 2.0, 22.0, if sel { Color::new(0.17, 0.45, 0.43, 0.9) } else { PANEL });
            let col = if !wv.active { DARKGRAY } else if wv.total != sim::weapons::INFINITE_AMMO && wv.ammo <= 0 { GRAY } else { WHITE };
            text(&format!("{}", (i + 1) % 10), x + 4.0, y0 + 9.0, 9.0, ACCENT2);
            let name = WeaponId::from_index(i).def().short_name;
            text(name, x + 4.0, y0 + 19.0, 10.0, col);
            if wv.active && wv.total != sim::weapons::INFINITE_AMMO {
                text(&format!("{}", wv.ammo.max(0)), x + bw - 6.0 - crate::hud::text_w(&format!("{}", wv.ammo.max(0)), 9.0), y0 + 9.0, 9.0, col);
            }
        }
    }
    // messages: bottom centre, stacking upward
    for m in &s.fx.messages {
        let a = if m.age > 2.5 { 1.0 - (m.age - 2.5) * 2.0 } else { 1.0 };
        let rise = (m.age * 6.0).min(1.0) * 24.0;
        let mut c = msg_color(m.color);
        c.a = a;
        text_c(&m.text, VIEW_W / 2.0, VIEW_H - 40.0 - rise + m.y, 14.0, c);
    }
    for p in &s.fx.popups {
        let a = if p.pos.y >= 140.0 { 1.0 } else { ((p.pos.y - 40.0) / 100.0).clamp(0.0, 1.0) };
        text_c(&format!("+{}", p.amount), p.pos.x, p.pos.y, 13.0, Color::new(1.0, 0.9, 0.4, a));
    }
    if let Some((b, t)) = &s.fx.banner {
        let a = t.min(1.0);
        text_c(b, VIEW_W / 2.0, 150.0, 34.0, Color::new(1.0, 1.0, 1.0, a));
    }
    if let Some((code, rtt)) = online {
        let t = format!("ROOM {code}  {rtt:.0} ms");
        text(&t, VIEW_W - 8.0 - text_w(&t, 11.0), VIEW_H - 30.0, 11.0, GRAY);
    }
    // dead / respawn notice
    if let Some(ps) = s.cur.players[s.my_slot as usize].as_ref()
        && (ps.dead || ps.respawning)
    {
        text_c("YOU DIED", VIEW_W / 2.0, VIEW_H / 2.0 - 20.0, 30.0, Color::from_hex(0xff4d4d));
        if s.settings.mode != Mode::Single {
            text_c("respawning...", VIEW_W / 2.0, VIEW_H / 2.0 + 6.0, 15.0, LIGHTGRAY);
        }
    }
}

/// Pause overlay listing every multiplier upgrade (unlocked bright, locked dim). Returns
/// Some(true) for "quit", Some(false) for "resume".
pub fn draw_pause(s: &Session, ui: &Ui, can_toggle: bool) -> Option<bool> {
    draw_rectangle(0.0, 0.0, VIEW_W, VIEW_H, Color::new(0.0, 0.0, 0.0, 0.7));
    text_c("PAUSED", VIEW_W / 2.0, 52.0, 30.0, WHITE);
    let unlocked = &s.cur.global.unlocked;
    let rows = UNLOCKS.len().div_ceil(3);
    for (i, (idx, _, _)) in UNLOCKS.iter().enumerate() {
        let col = i / rows;
        let row = i % rows;
        let x = 24.0 + col as f32 * 205.0;
        let y = 82.0 + row as f32 * 15.0;
        let on = unlocked.get(i).copied().unwrap_or(false);
        let c = if on { Color::from_hex(0x4dff7a) } else { Color::new(1.0, 1.0, 1.0, 0.25) };
        text(&format!("x{idx:<3} {}", unlock_text(i)), x, y, 10.5, c);
    }
    let mut r = None;
    if can_toggle && ui.button(Rect::new(VIEW_W / 2.0 - 150.0, VIEW_H - 62.0, 140.0, 34.0), "RESUME", true) {
        r = Some(false);
    }
    if ui.button(Rect::new(VIEW_W / 2.0 + 10.0, VIEW_H - 62.0, 140.0, 34.0), "QUIT", true) {
        r = Some(true);
    }
    r
}
