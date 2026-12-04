//! A running game: Solo (local `World`) or Online (snapshots from the room). Both produce the
//! same `View` stream; this module adds interpolation, local prediction, camera and effects.

use crate::input::{Letterbox, Sampler, VIEW_H, VIEW_W, unproject};
use crate::net::NetClient;
use macroquad::prelude::*;
use sim::consts::CELL_PX;
use sim::event::{DecalKind, Event, MsgColor, Sfx};
use sim::input::InputFrame;
use sim::map::{Map, MapDef};
use sim::math::V3;
use sim::proto::ClientMsg;
use sim::snapshot::{Snapshot, View};
use sim::{GameResult, Settings, World, maps};
use std::collections::VecDeque;

pub struct Particle {
    pub pos: V3,
    pub vel: V3,
    pub life: f32,
    pub max: f32,
    pub size: f32,
    pub color: Color,
    pub grow: f32,
}

pub struct Tracer {
    pub a: V3,
    pub b: V3,
    pub life: f32,
    pub rail: bool,
}

pub struct Message {
    pub text: String,
    pub color: MsgColor,
    pub age: f32,
    pub y: f32,
}

pub struct Popup {
    pub pos: Vec2,
    pub vel: Vec2,
    pub amount: u32,
    pub age: f32,
}

pub struct Decal {
    pub kind: DecalKind,
    pub x: f32,
    pub y: f32,
    pub rot: u8,
    pub frame: u8,
}

#[derive(Default)]
pub struct Fx {
    pub particles: Vec<Particle>,
    pub tracers: Vec<Tracer>,
    pub decals: Vec<Decal>,
    pub messages: Vec<Message>,
    pub popups: Vec<Popup>,
    pub sounds: Vec<(Sfx, u8, f32)>,
    pub shake: f32,
    shake_acc: f32,
    pub flash: f32,
    pub banner: Option<(String, f32)>,
}

pub enum Backend {
    Solo(Box<World>),
    Online,
}

pub struct Session {
    pub backend: Backend,
    pub def: MapDef,
    pub map: Map,
    pub settings: Settings,
    pub my_slot: u8,
    pub prev: View,
    pub cur: View,
    pub cur_time: f64,
    pub tick_dt: f64,
    acc: f64,
    pub fx: Fx,
    pending: VecDeque<InputFrame>,
    pub pred: Option<V3>,
    pub pred_prev: Option<V3>,
    pub display_off: V3,
    last_ack: u32,
    pub result: Option<(GameResult, u64)>,
    pub cam: Vec2,
    cam_target: Option<V3>,
    /// `cam_target` one tick earlier; the camera is drawn between the two, like entities.
    cam_prev: Option<V3>,
    pub aim_world: V3,
    pub last_frame: InputFrame,
    amb_timer: f64,
}

fn rand_unit() -> f64 {
    macroquad::rand::gen_range(-1.0f64, 1.0)
}

impl Session {
    fn base(def: MapDef, settings: Settings, my_slot: u8, backend: Backend) -> Session {
        let map = Map::new(&def);
        let tick_dt = 1.0 / settings.fps();
        Session {
            backend,
            map,
            def,
            settings,
            my_slot,
            prev: View::default(),
            cur: View::default(),
            cur_time: get_time(),
            tick_dt,
            acc: 0.0,
            fx: Fx::default(),
            pending: VecDeque::new(),
            pred: None,
            pred_prev: None,
            display_off: V3::ZERO,
            last_ack: 0,
            result: None,
            cam: vec2(0.0, 0.0),
            cam_target: None,
            cam_prev: None,
            aim_world: V3::ZERO,
            last_frame: InputFrame::default(),
            amb_timer: 0.0,
        }
    }

    pub fn solo(settings: Settings, seed: u64) -> Session {
        let def = maps::load(settings.map as usize);
        let mut w = World::new(settings.clone(), &def, seed);
        let view = View::capture(&w);
        let ev = w.take_events();
        let mut s = Session::base(def, settings, 0, Backend::Solo(Box::new(w)));
        s.prev = view.clone();
        s.cur = view;
        s.handle_events(ev);
        s.snap_camera();
        s
    }

    pub fn online(settings: Settings, my_slot: u8) -> Session {
        let def = maps::load(settings.map as usize);
        let mut s = Session::base(def, settings, my_slot, Backend::Online);
        s.tick_dt = 1.0 / sim::consts::BASE_FPS;
        s
    }

    pub fn paused(&self) -> bool {
        match &self.backend {
            Backend::Solo(w) => w.paused,
            Backend::Online => self.cur.global.paused,
        }
    }

    /// Position of my player as rendered (prediction online, interpolation solo).
    pub fn my_pos(&self, alpha: f32) -> Option<V3> {
        if let (Backend::Online, Some(p)) = (&self.backend, self.pred) {
            let pp = self.pred_prev.unwrap_or(p);
            let a = alpha as f64;
            let base = V3::new(pp.x + (p.x - pp.x) * a, pp.y + (p.y - pp.y) * a, 0.0);
            return Some(base.add(self.display_off));
        }
        let ps = self.cur.players[self.my_slot as usize].as_ref()?;
        let e = self.cur.entities.get(&ps.uid)?;
        let cur = e.pos();
        let prev = self.prev.entities.get(&ps.uid).map(|p| p.pos()).unwrap_or(cur);
        let a = alpha as f64;
        Some(V3::new(prev.x + (cur.x - prev.x) * a, prev.y + (cur.y - prev.y) * a, 0.0))
    }

    /// Interpolation factor between prev and cur views.
    pub fn alpha(&self) -> f32 {
        ((get_time() - self.cur_time) / self.tick_dt).clamp(0.0, 1.0) as f32
    }

    /// Per-frame update. Returns true if the session wants to leave (quit from pause).
    pub fn update(&mut self, dt: f64, sampler: &mut Sampler, lb: &Letterbox, net: Option<&mut NetClient>) {
        let mouse = lb.mouse();
        self.aim_world = unproject(mouse, self.cam);
        sampler.poll();
        let toggle_pause = is_key_pressed(KeyCode::P) || is_key_pressed(KeyCode::Escape);
        if let Backend::Solo(w) = &mut self.backend
            && toggle_pause
            && w.result.is_none()
        {
            w.paused = !w.paused;
        }
        self.acc += dt;
        let mut steps = 0;
        let mut net = net;
        while self.acc >= self.tick_dt && steps < 4 {
            self.acc -= self.tick_dt;
            steps += 1;
            let me = self.pred.or_else(|| self.my_pos(1.0));
            let f = sampler.frame(me, self.aim_world);
            self.last_frame = f;
            match &mut self.backend {
                Backend::Solo(w) => {
                    w.step([Some(f), None]);
                    let v = View::capture(w);
                    let ev = w.take_events();
                    if let Some(r) = w.result {
                        self.result.get_or_insert((r, w.score));
                    }
                    self.prev = std::mem::replace(&mut self.cur, v);
                    self.cur_time = get_time();
                    self.handle_events(ev);
                }
                Backend::Online => {
                    if let Some(n) = net.as_deref_mut() {
                        n.send(&ClientMsg::Input(f));
                    }
                    self.pending.push_back(f);
                    while self.pending.len() > 64 {
                        self.pending.pop_front();
                    }
                    let stunned = self.cur.players[self.my_slot as usize].as_ref().is_none_or(|p| p.stunned || p.dead);
                    if let Some(p) = self.pred
                        && !stunned
                    {
                        self.pred_prev = Some(p);
                        self.pred = Some(sim::predict::predict_move(&self.map, p, &f));
                    }
                }
            }
            self.track_camera();
        }
        if self.acc > self.tick_dt * 4.0 {
            self.acc = 0.0;
        }
        if toggle_pause
            && let (Backend::Online, Some(n)) = (&self.backend, net)
            && self.my_slot == 0
        {
            n.send(&ClientMsg::Pause(!self.cur.global.paused));
        }
        self.ambience(dt);
        // smoothing of prediction corrections
        let k = (-dt / 0.1).exp();
        self.display_off = self.display_off.scale(k);
        self.update_fx(dt as f32);
    }

    /// Online: apply a server snapshot.
    pub fn on_snapshot(&mut self, s: Snapshot) {
        let ev = s.events.clone();
        let ack = s.ack_seq;
        let mut next = self.cur.clone();
        next.apply(&s);
        self.prev = std::mem::replace(&mut self.cur, next);
        self.cur_time = get_time();
        self.handle_events(ev);
        // reconcile local prediction
        while self.pending.front().is_some_and(|f| f.seq <= ack) {
            self.pending.pop_front();
        }
        self.last_ack = ack;
        if let Some(ps) = self.cur.players[self.my_slot as usize].clone() {
            let server = V3::new(ps.x as f64, ps.y as f64, 0.0);
            if ps.stunned || ps.dead || ps.respawning {
                self.pred = Some(server);
                self.pred_prev = Some(server);
                self.display_off = V3::ZERO;
            } else {
                let mut p = server;
                for f in &self.pending {
                    p = sim::predict::predict_move(&self.map, p, f);
                }
                if let Some(old) = self.pred {
                    let err = old.add(self.display_off).sub(p);
                    self.display_off = if err.len2d() > 1.5 { V3::ZERO } else { err };
                }
                self.pred = Some(p);
                if self.pred_prev.is_none() {
                    self.pred_prev = Some(p);
                }
            }
        }
        if self.cam_target.is_none() {
            self.snap_camera();
        }
    }

    pub fn snap_camera(&mut self) {
        if let Some(p) = self.my_pos(1.0) {
            self.cam_target = Some(p);
            self.cam_prev = Some(p);
            self.cam = Self::clamp_view(self.view_centre(p), &self.def);
        }
    }

    fn view_centre(&self, p: V3) -> Vec2 {
        vec2((p.x * CELL_PX) as f32 - VIEW_W / 2.0, (p.y * CELL_PX) as f32 - VIEW_H / 2.0)
    }

    /// Camera clamp of `Process_Tracking` (CWorld.as:254-281): max is checked first.
    fn clamp_view(v: Vec2, def: &MapDef) -> Vec2 {
        let (rw, rh) = (def.w as f32 * 32.0, def.h as f32 * 32.0);
        let cl = |x: f32, lo: f32, hi: f32| if x > hi { hi } else if x < lo { lo } else { x };
        vec2(cl(v.x, 32.0, rw - (VIEW_W + 32.0)), cl(v.y, 32.0, rh - (VIEW_H + 32.0)))
    }

    /// Camera smoothing per tick: step 0.16·((d − 0.16)/5 + 1) cells towards the target.
    fn track_camera(&mut self) {
        let Some(target) = self.my_pos(1.0) else { return };
        let last = self.cam_target.unwrap_or(target);
        let d = last.dist2d(target);
        let next = if d > 0.16 {
            let step = 0.16 * ((d - 0.16) / 5.0 + 1.0);
            last.add(target.sub(last).normalize2d(step))
        } else {
            target
        };
        self.cam_prev = Some(last);
        self.cam_target = Some(next);
    }

    /// View origin for this frame. The camera only moves once per tick (`track_camera`), so it is
    /// interpolated between the last two tick positions with the same `alpha` as the entities;
    /// otherwise it moves in 25 Hz steps while the player moves every frame, and the view judders.
    pub fn camera(&self) -> Vec2 {
        let t = match (self.cam_prev, self.cam_target) {
            (Some(a), Some(b)) => {
                let k = self.alpha() as f64;
                V3::new(a.x + (b.x - a.x) * k, a.y + (b.y - a.y) * k, 0.0)
            }
            _ => self.cam_target.or_else(|| self.my_pos(1.0)).unwrap_or(V3::ZERO),
        };
        let mut c = Self::clamp_view(self.view_centre(t), &self.def);
        c.y += self.fx.shake;
        c
    }

    pub fn set_camera_cache(&mut self) {
        self.cam = self.camera();
    }

    /// Zombie ambience driven by the number of zombies on screen (CWorld.ProcessAmbience):
    /// 0 → silence, 1-2 → 1 channel / 150 ticks, 3-4 → 2 / 150, 5-8 → 3 / 60, more → 3 / tick-ish.
    fn ambience(&mut self, dt: f64) {
        let cam = self.cam;
        let n = self
            .cur
            .entities
            .values()
            .filter(|e| e.class() == sim::thing::Class::Zombie && e.flags & sim::snapshot::eflag::DEAD == 0)
            .filter(|e| {
                let p = crate::input::project(e.pos(), cam);
                p.x > -32.0 && p.x < VIEW_W + 32.0 && p.y > -32.0 && p.y < VIEW_H + 32.0
            })
            .count();
        let (channels, period_ticks) = match n {
            0 => (0.0, 0.0),
            1..=2 => (1.0, 150.0),
            3..=4 => (2.0, 150.0),
            5..=8 => (3.0, 60.0),
            _ => (3.0, 15.0),
        };
        self.amb_timer -= dt;
        if channels > 0.0 && self.amb_timer <= 0.0 {
            self.amb_timer = period_ticks / sim::consts::BASE_FPS / channels;
            let v = macroquad::rand::gen_range(0u32, 3) as u8;
            self.fx.sounds.push((Sfx::ZombieMoan, v, 0.45));
        }
    }

    fn handle_events(&mut self, ev: Vec<Event>) {
        let me = self.my_pos(1.0).unwrap_or(V3::ZERO);
        for e in ev {
            match e {
                Event::Sound { sfx, x, y, variant } => {
                    let d = me.dist2d(V3::new(x as f64, y as f64, 0.0)) as f32;
                    let vol = if x == 0.0 && y == 0.0 { 1.0 } else { (1.0 - d / 30.0).clamp(0.25, 1.0) };
                    self.fx.sounds.push((sfx, variant, vol));
                }
                Event::Decal { kind, x, y, rot, frame } => self.fx.decals.push(Decal { kind, x, y, rot, frame }),
                Event::Explosion { x, y, radius } => {
                    let c = V3::new(x as f64, y as f64, 0.3);
                    for i in 0..(18.0 + radius * 8.0) as usize {
                        let a = i as f64 * 2.399;
                        let sp = 0.04 + rand_unit().abs() * 0.08 * radius as f64 / 2.0;
                        let v = V3::new(a.cos() * sp, a.sin() * sp, 0.02 + rand_unit().abs() * 0.05);
                        let col = if i % 3 == 0 { Color::from_hex(0xffe27a) } else if i % 3 == 1 { Color::from_hex(0xff8a2a) } else { Color::from_hex(0xd23a1a) };
                        self.fx.particles.push(Particle { pos: c, vel: v, life: 0.55, max: 0.55, size: 6.0 + radius * 3.0, color: col, grow: -6.0 });
                    }
                    for _ in 0..8 {
                        let v = V3::new(rand_unit() * 0.03, rand_unit() * 0.03, 0.02);
                        self.fx.particles.push(Particle { pos: c, vel: v, life: 1.4, max: 1.4, size: 10.0, color: Color::new(0.25, 0.24, 0.24, 0.7), grow: 14.0 });
                    }
                }
                Event::Tracer { x1, y1, z1, x2, y2, rail, .. } => self.fx.tracers.push(Tracer {
                    a: V3::new(x1 as f64, y1 as f64, z1 as f64),
                    b: V3::new(x2 as f64, y2 as f64, z1 as f64),
                    life: if rail { 0.35 } else { 0.08 },
                    rail,
                }),
                Event::Muzzle { x, y, z, .. } => self.fx.particles.push(Particle {
                    pos: V3::new(x as f64, y as f64, z as f64),
                    vel: V3::ZERO,
                    life: 0.06,
                    max: 0.06,
                    size: 9.0,
                    color: Color::from_hex(0xfff0a0),
                    grow: 0.0,
                }),
                Event::BulletHit { x, y } => {
                    for _ in 0..4 {
                        let v = V3::new(rand_unit() * 0.06, rand_unit() * 0.06, 0.03);
                        self.fx.particles.push(Particle { pos: V3::new(x as f64, y as f64, 0.7), vel: v, life: 0.18, max: 0.18, size: 2.5, color: Color::from_hex(0xffd27a), grow: 0.0 });
                    }
                }
                Event::Smoke { x, y, z } => self.fx.particles.push(Particle {
                    pos: V3::new(x as f64, y as f64, z as f64),
                    vel: V3::new(0.0, 0.0, 0.01),
                    life: 0.6,
                    max: 0.6,
                    size: 5.0,
                    color: Color::new(0.6, 0.6, 0.6, 0.5),
                    grow: 10.0,
                }),
                Event::Message { text, color } => {
                    for m in self.fx.messages.iter_mut() {
                        m.y -= 19.0;
                    }
                    self.fx.messages.push(Message { text, color, age: 0.0, y: 0.0 });
                    if self.fx.messages.len() > 8 {
                        self.fx.messages.remove(0);
                    }
                }
                Event::ScorePopup { x, y, amount } => {
                    let p = crate::input::project(V3::new(x as f64, y as f64, 1.2), self.cam);
                    let to = vec2(VIEW_W / 2.0, 12.0) - p;
                    let vel = to.normalize_or_zero() * 125.0;
                    self.fx.popups.push(Popup { pos: p, vel, amount, age: 0.0 });
                }
                Event::LevelUp { level } => self.fx.banner = Some((format!("LEVEL {level}"), 2.5)),
                Event::Shake { amount } => {
                    if self.fx.shake.abs() < 32.0 {
                        self.fx.shake += amount;
                    }
                }
                Event::Flash => self.fx.flash = 1.0,
                Event::PlayerDied { .. } => {}
            }
        }
    }

    fn update_fx(&mut self, dt: f32) {
        let f = &mut self.fx;
        let ticks = dt * 25.0;
        for p in f.particles.iter_mut() {
            p.pos = p.pos.add(p.vel.scale(ticks as f64));
            p.vel.z -= 0.004 * ticks as f64;
            if p.pos.z < 0.0 {
                p.pos.z = 0.0;
                p.vel = p.vel.scale(0.5);
            }
            p.size = (p.size + p.grow * dt).max(0.5);
            p.life -= dt;
        }
        f.particles.retain(|p| p.life > 0.0);
        for t in f.tracers.iter_mut() {
            t.life -= dt;
        }
        f.tracers.retain(|t| t.life > 0.0);
        for m in f.messages.iter_mut() {
            m.age += dt;
        }
        f.messages.retain(|m| m.age < 3.0);
        for p in f.popups.iter_mut() {
            p.age += dt;
            p.vel *= 1.05f32.powf(ticks);
            p.pos += p.vel * dt;
        }
        f.popups.retain(|p| p.pos.y > 0.0 && p.age < 4.0);
        // original: shake = -shake * 0.5 per drawn tick, zero under 0.1
        f.shake_acc += ticks;
        while f.shake_acc >= 1.0 {
            f.shake = -f.shake * 0.5;
            f.shake_acc -= 1.0;
        }
        if f.shake.abs() < 0.1 {
            f.shake = 0.0;
        }
        if f.flash > 0.0 {
            f.flash = (f.flash - 0.2 * ticks).max(0.0);
        }
        if let Some((_, t)) = &mut f.banner {
            *t -= dt;
        }
        if f.banner.as_ref().is_some_and(|b| b.1 <= 0.0) {
            f.banner = None;
        }
    }
}
