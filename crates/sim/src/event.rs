//! Presentation events emitted by the simulation (sounds, decals, HUD messages, effects).
//! They carry no gameplay state; the client renders them and the server forwards them.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Sfx {
    Pistol,
    Uzi,
    Shotgun,
    Railgun,
    Rocket,
    PlaceBarrel,
    PlaceMine,
    Arm,
    Explosion,
    HitWall,
    GrenadeBounce,
    Pickup,
    /// A devil is hit or dies (zombies have `ZombieHurt`/`ZombieDeath`).
    CreatureHurt,
    HitFloor,
    /// A player is hit (dying: `PlayerDeath`).
    PlayerScream,
    ZombieMoan,
    LevelUp,
    GameOver,
    Click,
    Empty,
    // new variants go last so the wire numbers of the ones above stay the same
    /// A zombie is hit (dying: `ZombieDeath`).
    ZombieHurt,
    /// A zombie hits a player.
    ZombieBite,
    /// Ambience only (played by the client, never emitted by the sim).
    ZombieBrains,
    ZombieDeath,
    PlayerDeath,
    /// A devil spits a fireball.
    DevilSpit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum MsgColor {
    Info,
    Upgrade,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum DecalKind {
    Blood,
    Scorch,
}

/// Positions are in cells (x, y, z as f32 to keep the wire small).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Sound { sfx: Sfx, x: f32, y: f32, variant: u8 },
    Decal { kind: DecalKind, x: f32, y: f32, rot: u8, frame: u8 },
    Explosion { x: f32, y: f32, radius: f32 },
    Tracer { x1: f32, y1: f32, z1: f32, x2: f32, y2: f32, rail: bool, slot: u8 },
    Muzzle { x: f32, y: f32, z: f32, angle: f32, slot: u8 },
    BulletHit { x: f32, y: f32 },
    Smoke { x: f32, y: f32, z: f32 },
    Message { text: String, color: MsgColor },
    ScorePopup { x: f32, y: f32, amount: u32 },
    LevelUp { level: u32 },
    Shake { amount: f32 },
    Flash,
    PlayerDied { slot: u8 },
}

pub const NO_SLOT: u8 = 255;
