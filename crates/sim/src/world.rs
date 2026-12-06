//! `CWorld` + `CThing_Collection.Process` + `CUpgrades.Process`: the authoritative game world.

use crate::consts::*;
use crate::event::{DecalKind, Event, MsgColor, Sfx};
use crate::input::InputFrame;
use crate::map::{Map, MapDef, flag};
use crate::math::{V3, dir8_angle};
use crate::rng::Rng;
use crate::thing::*;
use crate::upgrades::{Difficulty, UNLOCKS, UpTarget, Upgrades, unlock_text};
use crate::weapons::{NUM_WEAPONS, WeaponId, WeaponInst};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Mode {
    Single = 0,
    Coop = 1,
    Deathmatch = 2,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub mode: Mode,
    pub map: u8,
    pub difficulty: u8,
    pub devils: bool,
    /// Friendly / self damage from bullets and explosions (forced on in Deathmatch).
    pub damage: bool,
    pub collisions: bool,
    /// Index into `DM_DEATH_LIMITS`.
    pub death_limit: u8,
    /// 0 slow, 1 normal, 2 fast.
    pub speed: u8,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { mode: Mode::Single, map: 0, difficulty: 0, devils: true, damage: true, collisions: true, death_limit: 1, speed: 1 }
    }
}

impl Settings {
    pub fn fps(&self) -> f64 {
        BASE_FPS * match self.speed {
            0 => 0.5,
            2 => 2.0,
            _ => 1.0,
        }
    }
    pub fn damage_active(&self) -> bool {
        self.mode == Mode::Deathmatch || self.damage
    }
    pub fn death_limit_value(&self) -> u32 {
        DM_DEATH_LIMITS[(self.death_limit as usize).min(3)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameResult {
    /// Single / Co-op: everyone died.
    GameOver,
    /// Deathmatch winner slot.
    Winner(u8),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SpawnPoint {
    pub pos: V3,
    pub cell: (i32, i32),
    pub next: (i32, i32),
    pub angle: f64,
}

#[derive(Clone, Debug)]
pub struct World {
    pub settings: Settings,
    pub def: Option<MapDef>,
    pub map: Map,
    pub things: Things,
    pub up: Upgrades,
    pub rng: Rng,
    pub tick: u64,
    pub fps: f64,
    pub players: [Option<ThingId>; 2],
    pub player_count: i32,
    pub deaths: [u32; 2],
    pub score: u64,
    pub result: Option<GameResult>,
    pub paused: bool,
    pub counters: [i32; 16],
    pub events: Vec<Event>,
    delete_list: Vec<ThingId>,
    pub spawn_zombie: Vec<SpawnPoint>,
    pub spawn_devil: Vec<SpawnPoint>,
    pub spawn_player: Vec<SpawnPoint>,
    pub player_start: Option<SpawnPoint>,
    /// Grenade open-floor distance table: (power, distance) for aim-distance throws.
    grenade_table: Vec<(f64, f64)>,
}

impl World {
    /// New world with player 0 (and player 1 unless Single).
    pub fn new(settings: Settings, def: &MapDef, seed: u64) -> World {
        let two = settings.mode != Mode::Single;
        World::new_with(settings, def, seed, [true, two])
    }

    /// New world spawning only the player slots marked present (online Co-op may start with
    /// one player; the other can drop in later via [`World::add_player`]).
    pub fn new_with(settings: Settings, def: &MapDef, seed: u64, present: [bool; 2]) -> World {
        let fps = settings.fps();
        let mut w = World {
            map: Map::new(def),
            def: Some(def.clone()),
            things: Things::default(),
            up: Upgrades::new(settings.devils && settings.mode != Mode::Deathmatch),
            rng: Rng::new(seed),
            tick: 0,
            fps,
            players: [None, None],
            player_count: 0,
            deaths: [0, 0],
            score: 0,
            result: None,
            paused: false,
            counters: [0; 16],
            events: Vec::new(),
            delete_list: Vec::new(),
            spawn_zombie: Vec::new(),
            spawn_devil: Vec::new(),
            spawn_player: Vec::new(),
            player_start: None,
            grenade_table: grenade_distance_table(),
            settings,
        };
        w.up.set_level(1);
        w.init_things(def, present);
        w.init_cleanup();
        w
    }

    /// Spawn a player for a slot that joined mid-game (Co-op drop-in), next to the partner.
    /// Returns false if no free spawn point exists yet (call again later).
    pub fn add_player(&mut self, slot: u8) -> bool {
        if self.player(slot as usize).is_some() {
            return true;
        }
        let Some(sp) = self.respawn_point(slot).or(self.player_start) else { return false };
        self.spawn_player_thing(slot, sp);
        true
    }

    fn spawn_point(&self, (x, y): (i32, i32), angle: f64) -> SpawnPoint {
        SpawnPoint { pos: V3::new(x as f64 + 0.5, y as f64 + 0.5, 0.0), cell: (x, y), next: (x, y), angle }
    }

    /// `CWorld.InitThings` (CWorld.as:78-118).
    fn init_things(&mut self, def: &MapDef, present: [bool; 2]) {
        for &c in &def.barrels {
            let p = V3::new(c.0 as f64 + 0.5, c.1 as f64 + 0.5, 0.0);
            self.spawn_barrel(p, MAP_BARREL_DAMAGE, None);
        }
        for &c in &def.walls {
            let p = V3::new(c.0 as f64 + 0.5, c.1 as f64 + 0.5, 0.0);
            self.spawn_wall(p, None);
        }
        for &c in &def.pickups {
            self.spawn_pickup(c, false);
        }
        self.spawn_zombie = def.zombie_spawns.iter().map(|&c| self.spawn_point(c, 0.0)).collect();
        self.spawn_devil = def.devil_spawns.iter().map(|&c| self.spawn_point(c, 0.0)).collect();
        // player spawns face into the map centre (the original stored per-marker rotations)
        let centre = V3::new(def.w as f64 / 2.0, def.h as f64 / 2.0, 0.0);
        let face = |p: (i32, i32)| dir8_angle(crate::math::dir8(centre.sub(V3::new(p.0 as f64 + 0.5, p.1 as f64 + 0.5, 0.0)).angle()));
        self.spawn_player = def.player_spawns.iter().chain(def.player_start.iter()).map(|&c| self.spawn_point(c, face(c))).collect();
        self.player_start = def.player_start.first().map(|&c| self.spawn_point(c, face(c)));
        self.validate_spawns();
        let start = self.player_start.expect("map has a player start");
        if present[0] {
            self.spawn_player_thing(0, start);
        }
        if !present[1] {
            return;
        }
        let sp = match self.players[0].and_then(|id| self.things.get(id)).map(|t| t.pos) {
            Some(p0) if self.settings.mode == Mode::Coop => self.spawn_valid_close(p0),
            Some(p0) => self.spawn_valid_far(p0),
            None => Some(start),
        };
        if let Some(sp) = sp.or(self.player_start) {
            self.spawn_player_thing(1, sp);
        }
    }

    /// `Spawn_ValidateAll`: drop points without an orthogonal exit.
    fn validate_spawns(&mut self) {
        let map = &self.map;
        let fix = |v: &mut Vec<SpawnPoint>| {
            v.retain_mut(|sp| match map.valid_move_direction(sp.cell.0, sp.cell.1) {
                Some(d) => {
                    let (dx, dy) = crate::math::DIR_DELTA[d as usize];
                    sp.next = (sp.cell.0 + dx, sp.cell.1 + dy);
                    true
                }
                None => false,
            })
        };
        fix(&mut self.spawn_zombie);
        fix(&mut self.spawn_devil);
    }

    /// `InitCleanUp`: difficulty pre-unlocks, Deathmatch weapon emptying.
    fn init_cleanup(&mut self) {
        let (lvl, mult) = if self.settings.mode == Mode::Deathmatch {
            (1, 200)
        } else {
            Difficulty::from_u8(self.settings.difficulty).start()
        };
        let unlocks = self.up.set_difficulty(lvl, mult, self.fps);
        for i in unlocks {
            self.apply_unlock(i, true);
        }
        if self.settings.mode == Mode::Deathmatch {
            for slot in 0..2 {
                self.with_player(slot, reset_weapons);
            }
        }
    }

    pub fn def(&self) -> &MapDef {
        self.def.as_ref().expect("map def")
    }

    // ------------------------------------------------------------------ thing management
    pub fn new_thing(&mut self, pos: V3, angle: f64, gid: Option<u32>, kind: Kind) -> Thing {
        let uid = self.things.alloc_uid();
        Thing {
            uid,
            gid: gid.unwrap_or(uid),
            pos,
            angle,
            radius: None,
            height: 0.0,
            flags: 0,
            affect_flags: 0,
            affectors: Vec::new(),
            mapwho: None,
            deleted: false,
            owner: None,
            alpha: 1.0,
            kind,
        }
    }

    /// `AddThing`: insert, count by class, register in mapwho.
    pub fn add(&mut self, mut t: Thing) -> ThingId {
        let class = t.kind.class() as usize;
        self.counters[class] += 1;
        let cell = t.pos.cell();
        let register = !matches!(t.kind, Kind::Explosion(_));
        if register {
            t.mapwho = Some(cell);
        }
        let id = self.things.insert(t);
        if register {
            self.map.mapwho_add(cell, id);
        }
        id
    }

    /// `MoveThing`: update the mapwho bucket if the cell changed.
    pub fn move_thing(&mut self, id: ThingId, t: &mut Thing) -> bool {
        let cell = t.pos.cell();
        if t.mapwho == Some(cell) {
            return false;
        }
        if let Some(old) = t.mapwho {
            self.map.mapwho_remove(old, id);
        }
        self.map.mapwho_add(cell, id);
        t.mapwho = Some(cell);
        true
    }

    pub fn mapwho_hide(&mut self, id: ThingId, t: &mut Thing) {
        if let Some(old) = t.mapwho.take() {
            self.map.mapwho_remove(old, id);
        }
    }

    /// `Delete`: stop processing; disposed (mapwho removal) at the start of the next tick.
    pub fn delete(&mut self, id: ThingId, t: &mut Thing) {
        if t.deleted {
            return;
        }
        t.deleted = true;
        self.counters[t.kind.class() as usize] -= 1;
        self.delete_list.push(id);
    }

    pub fn count(&self, c: Class) -> i32 {
        self.counters[c as usize]
    }

    pub fn player(&self, slot: usize) -> Option<&Thing> {
        self.players[slot].and_then(|id| self.things.get(id))
    }

    pub fn with_player<R>(&mut self, slot: usize, f: impl FnOnce(&mut PlayerData) -> R) -> Option<R> {
        let id = self.players[slot]?;
        let t = self.things.get_mut(id)?;
        if let Kind::Player(p) = &mut t.kind { Some(f(p)) } else { None }
    }

    // ------------------------------------------------------------------ events
    pub fn ev(&mut self, e: Event) {
        self.events.push(e);
    }
    pub fn sound(&mut self, sfx: Sfx, p: V3) {
        let variant = self.rng.below(3) as u8;
        self.events.push(Event::Sound { sfx, x: p.x as f32, y: p.y as f32, variant });
    }
    /// A recorded sound whose take the client picks: unlike `sound`, no rng draw, so adding one
    /// leaves the simulation unchanged.
    pub fn voice(&mut self, sfx: Sfx, p: V3) {
        self.events.push(Event::Sound { sfx, x: p.x as f32, y: p.y as f32, variant: 0 });
    }
    pub fn message(&mut self, text: impl Into<String>, color: MsgColor) {
        self.events.push(Event::Message { text: text.into(), color });
    }
    pub fn blood(&mut self, p: V3) {
        let jx = self.rng.range(-0.25, 0.25);
        let jy = self.rng.range(-0.25, 0.25);
        let rot = self.rng.below(3) as u8;
        let frame = self.rng.below(4) as u8;
        self.events.push(Event::Decal { kind: DecalKind::Blood, x: (p.x + jx) as f32, y: (p.y + jy) as f32, rot, frame });
    }
    pub fn scorch(&mut self, p: V3) {
        let rot = self.rng.below(3) as u8;
        let frame = self.rng.below(4) as u8;
        self.events.push(Event::Decal { kind: DecalKind::Scorch, x: p.x as f32, y: p.y as f32, rot, frame });
    }

    /// Drain events produced since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    // ------------------------------------------------------------------ main step
    /// One logic tick (`CWorld.Process`). `inputs[slot]`: None keeps the previous input.
    pub fn step(&mut self, inputs: [Option<InputFrame>; 2]) {
        if self.result.is_some() {
            return;
        }
        for (slot, inp) in inputs.iter().enumerate() {
            let inp = *inp;
            self.with_player(slot, |p| {
                let f = inp.unwrap_or_else(|| p.input.repeat());
                if f.has(crate::input::btn::FIRE_PRESSED) {
                    p.fire_pressed = true;
                }
                if f.has(crate::input::btn::FIRE_RELEASED) {
                    p.fire_released = true;
                }
                p.fire_down = f.has(crate::input::btn::FIRE_HELD);
                p.aim = f.aim_angle();
                p.aim_dist = f.aim_distance();
                p.input = f;
            });
        }
        if self.paused {
            return;
        }
        // CThing_Collection.Process: dispose last tick's deletions
        for id in std::mem::take(&mut self.delete_list) {
            if let Some(t) = self.things.remove(id)
                && let Some(c) = t.mapwho {
                    self.map.mapwho_remove(c, id);
                }
        }
        if self.tick.is_multiple_of(64) {
            self.things.compact_order();
        }
        let order: Vec<ThingId> = self.things.order.iter().rev().copied().collect();
        for id in order {
            self.process(id);
        }
        // navigation field from every player's cell (dead players included)
        let seeds: Vec<(i32, i32)> = (0..2).filter_map(|s| self.player(s)).map(|t| t.pos.cell()).collect();
        self.map.nav_update(&seeds, self.tick as i64);
        if self.settings.mode != Mode::Deathmatch {
            self.upgrades_process();
        }
        self.tick += 1;
    }

    fn process(&mut self, id: ThingId) {
        let Some(mut t) = self.things.take(id) else { return };
        if !t.deleted {
            match t.kind.class() {
                Class::Player | Class::Zombie | Class::Devil => self.process_creature(id, &mut t),
                _ => self.process_object(id, &mut t),
            }
        }
        self.things.put(id, t);
    }

    pub fn nav_stale_ticks(&self) -> i64 {
        (NAV_STALE_SECONDS * self.fps) as i64
    }

    // ------------------------------------------------------------------ CUpgrades.Process
    fn upgrades_process(&mut self) {
        let no_creatures = self.count(Class::Zombie) <= 0 && self.count(Class::Devil) <= 0;
        if self.up.quota_done() && no_creatures {
            let l = self.up.level + 1;
            self.up.set_level(l);
            let text = if l > 100 { format!("-+-+-+- LEVEL {l} (FOREVER) -+-+-+-") } else { format!("-+-+-+- LEVEL {l} -+-+-+-") };
            self.message(text, MsgColor::Info);
            self.ev(Event::LevelUp { level: l as u32 });
            self.sound(Sfx::LevelUp, V3::ZERO);
        } else {
            let cap = self.up.row.zombie_count.min(MAX_ZOMBIES);
            if self.up.zombies_alive < cap {
                self.up.spawn_zombie -= 1;
                if self.up.spawn_zombie <= 0 && self.spawn_enemy(false) {
                    self.up.spawn_zombie = self.up.row.zombie_spawn_rate;
                }
            }
            if self.up.devils_alive < self.up.row.devil_count {
                self.up.spawn_devil -= if self.up.row.zombie_count == 0 { 10 } else { 1 };
                if self.up.spawn_devil <= 0 && self.spawn_enemy(true) {
                    self.up.spawn_devil = self.up.row.devil_spawn_rate;
                }
            }
        }
        self.up.decay(self.fps);
    }

    /// `Spawn_Zombie` / `Spawn_Devil` with `Spawn_ValidPosition(_NonStrict)` (CWorld.as:396-516).
    fn spawn_enemy(&mut self, devil: bool) -> bool {
        let list = if devil { &self.spawn_devil } else { &self.spawn_zombie };
        if list.is_empty() {
            return false;
        }
        let mask = if devil { flag::CREATURE } else { flag::NO_SPAWN };
        let n = list.len();
        let start = self.rng.below(n as u32) as usize;
        let mut found = None;
        for k in 0..n {
            let sp = list[(start + k) % n];
            if (self.map.flags(sp.cell.0, sp.cell.1) | self.map.flags(sp.next.0, sp.next.1)) & mask == 0 {
                found = Some(sp);
                break;
            }
        }
        let Some(sp) = found else { return false };
        let speed_up = self.up.row.speed_up;
        if devil {
            self.up.devils_alive += 1;
            self.spawn_creature(true, sp.pos, DEVIL_SPEED * speed_up);
        } else {
            self.up.zombies_alive += 1;
            self.spawn_creature(false, sp.pos, ZOMBIE_SPEED * speed_up);
        }
        true
    }

    // ------------------------------------------------------------------ kills, score
    /// `CWorld.LogKill` (CWorld.as:552-576).
    pub fn log_kill(&mut self, t: &Thing) {
        match &t.kind {
            Kind::Zombie(c) | Kind::Devil(c) => {
                let devil = matches!(t.kind, Kind::Devil(_));
                if devil {
                    self.up.devil_killed();
                } else {
                    self.up.zombie_killed();
                }
                let unlocks = self.up.log_kill(self.fps);
                if devil || self.up.multikill % 5 == 0 {
                    self.create_pickup(t.pos);
                }
                let amount = c.score as u64 * self.up.multiplier as u64;
                self.score += amount;
                self.ev(Event::ScorePopup { x: t.pos.x as f32, y: t.pos.y as f32, amount: amount as u32 });
                for i in unlocks {
                    self.apply_unlock(i, false);
                }
            }
            Kind::Player(p) => {
                self.player_count -= 1;
                let slot = p.slot as usize;
                self.deaths[slot.min(1)] += 1;
                self.ev(Event::PlayerDied { slot: p.slot });
                if self.settings.mode == Mode::Deathmatch {
                    self.create_pickup(t.pos);
                }
            }
            _ => {}
        }
    }

    fn apply_unlock(&mut self, i: usize, silent: bool) {
        if let UpTarget::NewWeapon(w) = UNLOCKS[i].1 {
            for slot in 0..2 {
                let cu = self.up.weapon[w as usize];
                self.with_player(slot, |p| add_weapon(p, w, &cu));
            }
        }
        if !silent {
            self.message(unlock_text(i), MsgColor::Upgrade);
        }
    }

    /// `_CreatePickup` (CWorld.as:577-584).
    pub fn create_pickup(&mut self, p: V3) {
        let c = p.cell();
        if self.map.flags(c.0, c.1) & flag::STATIC_IMPASSABLE != 0 {
            return;
        }
        self.spawn_pickup(c, true);
    }

    /// `PlayerDead` (CWorld.as:585-600), called during the last second of a player's dead state.
    pub fn player_dead(&mut self) {
        if self.result.is_some() {
            return;
        }
        if self.settings.mode == Mode::Deathmatch {
            let lim = self.settings.death_limit_value();
            if self.deaths[0] == lim {
                self.result = Some(GameResult::Winner(1));
            }
            if self.deaths[1] == lim {
                self.result = Some(GameResult::Winner(0));
            }
        } else if self.player_count <= 0 {
            self.result = Some(GameResult::GameOver);
        }
        if self.result.is_some() {
            self.sound(Sfx::GameOver, V3::ZERO);
        }
    }

    // ------------------------------------------------------------------ player spawning
    fn spawn_player_thing(&mut self, slot: u8, sp: SpawnPoint) {
        let mut weapons: Vec<WeaponInst> = (0..NUM_WEAPONS).map(|i| WeaponInst::new(WeaponId::from_index(i), i == 0)).collect();
        for (i, w) in weapons.iter_mut().enumerate() {
            w.apply_upgrades(&self.up.weapon[i]);
            if self.up.weapons_unlocked[i] && i > 0 {
                *w = WeaponInst::new(WeaponId::from_index(i), true);
                w.apply_upgrades(&self.up.weapon[i]);
            }
        }
        let mut c = Creature::new(PLAYER_LIFE, PLAYER_SPEED, PLAYER_MASS);
        c.invincible = PLAYER_SPAWN_INVINCIBLE;
        c.state = St::PlayerControl;
        c.base_state = St::PlayerControl;
        let pd = PlayerData {
            c,
            slot,
            weapons,
            current: 0,
            input: InputFrame::default(),
            aim: sp.angle,
            aim_dist: 4.0,
            fire_pressed: false,
            fire_released: false,
            fire_down: false,
            moving: false,
        };
        let mut t = self.new_thing(sp.pos.cell_centre(), sp.angle, None, Kind::Player(Box::new(pd)));
        t.radius = Some(CREATURE_RADIUS);
        t.height = PLAYER_HEIGHT;
        t.flags = tflag::COLLIDABLE;
        t.affect_flags = PLAYER_AFFECTS;
        t.owner = Some(slot);
        let id = self.add(t);
        self.players[slot as usize] = Some(id);
        self.player_count += 1;
    }

    pub fn other_player_pos(&self, slot: u8) -> Option<V3> {
        let o = 1 - (slot as usize).min(1);
        self.player(o).map(|t| t.pos)
    }

    /// `Spawn_Player_PositionObject`: Close in Co-op, Far otherwise.
    pub fn respawn_point(&mut self, slot: u8) -> Option<SpawnPoint> {
        match self.other_player_pos(slot) {
            Some(p) => {
                if self.settings.mode == Mode::Coop {
                    self.spawn_valid_close(p)
                } else {
                    self.spawn_valid_far(p)
                }
            }
            None => self.player_start,
        }
    }

    fn within_scope(p: V3, q: V3) -> bool {
        (q.x - p.x).abs() <= LEASH_X && (q.y - p.y).abs() <= LEASH_Y
    }

    fn spawn_free(&self, sp: &SpawnPoint) -> bool {
        self.map.flags(sp.cell.0, sp.cell.1) & (flag::NO_SPAWN | flag::PLAYER) == 0
    }

    pub fn spawn_valid_close(&self, p: V3) -> Option<SpawnPoint> {
        let mut best: Option<(f64, SpawnPoint)> = None;
        for sp in &self.spawn_player {
            if !self.spawn_free(sp) || !Self::within_scope(p, sp.pos) {
                continue;
            }
            let d = sp.pos.dist_sqr(p);
            if d >= SPAWN_DIST_MIN_SQR && best.is_none_or(|(b, _)| d < b) {
                best = Some((d, *sp));
            }
        }
        best.map(|b| b.1)
    }

    pub fn spawn_valid_far(&self, p: V3) -> Option<SpawnPoint> {
        let mut best: Option<(f64, SpawnPoint)> = None;
        for sp in &self.spawn_player {
            if !self.spawn_free(sp) || !Self::within_scope(p, sp.pos) {
                continue;
            }
            let d = sp.pos.dist_sqr(p);
            if best.is_none_or(|(b, _)| d >= b) {
                best = Some((d, *sp));
            }
        }
        best.map(|b| b.1)
    }

    // ------------------------------------------------------------------ grenade aim
    /// Power whose open-floor throw distance best matches `dist` (SPEC §2.2), clamped.
    pub fn grenade_power_for(&self, dist: f64) -> f64 {
        let t = &self.grenade_table;
        if dist <= t[0].1 {
            return GRENADE_POWER_MIN;
        }
        for w in t.windows(2) {
            if dist <= w[1].1 {
                let f = (dist - w[0].1) / (w[1].1 - w[0].1).max(1e-9);
                return w[0].0 + f * (w[1].0 - w[0].0);
            }
        }
        GRENADE_POWER_MAX
    }
}

pub const PLAYER_AFFECTS: u16 = affect::BULLET | affect::EXPLOSION | affect::ZOMBIE_ATTACK | affect::PLAYER_LOS | affect::FIREBALL;

/// `AddWeapon`: replace the instance with a fresh one (full, upgraded ammo).
pub fn add_weapon(p: &mut PlayerData, w: WeaponId, cu: &crate::weapons::ClassUpgrades) {
    let mut inst = WeaponInst::new(w, true);
    inst.apply_upgrades(cu);
    p.weapons[w as usize] = inst;
}

/// `ResetWeapons`: empty all non-pistol weapons, select the pistol.
pub fn reset_weapons(p: &mut PlayerData) {
    for w in p.weapons.iter_mut().skip(1) {
        w.empty();
    }
    p.current = 0;
    p.weapons[0].fire_rate_count = 0;
}

/// Simulate the ported grenade physics on an open floor for a range of powers.
fn grenade_distance_table() -> Vec<(f64, f64)> {
    let mut v = Vec::new();
    let steps = 50;
    for i in 0..=steps {
        let power = GRENADE_POWER_MIN + (GRENADE_POWER_MAX - GRENADE_POWER_MIN) * i as f64 / steps as f64;
        let mut z = GRENADE_Z;
        let mut vel = V3::new(power, 0.0, 0.5 * power);
        let mut x = 0.0;
        for _ in 0..GRENADE_LIFE {
            vel.z -= GRENADE_GRAVITY;
            if z + vel.z < 0.0 {
                vel.z = vel.z.abs();
                if vel.z <= GRENADE_GRAVITY {
                    vel.z = 0.0;
                }
                vel = vel.scale(0.5);
                z = 0.0;
            }
            x += vel.x;
            z += vel.z;
        }
        v.push((power, x));
    }
    v
}
