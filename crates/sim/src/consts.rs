//! Gameplay constants with their original sources (paths relative to decompiled/classes/).
//! Values marked REMAKE are design choices of this remake (the original kept them in art data
//! or wall-clock timers).

/// Logic ticks per second at Normal speed (`CMain.mFPS = 25 * speed`, CMain.as:140-149).
pub const BASE_FPS: f64 = 25.0;

// ---- player (CThing_Creature_Player.as:118-134, CThing_Creature.as:26)
pub const PLAYER_LIFE: f64 = 200.0;
pub const PLAYER_SPEED: f64 = 0.16;
pub const PLAYER_MASS: f64 = 2.0;
pub const PLAYER_HEIGHT: f64 = 1.5;
pub const CREATURE_RADIUS: f64 = 0.45;
/// Wall-collision square is 0.85 × radius (CMap_Collide.as:31-52).
pub const PLAYER_WALL_RADIUS_FACTOR: f64 = 0.85;
pub const PLAYER_SPAWN_INVINCIBLE: i32 = 200;
pub const PLAYER_RESPAWN_INVINCIBLE_COOP: i32 = 125;
pub const PLAYER_RESPAWN_INVINCIBLE_DM: i32 = 25;
pub const PLAYER_RESPAWN_WAIT: f64 = 25.0;
/// Regen: maxLife / (mFPS * 30) per tick.
pub const PLAYER_REGEN_SECONDS: f64 = 30.0;
/// Respawn scope around the partner (CWorld.as:488-496). The original also used it as a Co-op
/// movement leash (KeepDistance, Player.as:228-258); the remake drops that leash (players roam freely).
pub const LEASH_X: f64 = 19.0;
pub const LEASH_Y: f64 = 13.0;
pub const SPAWN_DIST_MIN_SQR: f64 = 4.0;

// ---- zombie (CThing_Creature_Zombie.as:40-46)
pub const ZOMBIE_LIFE: f64 = 100.0;
pub const ZOMBIE_SPEED: f64 = 0.02;
pub const ZOMBIE_MASS: f64 = 1.0;
pub const ZOMBIE_DAMAGE: f64 = 50.0;
pub const ZOMBIE_SCORE: u32 = 100;
pub const ZOMBIE_ATTACK_SLEEP: f64 = 10.0;

// ---- devil (CThing_Creature_Devil.as:45-58)
pub const DEVIL_LIFE: f64 = 1000.0;
pub const DEVIL_SPEED: f64 = 0.04;
pub const DEVIL_RADIUS: f64 = 0.42;
pub const DEVIL_MASS: f64 = 5.0;
pub const DEVIL_HEIGHT: f64 = 1.8;
pub const DEVIL_RANGE: f64 = 5.0;
pub const DEVIL_DAMAGE: f64 = 50.0;
pub const DEVIL_SCORE: u32 = 1000;
pub const DEVIL_FIRE_RATE_INIT: i32 = 5;
pub const DEVIL_REMOVE_OBJECT_DAMAGE: f64 = 100000.0;
/// Fireball (CThing_Shot_FireBall.as:8-61).
pub const FIREBALL_SPEED: f64 = 0.15;
pub const FIREBALL_ACCEL: f64 = 1.02;
pub const FIREBALL_RADIUS: f64 = 0.25;
pub const FIREBALL_BREAKER_RADIUS: f64 = 1.0;
pub const FIREBALL_BREAKER_DAMAGE: f64 = 10000.0;
pub const FIREBALL_LOS_RADIUS: f64 = 0.1;
/// REMAKE: fireball spawn height (original: hand positions in art data; fallback z 0.84).
pub const FIREBALL_Z: f64 = 0.84;

// ---- objects (Thing/Object/*.as)
pub const OBJECT_RADIUS: f64 = 0.42;
pub const OBJECT_HEIGHT: f64 = 1.0;
pub const WALL_LIFE: f64 = 1000.0;
pub const MAP_BARREL_DAMAGE: f64 = 100.0;
pub const PICKUP_DROP_LIFE_S: f64 = 10.0;
pub const PICKUP_RESPAWN_S: f64 = 30.0;
pub const PICKUP_RESPAWN_DM_S: f64 = 10.0;

// ---- shots (Thing/Shot/*.as)
pub const BULLET_RADIUS: f64 = 0.04;
pub const BULLET_LIFE: i32 = 2;
pub const ROCKET_SPEED: f64 = 0.5;
pub const ROCKET_ACCEL: f64 = 1.1;
pub const ROCKET_RADIUS: f64 = 0.25;
pub const GRENADE_LIFE: i32 = 60;
pub const GRENADE_Z: f64 = 40.0 / 32.0;
pub const GRENADE_GRAVITY: f64 = 0.06;
pub const GRENADE_RADIUS: f64 = 0.1;
/// REMAKE: the original's minimum is 0.25 (≈ 3.3 cells, outside the 2.25-cell blast); 0.1 (≈ 1.1 cells)
/// lets a grenade be dropped just ahead, inside its own blast radius.
pub const GRENADE_POWER_MIN: f64 = 0.1;
pub const GRENADE_POWER_MAX: f64 = 0.75;
pub const CLUSTER_LIFE_MIN: i32 = 16;
pub const CLUSTER_LIFE_RAND: u32 = 8;

// ---- explosions (CThing_Effect_Explosion.as)
pub fn explosion_radius(damage: f64) -> f64 {
    2.0 + (damage - 100.0).max(0.0) * 0.005
}
pub const EXPLOSION_SHAKE: f64 = 30.0;
/// REMAKE: explosion thing lingers this many ticks after detonating (animation; affects mChildCount).
pub const EXPLOSION_LINGER: i32 = 8;

// ---- navigation (CMap_Cell.as:847-1064)
pub const NAV_RINGS_PER_TICK: usize = 5;
pub const NAV_FULL_SCAN_MAX: u32 = 5;
/// 2000 ms staleness, expressed in ticks at the current tick rate.
pub const NAV_STALE_SECONDS: f64 = 2.0;
pub const LINE_STEP: f64 = 1.0;

// ---- REMAKE: muzzle / aim (SPEC §2.2)
pub const MUZZLE_FORWARD: f64 = 0.55;
pub const MUZZLE_SIDE: f64 = 0.12;
pub const MUZZLE_Z: f64 = 0.75;
pub const AIM_PLANE_Z: f64 = 0.75;
/// Oblique projection factor: screen y = 32 * (y - z * PROJ_K) (P = -sin 45°).
pub const PROJ_K: f64 = core::f64::consts::FRAC_1_SQRT_2;
pub const CELL_PX: f64 = 32.0;

// ---- modes
pub const DM_DEATH_LIMITS: [u32; 4] = [5, 10, 20, 50];
pub const MAX_ZOMBIES: i32 = 60;
