//! Placeables (Thing/Object/*), shots (Thing/Shot/*) and explosions (CThing_Effect_Explosion).

use crate::consts::*;
use crate::event::{Event, MsgColor, Sfx};
use crate::map::flag;
use crate::math::*;
use crate::thing::*;
use crate::weapons::WeaponId;
use crate::world::{World, add_weapon};

impl World {
    // ------------------------------------------------------------------ spawners
    pub fn spawn_barrel(&mut self, p: V3, damage: f64, owner: Option<u8>) -> ThingId {
        let on_player = self.map.flags_at(p) & flag::PLAYER != 0;
        let b = Barrel { damage, waiting_for_player: on_player, growing: false, bigbang: 0, cluster: false };
        let mut t = self.new_thing(p.cell_centre(), 0.0, None, Kind::Barrel(b));
        t.height = OBJECT_HEIGHT;
        t.affect_flags = affect::BULLET | affect::EXPLOSION | affect::DEVIL_ATTACK | affect::FIREBALL;
        t.owner = owner;
        if !on_player {
            t.radius = Some(OBJECT_RADIUS);
            t.flags |= tflag::COLLIDABLE;
        }
        let (x, y) = p.cell();
        self.map.set_flag(x, y, flag::OBJECT);
        self.add(t)
    }

    pub fn spawn_wall(&mut self, p: V3, owner: Option<u8>) -> ThingId {
        let on_player = self.map.flags_at(p) & flag::PLAYER != 0;
        let w = Wall { life: WALL_LIFE, max_life: WALL_LIFE, waiting_for_player: on_player, growing: false, dying: -1, sleeping: true };
        let mut t = self.new_thing(p.cell_centre(), 0.0, None, Kind::Wall(w));
        t.height = OBJECT_HEIGHT;
        t.affect_flags = affect::BULLET | affect::EXPLOSION | affect::ZOMBIE_ATTACK | affect::DEVIL_ATTACK | affect::FIREBALL;
        t.owner = owner;
        if !on_player {
            t.radius = Some(OBJECT_RADIUS);
            t.flags |= tflag::COLLIDABLE;
        }
        let (x, y) = p.cell();
        self.map.set_flag(x, y, flag::OBJECT);
        self.add(t)
    }

    pub fn spawn_pickup(&mut self, c: (i32, i32), drop: bool) -> ThingId {
        let life = if drop { (self.fps * PICKUP_DROP_LIFE_S) as i32 } else { 0 };
        let pk = Pickup { delete_on_pickup: drop, life, hidden_for: 0, home: c };
        let t = self.new_thing(V3::new(c.0 as f64 + 0.5, c.1 as f64 + 0.5, 0.0), 0.0, None, Kind::Pickup(pk));
        self.add(t)
    }

    pub fn spawn_mine(&mut self, p: V3, gid: u32, slot: u8, damage: f64, dm: bool) -> ThingId {
        let m = Mine { damage, test_flags: flag::CREATURE | if dm { flag::PLAYER } else { 0 }, waiting_clear: dm, counter: 0.0, armed: false };
        let mut t = self.new_thing(p, 0.0, Some(gid), Kind::Mine(m));
        t.owner = Some(slot);
        self.add(t)
    }

    pub fn spawn_chargepack(&mut self, p: V3, gid: u32, slot: u8, damage: f64) -> ThingId {
        let c = ChargePack { damage, detonate: false, counter: 0.0, owner_slot: slot };
        let mut t = self.new_thing(p, 0.0, Some(gid), Kind::ChargePack(c));
        t.owner = Some(slot);
        self.add(t)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_bullet(&mut self, m: V3, angle: f64, gid: u32, slot: u8, damage: f64, range: f64, delay: bool, pierce: bool) -> ThingId {
        let a = correct(angle);
        let dest = m.add(dir(a).scale(range));
        let drift = V3::new(0.0, (self.rng.below(4) + 2) as f64 / 32.0, (self.rng.below(4) + 2) as f64 / 32.0);
        let b = Bullet { damage, dest, life: BULLET_LIFE, delay, fired: false, pierce, drift };
        let mut t = self.new_thing(m, a, Some(gid), Kind::Bullet(b));
        t.owner = Some(slot);
        self.add(t)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_rocket(&mut self, m: V3, angle: f64, gid: u32, slot: u8, damage: f64, bigbang: u8, cluster: bool) -> ThingId {
        let r = Rocket { damage, vel: dir(angle).scale(ROCKET_SPEED), bigbang, cluster };
        let mut t = self.new_thing(m, correct(angle), Some(gid), Kind::Rocket(r));
        t.radius = Some(ROCKET_RADIUS);
        t.owner = Some(slot);
        self.add(t)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_grenade(&mut self, m: V3, angle: f64, gid: u32, slot: u8, damage: f64, power: f64, bigbang: u8, cluster: bool) -> ThingId {
        let d = dir(angle);
        let vel = V3::new(d.x, d.y, 0.5).scale(power);
        let g = Grenade { damage, vel, life: GRENADE_LIFE, bigbang, cluster };
        let mut p = m;
        p.z = GRENADE_Z;
        let mut t = self.new_thing(p, correct(angle), Some(gid), Kind::Grenade(g));
        t.radius = Some(GRENADE_RADIUS);
        t.owner = Some(slot);
        self.add(t)
    }

    pub fn spawn_fireball(&mut self, p: V3, angle: f64, gid: u32, damage: f64, breaker: bool) -> ThingId {
        let f = Fireball { damage, vel: dir(angle).scale(FIREBALL_SPEED), breaker };
        let mut t = self.new_thing(p, correct(angle), Some(gid), Kind::Fireball(f));
        t.radius = Some(if breaker { FIREBALL_BREAKER_RADIUS } else { FIREBALL_RADIUS });
        self.add(t)
    }

    pub fn spawn_explosion(&mut self, p: V3, damage: f64, bigbang: u8, cluster: bool, owner: Option<u8>, delay: i32) -> ThingId {
        let e = Explosion { damage, radius: explosion_radius(damage), delay, cluster, bigbang, exploded: false, anim: 0.0, started: false };
        let mut t = self.new_thing(p, 0.0, None, Kind::Explosion(e));
        t.owner = owner;
        self.add(t)
    }

    // ------------------------------------------------------------------ dispatch
    pub fn process_object(&mut self, id: ThingId, t: &mut Thing) {
        match t.kind.class() {
            Class::Barrel => self.process_barrel(id, t),
            Class::Wall => self.process_wall(id, t),
            Class::Mine => self.process_mine(id, t),
            Class::ChargePack => self.process_chargepack(id, t),
            Class::Pickup => self.process_pickup(id, t),
            Class::Bullet | Class::Railgun => self.process_bullet(id, t),
            Class::Rocket => self.process_rocket(id, t),
            Class::Grenade | Class::Cluster => self.process_grenade(id, t),
            Class::Fireball => self.process_fireball(id, t),
            Class::Explosion => self.process_explosion(id, t),
            _ => {}
        }
    }

    /// Spawn-in shared by barrels and walls: wait for the player to leave, then grow.
    fn object_spawn_in(&mut self, t: &mut Thing, grow_to: f64, final_radius: Option<f64>) -> bool {
        let (waiting, growing) = match &mut t.kind {
            Kind::Barrel(b) => (&mut b.waiting_for_player, &mut b.growing),
            Kind::Wall(w) => (&mut w.waiting_for_player, &mut w.growing),
            _ => return true,
        };
        if *waiting {
            if self.map.flags_at(t.pos) & flag::PLAYER != 0 {
                return false;
            }
            *waiting = false;
            *growing = true;
        }
        if *growing {
            let r = t.radius.unwrap_or(0.0);
            if r < grow_to {
                t.radius = Some(r + 0.05);
                t.flags |= tflag::COLLIDABLE;
                return false;
            }
            *growing = false;
            if let Some(f) = final_radius {
                t.radius = Some(f);
            }
            t.flags |= tflag::COLLIDABLE;
        }
        true
    }

    /// `CThing_Object_Barrel`: explodes on the first accepted affect, no HP or distance check.
    fn process_barrel(&mut self, id: ThingId, t: &mut Thing) {
        if !self.object_spawn_in(t, OBJECT_RADIUS, Some(OBJECT_RADIUS)) {
            return;
        }
        let hit = t.affectors.iter().any(|a| matches!(a.kind, affect::DEVIL_ATTACK | affect::BULLET | affect::FIREBALL | affect::EXPLOSION));
        t.affectors.clear();
        if !hit {
            return;
        }
        let Kind::Barrel(b) = &t.kind else { return };
        let dmg = b.damage;
        let up = self.up.barrel;
        let (x, y) = t.pos.cell();
        self.map.clear_flag(x, y, flag::OBJECT);
        self.delete(id, t);
        self.spawn_explosion(t.pos, dmg, up.bigbang(), up.cluster, t.owner, 0);
    }

    /// `CThing_Object_Wall`: 1000 HP, explosion falloff applies.
    fn process_wall(&mut self, id: ThingId, t: &mut Thing) {
        if let Kind::Wall(w) = &mut t.kind
            && w.dying >= 0 {
                w.dying += 1;
                t.alpha = (1.0 - w.dying as f32 * 0.2).max(0.0);
                if w.dying >= 5 {
                    let (x, y) = t.pos.cell();
                    self.map.clear_flag(x, y, flag::OBJECT);
                    self.delete(id, t);
                }
                return;
            }
        if !self.object_spawn_in(t, 0.48, None) {
            return;
        }
        if t.affectors.is_empty() {
            return;
        }
        let affs = std::mem::take(&mut t.affectors);
        let pos = t.pos;
        let Kind::Wall(w) = &mut t.kind else { return };
        for a in affs {
            w.life -= a.damage_at(pos);
        }
        if w.life <= 0.0 {
            w.dying = 0;
            t.affect_flags = 0;
            self.ev(Event::Smoke { x: pos.x as f32, y: pos.y as f32, z: 0.5 });
            self.scorch(pos);
        }
    }

    /// `CThing_Object_Mine` (Claymore): triggers on its own cell's Creature (+Player in DM) flag.
    fn process_mine(&mut self, id: ThingId, t: &mut Thing) {
        let flags = self.map.flags_at(t.pos);
        let fps = self.fps;
        let Kind::Mine(m) = &mut t.kind else { return };
        if m.waiting_clear {
            if flags & m.test_flags == 0 {
                m.waiting_clear = false;
            }
            return;
        }
        if !m.armed {
            if flags & m.test_flags != 0 {
                m.armed = true;
                m.counter = fps * 2.0;
                let p = t.pos;
                self.sound(Sfx::Arm, p);
            }
            return;
        }
        m.counter -= 1.0;
        if m.counter < 0.0 {
            let dmg = m.damage;
            let up = self.up.mine;
            self.delete(id, t);
            self.spawn_explosion(t.pos, dmg, up.bigbang(), up.cluster, t.owner, 0);
        }
    }

    fn process_chargepack(&mut self, id: ThingId, t: &mut Thing) {
        let fps = self.fps;
        let Kind::ChargePack(c) = &mut t.kind else { return };
        if !c.detonate {
            return;
        }
        if c.counter == 0.0 {
            c.counter = fps / 10.0;
            let p = t.pos;
            self.sound(Sfx::Arm, p);
        }
        let Kind::ChargePack(c) = &mut t.kind else { return };
        c.counter -= 1.0;
        if c.counter < 0.0 {
            let dmg = c.damage;
            let up = self.up.chargepack;
            self.delete(id, t);
            self.spawn_explosion(t.pos, dmg, up.bigbang(), up.cluster, t.owner, 0);
        }
    }

    fn process_pickup(&mut self, id: ThingId, t: &mut Thing) {
        let fps = self.fps;
        let respawn = if self.settings.mode == crate::world::Mode::Deathmatch { PICKUP_RESPAWN_DM_S } else { PICKUP_RESPAWN_S };
        let Kind::Pickup(pk) = &mut t.kind else { return };
        if pk.hidden_for > 0 {
            pk.hidden_for -= 1;
            if pk.hidden_for == 0 {
                self.move_thing(id, t);
            }
            return;
        }
        if pk.delete_on_pickup {
            pk.life -= 1;
            t.alpha = if (pk.life as f64) < fps { (pk.life as f64 / fps) as f32 } else { 1.0 };
            if pk.life <= 0 {
                self.delete(id, t);
                return;
            }
        }
        let (x, y) = t.pos.cell();
        if self.map.flags(x, y) & flag::PLAYER == 0 {
            return;
        }
        let Some(pid) = self.map.cell(x, y).objects.iter().rev().copied().find(|&o| self.things.get(o).is_some_and(|ot| matches!(ot.kind, Kind::Player(_)))) else {
            return;
        };
        if self.things.get(pid).is_none_or(|p| p.dead()) {
            return;
        }
        self.random_pickup(pid);
        let p = t.pos;
        self.sound(Sfx::Pickup, p);
        let delete = matches!(&t.kind, Kind::Pickup(pk) if pk.delete_on_pickup);
        if delete {
            self.delete(id, t);
        } else {
            self.mapwho_hide(id, t);
            if let Kind::Pickup(pk) = &mut t.kind {
                pk.hidden_for = (fps * respawn) as i32;
            }
        }
    }

    /// `RandomPickup` (CThing_Creature_Player.as:356-400).
    fn random_pickup(&mut self, pid: ThingId) {
        let roll = self.rng.random();
        let ups = self.up.weapon;
        let Some(t) = self.things.get_mut(pid) else { return };
        let Kind::Player(p) = &mut t.kind else { return };
        let mut cands: Vec<(Option<usize>, f64)> = Vec::new();
        let mut sum = 0.0;
        for (i, w) in p.weapons.iter().enumerate().skip(1) {
            if !w.active {
                continue;
            }
            let wt = (1.0 - w.ammo.max(0) as f64 / w.total_ammo as f64) * 0.75 + 0.25;
            sum += wt;
            cands.push((Some(i), wt));
        }
        if p.c.life < p.c.max_life {
            let wt = (1.0 - p.c.life / p.c.max_life) * sum;
            cands.push((None, wt));
            sum += wt;
        }
        let mut r = roll * sum;
        let mut pick = None;
        for (c, wt) in cands {
            if r < wt {
                pick = Some(c);
                break;
            }
            r -= wt;
        }
        let text = match pick {
            Some(Some(i)) => {
                let w = WeaponId::from_index(i);
                add_weapon(p, w, &ups[i]);
                format!("Picked up {}", w.def().name)
            }
            Some(None) => {
                p.c.life = p.c.max_life;
                "Life up!".to_string()
            }
            None => return,
        };
        self.message(text, MsgColor::Info);
    }

    // ------------------------------------------------------------------ shots
    fn process_bullet(&mut self, id: ThingId, t: &mut Thing) {
        let Kind::Bullet(b) = &mut t.kind else { return };
        if !b.fired {
            if b.delay {
                b.delay = false;
                return;
            }
            b.fired = true;
            let (dest, dmg, pierce) = (b.dest, b.damage, b.pierce);
            self.move_thing(id, t);
            let gid = t.gid;
            let p1 = t.pos;
            let slot = t.owner.unwrap_or(crate::event::NO_SLOT);
            let mut end = dest;
            if pierce {
                if let Some(h) = self.collide_line(gid, p1, dest, BULLET_RADIUS, affect::BULLET, true) {
                    end = V3::new(h.poi.x, h.poi.y, p1.z);
                }
                let a = Affect { kind: affect::BULLET, damage: dmg, from: p1, radius: 0.0, gid };
                self.affect_line(gid, p1, end, BULLET_RADIUS, &a);
            } else if let Some(h) = self.collide_line(gid, p1, dest, BULLET_RADIUS, affect::BULLET, false) {
                end = V3::new(h.poi.x, h.poi.y, p1.z);
                if let Some(tid) = h.thing {
                    let a = Affect { kind: affect::BULLET, damage: dmg, from: p1, radius: 0.0, gid };
                    self.push_affect(tid, a);
                }
                if self.rng.below(3) == 0 {
                    self.ev(Event::BulletHit { x: end.x as f32, y: end.y as f32 });
                }
                self.sound(Sfx::HitWall, end);
            }
            if let Kind::Bullet(b) = &mut t.kind {
                b.dest = end;
            }
            self.ev(Event::Tracer { x1: p1.x as f32, y1: p1.y as f32, z1: p1.z as f32, x2: end.x as f32, y2: end.y as f32, rail: pierce, slot });
            return;
        }
        b.life -= 1;
        if b.life <= 0 {
            self.delete(id, t);
        }
    }

    /// `CThing_Shot_Rocket`: accelerates ×1.1 per tick, explodes at its pre-move position.
    fn process_rocket(&mut self, id: ThingId, t: &mut Thing) {
        if self.rng.below(2) == 0 {
            self.ev(Event::Smoke { x: t.pos.x as f32, y: t.pos.y as f32, z: t.pos.z as f32 });
        }
        let Kind::Rocket(r) = &mut t.kind else { return };
        r.vel = r.vel.scale(ROCKET_ACCEL);
        let (vel, dmg, bb, cl) = (r.vel, r.damage, r.bigbang, r.cluster);
        let gid = t.gid;
        let p = t.pos;
        if self.collide_line(gid, p, p.add(vel), BULLET_RADIUS, affect::BULLET, false).is_some() {
            self.delete(id, t);
            self.spawn_explosion(p, dmg, bb, cl, t.owner, 0);
        } else {
            t.pos = p.add(vel);
            self.move_thing(id, t);
        }
    }

    /// `CThing_Shot_Grenade` / `CThing_Shot_ClusterShell`: bounce physics, fixed fuse.
    fn process_grenade(&mut self, id: ThingId, t: &mut Thing) {
        let (Kind::Grenade(g) | Kind::Cluster(g)) = &mut t.kind else { return };
        g.vel.z -= GRENADE_GRAVITY;
        if t.pos.z + g.vel.z < 0.0 {
            g.vel.z = g.vel.z.abs();
            if g.vel.z <= GRENADE_GRAVITY {
                g.vel.z = 0.0;
            }
            g.vel = g.vel.scale(0.5);
            t.pos.z = 0.0;
        }
        let mut vel = g.vel;
        let bounced = self.bounce_collide(t, &mut vel);
        if bounced {
            vel = vel.scale2d(0.25);
        }
        if bounced && vel.len() > 0.06 {
            let p = t.pos;
            self.sound(Sfx::GrenadeBounce, p);
        }
        t.pos = t.pos.add(vel);
        self.move_thing(id, t);
        let (Kind::Grenade(g) | Kind::Cluster(g)) = &mut t.kind else { return };
        g.vel = vel;
        g.life -= 1;
        if g.life <= 0 {
            let (dmg, bb, cl) = (g.damage, g.bigbang, g.cluster);
            let is_cluster = matches!(t.kind, Kind::Cluster(_));
            self.delete(id, t);
            let p = V3::new(t.pos.x, t.pos.y, 0.0);
            if is_cluster {
                self.spawn_explosion(p, dmg, 0, false, t.owner, 0);
            } else {
                self.spawn_explosion(p, dmg, bb, cl, t.owner, 0);
            }
        }
    }

    fn process_fireball(&mut self, id: ThingId, t: &mut Thing) {
        let Kind::Fireball(f) = &mut t.kind else { return };
        f.vel = f.vel.scale(FIREBALL_ACCEL);
        let (vel, dmg, breaker) = (f.vel, f.damage, f.breaker);
        if self.generic_collide(t, vel) {
            let a = if breaker {
                Affect { kind: affect::DEVIL_ATTACK, damage: FIREBALL_BREAKER_DAMAGE, from: t.pos, radius: 0.0, gid: t.gid }
            } else {
                Affect { kind: affect::FIREBALL, damage: dmg, from: t.pos, radius: 0.0, gid: t.gid }
            };
            let r = t.radius();
            self.affect_area(t.pos, r, &a);
            self.ev(Event::Explosion { x: t.pos.x as f32, y: t.pos.y as f32, radius: r as f32 * 0.5 });
            self.delete(id, t);
        } else {
            t.pos = t.pos.add(vel);
            self.move_thing(id, t);
        }
    }

    /// `CThing_Effect_Explosion`: children, delay, area damage with falloff.
    fn process_explosion(&mut self, id: ThingId, t: &mut Thing) {
        let Kind::Explosion(e) = &mut t.kind else { return };
        if !e.started {
            e.started = true;
            let (dmg, cluster, bb) = (e.damage, e.cluster, e.bigbang);
            self.move_thing(id, t);
            let owner = t.owner;
            let pos = t.pos;
            if cluster {
                for k in 0..4 {
                    let a = k as f64 * PI / 2.0 + self.rng.range(-PI / 8.0, PI / 8.0);
                    let sp = 0.05 + self.rng.random() * 0.05;
                    let d = dir(a);
                    let life = CLUSTER_LIFE_MIN + self.rng.below(CLUSTER_LIFE_RAND) as i32;
                    let g = Grenade { damage: dmg, vel: V3::new(d.x * sp, d.y * sp, 0.5), life, bigbang: 0, cluster: false };
                    let mut c = self.new_thing(pos, a, None, Kind::Cluster(g));
                    c.radius = Some(GRENADE_RADIUS);
                    c.owner = owner;
                    self.add(c);
                }
            }
            if bb > 0 {
                let step = TAU / (1.5 * bb as f64);
                let mut a = 0.0;
                while a < TAU - 1e-9 {
                    let j = self.rng.range(-step / 8.0, step / 8.0);
                    let cp = pos.add(dir(a + j));
                    let delay = 2 + self.rng.below(4) as i32;
                    self.spawn_explosion(cp, dmg, 0, false, owner, delay);
                    a += step;
                }
            }
        }
        let Kind::Explosion(e) = &mut t.kind else { return };
        if !e.exploded {
            e.delay -= 1;
            if e.delay < 0 {
                e.exploded = true;
                let (dmg, r) = (e.damage, e.radius);
                let p = t.pos;
                self.ev(Event::Shake { amount: EXPLOSION_SHAKE as f32 });
                self.ev(Event::Flash);
                self.ev(Event::Explosion { x: p.x as f32, y: p.y as f32, radius: r as f32 });
                let a = Affect { kind: affect::EXPLOSION, damage: dmg, from: p, radius: r, gid: t.gid };
                self.affect_area(p, r, &a);
                self.scorch(p);
                self.sound(Sfx::Explosion, p);
            }
            return;
        }
        e.anim += 1.0;
        if e.anim as i32 >= EXPLOSION_LINGER {
            self.delete(id, t);
        }
    }
}
