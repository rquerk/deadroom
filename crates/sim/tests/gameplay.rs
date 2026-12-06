//! Integration tests for core mechanics (SPEC §7).

use sim::input::{InputFrame, btn};
use sim::map::MapDef;
use sim::math::{V3, angle_to_u16};
use sim::thing::{Class, Kind};
use sim::{Mode, Settings, World, maps};

fn world(map: &str, mode: Mode) -> World {
    let def = MapDef::parse(map).unwrap();
    World::new(Settings { mode, devils: false, ..Default::default() }, &def, 1)
}

fn hash(w: &World) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for (_, t) in w.things.iter() {
        for v in [t.uid as u64, t.pos.x.to_bits(), t.pos.y.to_bits(), t.pos.z.to_bits(), t.angle.to_bits()] {
            h = (h ^ v).wrapping_mul(1099511628211);
        }
    }
    h ^ w.score ^ (w.up.multiplier as u64) << 32
}

#[test]
fn every_map_runs() {
    for i in 0..maps::count() {
        for mode in [Mode::Single, Mode::Coop, Mode::Deathmatch] {
            let mut w = World::new(Settings { mode, ..Default::default() }, &maps::load(i), 3);
            assert!(w.player(0).is_some(), "map {i} {mode:?} player 0");
            if mode != Mode::Single {
                assert!(w.player(1).is_some(), "map {i} {mode:?} player 1");
            }
            for _ in 0..1500 {
                w.step([None, None]);
            }
        }
    }
}

#[test]
fn replay_is_deterministic() {
    let run = || {
        let mut w = World::new(Settings { mode: Mode::Coop, difficulty: 2, ..Default::default() }, &maps::load(2), 77);
        for t in 0..5000u32 {
            let aim = angle_to_u16(t as f64 * 0.05);
            let f = InputFrame { seq: t, buttons: if t % 40 < 20 { btn::FIRE_HELD | btn::FIRE_PRESSED | btn::RIGHT } else { btn::LEFT | btn::FIRE_RELEASED }, aim, aim_dist: 1024, ..Default::default() };
            w.step([Some(f), Some(f)]);
        }
        hash(&w)
    };
    assert_eq!(run(), run());
}

const ARENA: &str = "name = t\n---\n######################\n#....................#\n#....................#\n#....................#\n#....................#\n#.1..................#\n#....................#\n#....................#\n######################\n";

#[test]
fn barrel_chain_reaction() {
    let mut w = world(ARENA, Mode::Single);
    w.up.row.zombie_count = 0; // no waves
    w.up.row.zombie_total = 0;
    for x in [6, 8, 10, 12] {
        w.spawn_barrel(V3::new(x as f64 + 0.5, 3.5, 0.0), 100.0, None);
    }
    let lonely = w.spawn_barrel(V3::new(19.5, 3.5, 0.0), 100.0, None);
    w.spawn_explosion(V3::new(6.5, 3.5, 0.0), 100.0, 0, false, None, 0);
    for _ in 0..20 {
        w.step([None, None]);
    }
    assert_eq!(w.count(Class::Barrel), 1, "chain of 4 barrels 2 cells apart all detonate");
    assert!(w.things.get(lonely).is_some(), "barrel 7 cells away survives");
}

#[test]
fn explosion_falloff_and_owner_hit() {
    use sim::thing::{Affect, affect};
    let a = Affect { kind: affect::EXPLOSION, damage: 100.0, from: V3::ZERO, radius: 2.0, gid: 0 };
    assert_eq!(a.damage_at(V3::new(0.9, 0.0, 0.0)), 100.0);
    assert_eq!(a.damage_at(V3::new(1.4, 0.0, 0.0)), 75.0);
    assert_eq!(a.damage_at(V3::new(1.9, 0.0, 0.0)), 50.0);
    assert_eq!(a.damage_at(V3::new(2.1, 0.0, 0.0)), 0.0);
    assert_eq!(sim::consts::explosion_radius(250.0), 2.75);
}

#[test]
fn zombie_paths_around_wall_to_player() {
    let map = "name = maze\n---\n##########\n#........#\n#.######.#\n#.#....#.#\n#.#.1..#.#\n#.#....#.#\n#.###.##.#\n#........#\n####Z#####\n";
    let mut w = world(map, Mode::Single);
    let p = w.player(0).unwrap().pos;
    let z = w.spawn_creature(false, V3::new(4.5, 8.5, 0.0), 0.1);
    let mut best = f64::MAX;
    for _ in 0..2000 {
        w.step([None, None]);
        if let Some(t) = w.things.get(z) {
            best = best.min(t.pos.dist2d(p));
        }
    }
    assert!(best < 1.6, "zombie reached the player through the gap, closest {best}");
}

#[test]
fn player_moves_and_collides_with_walls() {
    let mut w = world(ARENA, Mode::Single);
    let start = w.player(0).unwrap().pos;
    for s in 0..30 {
        w.step([Some(InputFrame { seq: s, buttons: btn::LEFT | btn::UP, ..Default::default() }), None]);
    }
    let p = w.player(0).unwrap().pos;
    assert!(p.x < start.x && p.y < start.y);
    assert!(p.x >= 1.0 + 0.38 - 1e-9 && p.y >= 1.0 + 0.38 - 1e-9, "stopped by the border wall: {p:?}");
}

#[test]
fn pistol_kills_zombie_and_scores_with_multiplier() {
    let mut w = world(ARENA, Mode::Single);
    w.up.row.zombie_count = 1;
    w.up.row.zombie_total = 1;
    w.up.zombies_alive = 1;
    let p = w.player(0).unwrap().pos;
    let z = w.spawn_creature(false, V3::new(p.x + 5.0, p.y, 0.0), 0.0001);
    if let Some(Kind::Zombie(c)) = w.things.get_mut(z).map(|t| &mut t.kind) {
        c.state = sim::thing::St::Sleep;
        c.state_count = 1e9;
    }
    w.things.get_mut(z).unwrap().affect_flags = sim::thing::affect::BULLET | sim::thing::affect::EXPLOSION;
    w.things.get_mut(z).unwrap().flags |= 1;
    for s in 0..200u32 {
        let pressed = if s % 10 == 0 { btn::FIRE_PRESSED | btn::FIRE_HELD } else { 0 };
        w.step([Some(InputFrame { seq: s, buttons: pressed, aim: 0, aim_dist: 1280, ..Default::default() }), None]);
    }
    assert_eq!(w.score, 200, "one zombie: 100 × multiplier 2");
    assert_eq!(w.up.multiplier, 1, "multiplier decayed back after ~3 s");
}

#[test]
fn deathmatch_unlocks_all_but_empties() {
    let w = World::new(Settings { mode: Mode::Deathmatch, ..Default::default() }, &maps::load(0), 5);
    let Some(Kind::Player(p)) = w.player(0).map(|t| &t.kind) else { panic!() };
    assert!(p.weapons.iter().all(|wi| wi.active));
    assert!(p.weapons.iter().skip(1).all(|wi| wi.ammo == 0));
    assert_eq!(w.up.multiplier, 200);
}

#[test]
fn coop_can_start_alone_and_partner_drops_in() {
    let mut w = World::new_with(Settings { mode: Mode::Coop, ..Default::default() }, &maps::load(1), 9, [true, false]);
    assert!(w.player(1).is_none());
    for _ in 0..50 {
        w.step([None, None]);
    }
    assert!(w.add_player(1));
    let (a, b) = (w.player(0).unwrap().pos, w.player(1).unwrap().pos);
    assert!((a.x - b.x).abs() <= 19.0 && (a.y - b.y).abs() <= 13.0, "dropped in within scope");
    assert_eq!(w.player_count, 2);
}

#[test]
fn coop_players_roam_freely_without_leash() {
    // 62×42 open room: far more than the original 19×13 Co-op leash in both directions
    let mut rows = vec!["#".repeat(62)];
    for y in 1..41 {
        let mut r = format!("#{}#", ".".repeat(60));
        if y == 20 {
            r.replace_range(31..32, "1");
        }
        rows.push(r);
    }
    rows.push("#".repeat(62));
    let map = format!("name = t\n---\n{}\n", rows.join("\n"));
    let mut w = world(&map, Mode::Coop);
    w.up.row.zombie_count = 0; // no waves
    w.up.row.zombie_total = 0;
    for s in 0..1500 {
        let f = |buttons| Some(InputFrame { seq: s, buttons, ..Default::default() });
        w.step([f(btn::RIGHT | btn::DOWN), f(btn::LEFT | btn::UP)]);
    }
    let (a, b) = (w.player(0).unwrap().pos, w.player(1).unwrap().pos);
    assert!((a.x - b.x).abs() > 19.0, "players separate beyond 19 cells horizontally: {a:?} {b:?}");
    assert!((a.y - b.y).abs() > 13.0, "players separate beyond 13 cells vertically: {a:?} {b:?}");
}

#[test]
fn grenade_aim_distance_covers_a_drop_inside_the_blast_up_to_a_long_throw() {
    let w = World::new(Settings::default(), &maps::load(0), 1);
    let blast = sim::consts::explosion_radius(150.0);
    assert_eq!(w.grenade_power_for(0.0), sim::consts::GRENADE_POWER_MIN);
    assert!(w.grenade_power_for(1.1) < 0.12, "a drop ~1 cell ahead (blast radius {blast})");
    assert!((w.grenade_power_for(8.4) - 0.5).abs() < 0.02);
    assert_eq!(w.grenade_power_for(99.0), sim::consts::GRENADE_POWER_MAX);
}
