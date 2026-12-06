//! `CThing_Creature` state machine, `CThing_Creature_Player`, `_Zombie`, `_Devil`.

use crate::consts::*;
use crate::event::{Event, MsgColor, Sfx};
use crate::input::{WeaponCmd, btn};
use crate::map::flag;
use crate::math::*;
use crate::thing::*;
use crate::weapons::WeaponId;
use crate::world::{Mode, PLAYER_AFFECTS, World, reset_weapons};

fn cr(t: &mut Thing) -> &mut Creature {
    t.kind.creature_mut().expect("creature")
}

/// The sound of a creature being hit or dying.
fn hurt_sfx(is_player: bool, devil: bool, dying: bool) -> Sfx {
    match (is_player, devil, dying) {
        (true, _, false) => Sfx::PlayerScream,
        (true, _, true) => Sfx::PlayerDeath,
        (false, true, _) => Sfx::CreatureHurt,
        (false, false, false) => Sfx::ZombieHurt,
        (false, false, true) => Sfx::ZombieDeath,
    }
}

impl World {
    pub fn spawn_creature(&mut self, devil: bool, pos: V3, speed: f64) -> ThingId {
        let mut c = if devil {
            let mut c = Creature::new(DEVIL_LIFE, speed, DEVIL_MASS);
            c.score = DEVIL_SCORE;
            c.damage = DEVIL_DAMAGE;
            c.attack_range = DEVIL_RANGE;
            c.fire_rate_count = DEVIL_FIRE_RATE_INIT;
            c
        } else {
            let mut c = Creature::new(ZOMBIE_LIFE, speed, ZOMBIE_MASS);
            c.score = ZOMBIE_SCORE;
            c.damage = ZOMBIE_DAMAGE;
            c
        };
        c.anim = Anim::new(AnimKind::Walk);
        let kind = if devil { Kind::Devil(c) } else { Kind::Zombie(c) };
        let mut t = self.new_thing(pos.cell_centre(), 0.0, None, kind);
        t.radius = Some(if devil { DEVIL_RADIUS } else { CREATURE_RADIUS });
        t.height = if devil { DEVIL_HEIGHT } else { PLAYER_HEIGHT };
        let id = self.add(t);
        let mut t = self.things.take(id).expect("just added");
        self.set_state(id, &mut t, St::EnterMap);
        self.things.put(id, t);
        id
    }

    // ------------------------------------------------------------------ cell flags
    /// `SetCollideDirection`: move this creature's single flagged cell.
    fn set_collide_direction(&mut self, t: &mut Thing, p: V3, f: u16) {
        let c = cr(t);
        if let Some((cell, fl)) = c.collide_cell {
            self.map.clear_flag(cell.0, cell.1, fl);
        }
        let cell = p.cell();
        self.map.set_flag(cell.0, cell.1, f);
        c.collide_cell = Some((cell, f));
    }

    fn clear_collide_cell(&mut self, t: &mut Thing) {
        let c = cr(t);
        if let Some((cell, fl)) = c.collide_cell {
            self.map.clear_flag(cell.0, cell.1, fl);
        }
    }

    // ------------------------------------------------------------------ state machine
    pub fn set_state(&mut self, id: ThingId, t: &mut Thing, s: St) {
        {
            let c = cr(t);
            c.return_state = c.state;
            c.state = s;
            c.state_count = 0.0;
        }
        self.state_init(id, t, s);
    }

    fn with_direction(&mut self, id: ThingId, t: &mut Thing, next: St, cur: u8, want: u8) {
        if want != cur {
            cr(t).target_angle = dir8_angle(want);
            self.set_state(id, t, St::Turn);
        } else {
            self.set_state(id, t, next);
        }
    }

    fn with_direction_wait(&mut self, id: ThingId, t: &mut Thing, next: St, cur: u8, want: u8) {
        if want != cur {
            if cr(t).return_state != St::Turn {
                cr(t).target_angle = dir8_angle(want);
                self.set_state(id, t, St::Turn);
            } else {
                self.set_state(id, t, St::Sleep);
                cr(t).state_count = self.fps / 3.0;
            }
        } else {
            self.set_state(id, t, next);
        }
    }

    fn state_init(&mut self, id: ThingId, t: &mut Thing, s: St) {
        let devil = matches!(t.kind, Kind::Devil(_));
        let is_player = matches!(t.kind, Kind::Player(_));
        match s {
            St::EnterMap => {
                let pos = t.pos;
                self.set_collide_direction(t, pos, flag::CREATURE);
                t.flags &= !tflag::COLLIDABLE;
                cr(t).base_state = St::EnterMap;
                let (x, y) = pos.cell();
                for d in [0u8, 2, 4, 6] {
                    let (dx, dy) = DIR_DELTA[d as usize];
                    if !self.map.in_bounds(x + dx, y + dy) || self.map.flags(x + dx, y + dy) & flag::STATIC_IMPASSABLE != 0 {
                        continue;
                    }
                    t.angle = dir8_angle(d);
                    cr(t).direction_cell = (x + dx, y + dy);
                    return;
                }
                cr(t).direction_cell = (-1, -1);
            }
            St::CellToCell => {
                let d = DIR_DELTA[dir8(t.angle) as usize];
                let step = V3::new(d.0 as f64, d.1 as f64, 0.0);
                let dest = t.pos.add(step);
                self.set_collide_direction(t, dest, flag::CREATURE);
                let c = cr(t);
                c.state_count = if d.0 == 0 || d.1 == 0 { 1.0 / c.speed } else { core::f64::consts::SQRT_2 / c.speed };
                let centre = t.pos.cell_centre();
                let fix = V3::new(centre.x - t.pos.x, centre.y - t.pos.y, 0.0);
                let c = cr(t);
                c.delta = step.add(fix).scale(1.0 / c.state_count);
                c.anim.set(AnimKind::Walk);
            }
            St::Turn => {
                let a = t.angle;
                let c = cr(t);
                let ta = c.target_angle;
                c.angle_delta = c.speed * 10.0 * turn_sign(a, ta);
                c.state_count = (angle_diff(a, ta) / c.angle_delta).abs();
            }
            St::Wait => cr(t).state_count = self.fps,
            St::Sleep => {}
            St::GotoPlayer => {
                let c = cr(t);
                c.base_state = St::GotoPlayer;
                c.anim.set(AnimKind::Walk);
            }
            St::Attack => cr(t).anim.set(AnimKind::Attack),
            St::RemoveObject => cr(t).anim.set(AnimKind::Stand),
            St::BulletHit | St::ExplosionHit | St::ZombieHit => {
                let c = cr(t);
                let mut n = 0.0;
                let mut l = c.delta.len();
                while !(l < 0.01) {
                    n += 1.0;
                    l *= 0.65;
                    if n > 1000.0 {
                        break;
                    }
                }
                c.state_count = n;
                let pos = t.pos;
                self.blood(pos);
                self.clear_collide_cell(t);
                let v = self.rng.below(2);
                cr(t).anim.set(if v == 0 { AnimKind::Hit1 } else { AnimKind::Hit2 });
                self.sound(hurt_sfx(is_player, devil, false), pos);
                if is_player && s == St::ZombieHit {
                    self.voice(Sfx::ZombieBite, pos);
                }
                if self.map.flags_at(pos) & flag::STATIC_IMPASSABLE != 0 {
                    cr(t).delta = V3::ZERO;
                }
            }
            St::Dying => {
                let pos = t.pos;
                self.sound(hurt_sfx(is_player, devil, true), pos);
                self.clear_collide_cell(t);
                t.flags &= !tflag::COLLIDABLE;
                t.affect_flags = 0;
                let c = cr(t);
                c.anim.set(AnimKind::Dying);
                c.state_count = 0.0;
                self.log_kill(t);
            }
            St::Dead => {
                cr(t).state_count = if is_player { self.fps * 4.0 } else { self.fps * 2.0 };
                t.flags |= tflag::SORT_FLOOR;
                self.clear_collide_cell(t);
                cr(t).anim.set(AnimKind::Dead);
                let pos = t.pos;
                self.blood(pos);
            }
            St::PlayerControl => cr(t).base_state = St::PlayerControl,
            St::Respawn => {}
        }
        let _ = (id, devil);
    }

    // ------------------------------------------------------------------ per-tick
    pub fn process_creature(&mut self, id: ThingId, t: &mut Thing) {
        // Process_Normal: affects first, then the state function
        if !t.affectors.is_empty() {
            self.process_affects(id, t);
        }
        self.state_tick(id, t);
        match &mut t.kind {
            Kind::Player(_) => {
                let pos = t.pos;
                self.set_collide_direction(t, pos, flag::PLAYER);
                let c = cr(t);
                if c.invincible > 0 {
                    c.invincible -= 1;
                }
            }
            Kind::Devil(c) => c.fire_rate_count -= 1,
            _ => {}
        }
    }

    /// `ProcessAffects` (CThing_Creature.as:429-496).
    fn process_affects(&mut self, id: ThingId, t: &mut Thing) {
        let affs = std::mem::take(&mut t.affectors);
        let is_player = matches!(t.kind, Kind::Player(_));
        let dmg_active = self.settings.damage_active();
        cr(t).return_angle = t.angle;
        if cr(t).invincible != 0 {
            return;
        }
        for a in affs {
            let pos = t.pos;
            let next = match a.kind {
                affect::BULLET | affect::FIREBALL => {
                    if a.kind == affect::BULLET && is_player && !dmg_active {
                        continue;
                    }
                    let d = a.damage_at(pos);
                    let c = cr(t);
                    c.life -= d;
                    let v = (d / 5.0 * 2.0 / CELL_PX).max(0.3) / c.mass;
                    c.delta = pos.sub(a.from).normalize(v);
                    St::BulletHit
                }
                affect::EXPLOSION => {
                    if is_player && !dmg_active {
                        continue;
                    }
                    let d = a.damage_at(pos);
                    let c = cr(t);
                    c.life -= d;
                    let v = (d / 5.0 * 2.0 / CELL_PX / c.mass).min(0.3);
                    c.delta = pos.sub(a.from).normalize(v);
                    St::ExplosionHit
                }
                affect::ZOMBIE_ATTACK => {
                    let d = a.damage_at(pos);
                    let c = cr(t);
                    c.life -= d;
                    let v = (d / 5.0 / CELL_PX / c.mass).max(0.3);
                    c.delta = pos.sub(a.from).normalize(v);
                    St::ZombieHit
                }
                _ => continue,
            };
            let c = cr(t);
            c.delta.z = 0.0;
            c.hit_angle = c.delta.angle();
            t.angle = correct(cr(t).delta.angle() + PI);
            self.set_state(id, t, next);
        }
    }

    fn state_tick(&mut self, id: ThingId, t: &mut Thing) {
        let s = cr(t).state;
        let devil = matches!(t.kind, Kind::Devil(_));
        let is_player = matches!(t.kind, Kind::Player(_));
        match s {
            St::EnterMap => {
                let dc = cr(t).direction_cell;
                if self.map.flags(dc.0, dc.1) & flag::CREATURE == 0 || dc == (-1, -1) {
                    t.affect_flags = affect::BULLET | affect::EXPLOSION | affect::FIREBALL | if devil { affect::PLAYER_LOS } else { 0 };
                    t.flags |= tflag::COLLIDABLE;
                    cr(t).base_state = St::GotoPlayer;
                    self.set_state(id, t, if devil { St::RemoveObject } else { St::CellToCell });
                } else {
                    self.set_state(id, t, St::Wait);
                }
            }
            St::CellToCell => {
                let c = cr(t);
                c.state_count -= 1.0;
                if c.state_count > 0.0 {
                    c.anim.frame = (c.anim.frame + 0.34) % c.anim.kind.frames();
                    let d = c.delta;
                    t.pos.x += d.x;
                    t.pos.y += d.y;
                    self.move_thing(id, t);
                } else {
                    let cc = t.pos.cell_centre();
                    t.pos.x = cc.x;
                    t.pos.y = cc.y;
                    self.move_thing(id, t);
                    let b = cr(t).base_state;
                    self.set_state(id, t, b);
                }
            }
            St::Turn => {
                let ang = t.angle;
                let c = cr(t);
                c.state_count -= 1.0;
                if c.state_count > 0.0 {
                    let ad = c.angle_delta;
                    t.angle = correct(ang + ad);
                } else {
                    let (ta, b) = (c.target_angle, c.base_state);
                    t.angle = ta;
                    self.set_state(id, t, b);
                }
            }
            St::Sleep => {
                let c = cr(t);
                c.state_count -= 1.0;
                if !(c.state_count > 0.0) {
                    let r = c.return_state;
                    self.set_state(id, t, r);
                }
            }
            St::Wait => {
                let c = cr(t);
                c.state_count -= 1.0;
                if !(c.state_count > 0.0) {
                    let b = c.base_state;
                    self.set_state(id, t, b);
                }
            }
            St::GotoPlayer => {
                if devil {
                    self.devil_goto_player(id, t)
                } else {
                    self.zombie_goto_player(id, t)
                }
            }
            St::Attack => {
                if devil {
                    self.devil_attack(id, t)
                } else {
                    self.zombie_attack(id, t)
                }
            }
            St::RemoveObject => {
                let (x, y) = t.pos.cell();
                let (dx, dy) = DIR_DELTA[dir8(t.angle) as usize];
                if self.map.flags(x + dx, y + dy) & flag::OBJECT == 0 {
                    self.set_state(id, t, St::GotoPlayer);
                } else {
                    let a = Affect { kind: affect::DEVIL_ATTACK, damage: DEVIL_REMOVE_OBJECT_DAMAGE, from: t.pos, radius: 0.0, gid: t.gid };
                    self.affect_cell(x + dx, y + dy, &a);
                }
            }
            St::BulletHit | St::ExplosionHit | St::ZombieHit => self.state_bullet_hit(id, t, s),
            St::Dying => {
                let pos = t.pos;
                self.blood(pos);
                if cr(t).anim.animate(0.34) {
                    self.sound(Sfx::HitFloor, pos);
                    self.set_state(id, t, St::Dead);
                }
            }
            St::Dead => {
                let fps = self.fps;
                let sc = cr(t).state_count;
                t.alpha = if sc < fps { (sc / fps) as f32 } else { 1.0 };
                if is_player && sc < fps {
                    self.player_dead();
                }
                let c = cr(t);
                c.state_count -= 1.0;
                if c.state_count < 0.0 {
                    if is_player {
                        self.set_state(id, t, St::Respawn);
                        cr(t).state_count = PLAYER_RESPAWN_WAIT;
                    } else {
                        self.delete(id, t);
                    }
                }
            }
            St::PlayerControl => self.player_control(id, t),
            St::Respawn => self.player_respawn(id, t),
        }
    }

    fn state_bullet_hit(&mut self, id: ThingId, t: &mut Thing, s: St) {
        let mut delta = cr(t).delta;
        let q = self.creature_collide(t, &mut delta);
        if q.x.is_nan() || q.y.is_nan() {
            t.flags |= tflag::DEAD;
            self.set_state(id, t, St::Dying);
            return;
        }
        t.pos = q;
        self.move_thing(id, t);
        cr(t).delta = delta.scale(0.65);
        if s != St::ExplosionHit {
            let pos = t.pos;
            self.blood(pos);
        }
        if !(cr(t).life > 0.0) {
            t.affect_flags = 0;
            t.flags |= tflag::DEAD;
        }
        let c = cr(t);
        c.state_count -= 1.0;
        if c.state_count < 0.0 && !self.check_for_dead(id, t) {
            t.angle = cr(t).return_angle;
            self.set_state(id, t, St::Sleep);
            let c = cr(t);
            c.state_count = 3.0;
            c.return_state = c.base_state;
        }
    }

    fn check_for_dead(&mut self, id: ThingId, t: &mut Thing) -> bool {
        if !(cr(t).life > 0.0) || t.dead() {
            self.set_state(id, t, St::Dying);
            true
        } else {
            false
        }
    }

    /// `GetClosestPlayer` (CThing_Collection.as:86-134).
    fn closest_player(&self, p: V3) -> Option<(ThingId, V3, f64)> {
        let ps: Vec<(ThingId, &Thing)> = (0..2).filter_map(|s| self.players[s].and_then(|id| self.things.get(id).map(|t| (id, t)))).collect();
        let life = |t: &Thing| t.kind.creature().map(|c| c.life).unwrap_or(0.0);
        if ps.len() == 1 {
            return Some((ps[0].0, ps[0].1.pos, life(ps[0].1)));
        }
        let mut best: Option<(f64, ThingId, V3, f64)> = None;
        for &(id, t) in &ps {
            if t.dead() {
                continue;
            }
            let d = t.pos.dist2d_sqr(p);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, id, t.pos, life(t)));
            }
        }
        best.map(|b| (b.1, b.2, b.3)).or_else(|| ps.first().map(|(id, t)| (*id, t.pos, life(t))))
    }

    fn target_dir(&self, t: &Thing, target: V3) -> u8 {
        let ta = atan2(floor(target.y) + 0.5 - t.pos.y, floor(target.x) + 0.5 - t.pos.x);
        dir8(ta)
    }

    fn zombie_goto_player(&mut self, id: ThingId, t: &mut Thing) {
        let Some((_, tp, _)) = self.closest_player(t.pos) else {
            self.set_state(id, t, St::Wait);
            return;
        };
        let cur = dir8(t.angle);
        let (x, y) = t.pos.cell();
        let tdir = self.target_dir(t, tp);
        if self.map.nav_real(x, y, tdir) & flag::PLAYER != 0 {
            self.with_direction(id, t, St::Attack, cur, tdir);
            return;
        }
        let stale = self.nav_stale_ticks();
        match self.map.nav_direction(x, y, cur, tdir, flag::NON_MOVABLE, false, stale, &mut self.rng) {
            Some(d) => self.with_direction_wait(id, t, St::CellToCell, cur, d),
            None => self.set_state(id, t, St::Wait),
        }
    }

    fn zombie_attack(&mut self, id: ThingId, t: &mut Thing) {
        let c = cr(t);
        let s = (0.3 * (c.speed * 25.0 * 1.5)).min(1.0);
        if c.anim.animate(s) {
            let (x, y) = t.pos.cell();
            let (dx, dy) = DIR_DELTA[dir8(t.angle) as usize];
            let a = Affect { kind: affect::ZOMBIE_ATTACK, damage: cr(t).damage, from: t.pos, radius: 0.0, gid: t.gid };
            self.affect_cell(x + dx, y + dy, &a);
            let r = cr(t).return_state;
            self.set_state(id, t, St::Sleep);
            let c = cr(t);
            c.state_count = ZOMBIE_ATTACK_SLEEP;
            c.return_state = r;
        }
    }

    fn devil_brain(&mut self, id: ThingId, t: &mut Thing) -> Option<V3> {
        let (_, tp, tlife) = self.closest_player(t.pos)?;
        if !self.devil_attack_decision(t, tp, tlife) {
            cr(t).can_attack = true;
            return Some(tp);
        }
        let pos = t.pos;
        let c = cr(t);
        c.damage_multiply = false;
        c.attack_angle = tp.sub(pos).angle();
        self.set_state(id, t, St::Attack);
        None
    }

    fn devil_attack_decision(&mut self, t: &Thing, tp: V3, tlife: f64) -> bool {
        let c = t.kind.creature().expect("devil");
        if !c.can_attack || c.fire_rate_count > 0 || !(tlife > 0.0) {
            return false;
        }
        if dir8(tp.sub(t.pos).angle()) != dir8(t.angle) {
            return false;
        }
        if t.pos.dist_sqr(tp) > c.attack_range * c.attack_range {
            return false;
        }
        let hit = self.collide_line(t.gid, t.pos, tp, FIREBALL_LOS_RADIUS, affect::PLAYER_LOS, false);
        hit.and_then(|h| h.thing).and_then(|id| self.things.get(id)).is_some_and(|o| matches!(o.kind, Kind::Player(_)))
    }

    fn devil_goto_player(&mut self, id: ThingId, t: &mut Thing) {
        let Some(tp) = self.devil_brain(id, t) else { return };
        let cur = dir8(t.angle);
        let (x, y) = t.pos.cell();
        let tdir = self.target_dir(t, tp);
        if self.map.nav_real(x, y, tdir) & flag::OBJECT != 0 {
            let c = cr(t);
            c.attack_angle = dir8_angle(cur);
            c.damage_multiply = true;
            self.with_direction(id, t, St::Attack, cur, tdir);
            return;
        }
        let stale = self.nav_stale_ticks();
        match self.map.nav_direction(x, y, cur, tdir, flag::NON_MOVABLE, true, stale, &mut self.rng) {
            Some(d) => self.with_direction_wait(id, t, St::CellToCell, cur, d),
            None => self.set_state(id, t, St::Wait),
        }
    }

    fn devil_attack(&mut self, id: ThingId, t: &mut Thing) {
        let c = cr(t);
        let s = (0.2 * (c.speed * 25.0 * 1.5)).min(1.0);
        let (end, newf, fi) = c.anim.animate_ret(s);
        if newf && fi == 3 {
            let aa = c.attack_angle;
            let dmg = c.damage;
            let breaker = c.damage_multiply;
            let r = t.radius();
            let mut p = t.pos.add(dir(aa).scale(r + r / 2.0));
            p.z = FIREBALL_Z;
            self.spawn_fireball(p, aa, t.gid, dmg, breaker);
            self.voice(Sfx::DevilSpit, p);
            cr(t).fire_rate_count = 0;
        }
        if end {
            let r = cr(t).return_state;
            self.set_state(id, t, r);
        }
    }

    // ------------------------------------------------------------------ player
    fn player_control(&mut self, id: ThingId, t: &mut Thing) {
        let fps = self.fps;
        let Kind::Player(p) = &mut t.kind else { return };
        // regen
        if p.c.life > 0.0 && p.c.life < p.c.max_life {
            p.c.life = (p.c.life + p.c.max_life / (fps * PLAYER_REGEN_SECONDS)).min(p.c.max_life);
        }
        let i = p.input;
        let dy = if i.has(btn::UP) {
            -1.0
        } else if i.has(btn::DOWN) {
            1.0
        } else {
            0.0
        };
        let dx = if i.has(btn::LEFT) {
            -1.0
        } else if i.has(btn::RIGHT) {
            1.0
        } else {
            0.0
        };
        let mut delta = V3::new(dx, dy, 0.0).scale(p.c.speed);
        let slot = p.slot;
        // REMAKE: facing follows the mouse aim (original: facing = movement direction)
        t.angle = p.aim;
        let np = self.player_collide(t, &mut delta);
        let moved = np != t.pos;
        if moved {
            t.pos = np;
            self.move_thing(id, t);
        }
        let Kind::Player(p) = &mut t.kind else { return };
        p.moving = moved;
        p.c.delta = delta;
        // weapon selection (number keys / wheel / Q,E)
        let want = match p.input.weapon {
            WeaponCmd::Select(s) => Some(s as usize % 10),
            WeaponCmd::Next => self.cycle_weapon(t, 1),
            WeaponCmd::Prev => self.cycle_weapon(t, -1),
            WeaponCmd::None => None,
        };
        if let Kind::Player(p) = &mut t.kind {
            p.input.weapon = WeaponCmd::None;
        }
        if let Some(w) = want {
            if let Kind::Player(p) = &mut t.kind {
                p.fire_pressed = false;
                p.fire_released = false;
            }
            self.select_weapon(t, w);
        }
        // right-click shortcut: detonate own charge packs
        if let Kind::Player(p) = &mut t.kind
            && p.input.has(btn::DETONATE)
        {
            p.input.buttons &= !btn::DETONATE;
            p.weapons[WeaponId::ChargePack as usize].detonate = false;
            self.detonate_packs(slot);
        }
        self.weapon_update(id, t);
        if let Kind::Player(p) = &mut t.kind {
            let kind = if p.moving { AnimKind::Walk } else { AnimKind::Stand };
            p.c.anim.set(kind);
            let sp = p.c.speed * 2.0;
            p.c.anim.animate(sp);
        }
    }

    fn player_respawn(&mut self, id: ThingId, t: &mut Thing) {
        let Kind::Player(p) = &mut t.kind else { return };
        p.c.state_count -= 1.0;
        if p.c.state_count > 0.0 {
            return;
        }
        let slot = p.slot;
        let Some(sp) = self.respawn_point(slot) else { return };
        t.affect_flags = PLAYER_AFFECTS;
        t.flags = tflag::COLLIDABLE;
        t.pos = sp.pos;
        t.angle = sp.angle;
        t.alpha = 1.0;
        self.move_thing(id, t);
        let dm = self.settings.mode == Mode::Deathmatch;
        let Kind::Player(p) = &mut t.kind else { return };
        p.c.invincible = if dm { PLAYER_RESPAWN_INVINCIBLE_DM } else { PLAYER_RESPAWN_INVINCIBLE_COOP };
        p.c.life = p.c.max_life;
        p.aim = sp.angle;
        reset_weapons(p);
        self.player_count += 1;
        self.set_state(id, t, St::PlayerControl);
    }

    /// Player-visible: is this player drawn this tick (blink while invincible, hidden while respawning)?
    pub fn player_visible(t: &Thing) -> bool {
        match &t.kind {
            Kind::Player(p) => p.c.state != St::Respawn && (p.c.invincible == 0 || p.c.invincible % 2 == 0),
            _ => true,
        }
    }

    pub(crate) fn msg_out_of_ammo(&mut self, name: &str) {
        self.message(format!("{name} is out of ammo!"), MsgColor::Critical);
        self.ev(Event::Sound { sfx: Sfx::Empty, x: 0.0, y: 0.0, variant: 0 });
    }
}
