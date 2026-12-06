//! Sound effects. Most `Sfx` are synthesised at startup into a 16-bit mono WAV (noise bursts,
//! pitched blips, thumps); the voices of zombies, devils and players are recordings (`SAMPLES`). All play through
//! macroquad's audio.

use macroquad::audio::{PlaySoundParams, Sound, load_sound_from_bytes, play_sound};
use sim::event::Sfx;
use std::borrow::Cow;
use std::collections::HashMap;

const RATE: u32 = 44100;

struct Synth {
    seed: u32,
}

impl Synth {
    fn noise(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Parameters of one effect: duration, noise mix, start/end pitch, envelope decay, low-pass.
struct Spec {
    dur: f32,
    noise: f32,
    f0: f32,
    f1: f32,
    decay: f32,
    lp: f32,
    square: bool,
    vol: f32,
}

/// The synth recipe of a sound, `None` for the recorded ones (`SAMPLES`).
fn spec(s: Sfx, variant: u8) -> Option<Spec> {
    let v = variant as f32;
    Some(match s {
        // weapons and explosions: `vol` above 1 is fine, a filtered noise burst peaks far below
        // it (`synth_never_clips` checks the headroom); ~8 dB up from the first tuning (railgun
        // ~5 dB), so they hold their own against the recorded voices
        Sfx::Pistol => Spec { dur: 0.12, noise: 0.7, f0: 900.0, f1: 200.0, decay: 30.0, lp: 0.5, square: true, vol: 1.25 },
        Sfx::Uzi => Spec { dur: 0.08, noise: 0.8, f0: 1100.0, f1: 300.0, decay: 45.0, lp: 0.6, square: true, vol: 1.0 },
        Sfx::Shotgun => Spec { dur: 0.3, noise: 0.95, f0: 300.0, f1: 60.0, decay: 12.0, lp: 0.35, square: false, vol: 1.75 },
        Sfx::Railgun => Spec { dur: 0.45, noise: 0.15, f0: 2400.0, f1: 120.0, decay: 7.0, lp: 0.9, square: false, vol: 0.9 },
        Sfx::Rocket => Spec { dur: 0.5, noise: 0.9, f0: 200.0, f1: 500.0, decay: 5.0, lp: 0.25, square: false, vol: 1.25 },
        Sfx::PlaceBarrel => Spec { dur: 0.15, noise: 0.3, f0: 140.0, f1: 90.0, decay: 20.0, lp: 0.3, square: false, vol: 0.6 },
        Sfx::PlaceMine => Spec { dur: 0.1, noise: 0.1, f0: 1500.0, f1: 1500.0, decay: 25.0, lp: 0.9, square: true, vol: 0.35 },
        Sfx::Arm => Spec { dur: 0.25, noise: 0.0, f0: 1800.0, f1: 2600.0, decay: 6.0, lp: 0.9, square: true, vol: 0.3 },
        Sfx::Explosion => Spec { dur: 1.1, noise: 1.0, f0: 80.0, f1: 30.0, decay: 3.5, lp: 0.12 + v * 0.02, square: false, vol: 2.25 },
        Sfx::HitWall => Spec { dur: 0.07, noise: 0.9, f0: 2000.0 + v * 400.0, f1: 800.0, decay: 60.0, lp: 0.7, square: false, vol: 0.25 },
        Sfx::GrenadeBounce => Spec { dur: 0.08, noise: 0.2, f0: 700.0, f1: 500.0, decay: 40.0, lp: 0.6, square: false, vol: 0.3 },
        Sfx::Pickup => Spec { dur: 0.25, noise: 0.0, f0: 600.0, f1: 1400.0, decay: 8.0, lp: 0.9, square: true, vol: 0.35 },
        Sfx::HitFloor => Spec { dur: 0.2, noise: 0.6, f0: 90.0, f1: 40.0, decay: 15.0, lp: 0.2, square: false, vol: 0.5 },
        Sfx::LevelUp => Spec { dur: 0.6, noise: 0.0, f0: 440.0, f1: 880.0, decay: 3.0, lp: 0.9, square: true, vol: 0.35 },
        Sfx::GameOver => Spec { dur: 1.4, noise: 0.1, f0: 300.0, f1: 70.0, decay: 1.8, lp: 0.6, square: true, vol: 0.45 },
        Sfx::Click => Spec { dur: 0.04, noise: 0.3, f0: 1200.0, f1: 1000.0, decay: 80.0, lp: 0.8, square: true, vol: 0.25 },
        Sfx::Empty => Spec { dur: 0.06, noise: 0.0, f0: 300.0, f1: 250.0, decay: 50.0, lp: 0.8, square: true, vol: 0.25 },
        Sfx::ZombieMoan
        | Sfx::ZombieBrains
        | Sfx::ZombieHurt
        | Sfx::ZombieBite
        | Sfx::ZombieDeath
        | Sfx::CreatureHurt
        | Sfx::DevilSpit
        | Sfx::PlayerScream
        | Sfx::PlayerDeath => return None,
    })
}

/// Recorded voices of zombies, devils and players (raw takes → `scripts/process-sounds.sh`), Ogg
/// Vorbis mono, embedded in the binary. Each recording is one variant of its sound.
const SAMPLES: [(Sfx, &[&[u8]]); 9] = [
    (
        Sfx::ZombieMoan,
        &[
            include_bytes!("../assets/sounds/zombie_moan_1.ogg"),
            include_bytes!("../assets/sounds/zombie_moan_2.ogg"),
            include_bytes!("../assets/sounds/zombie_moan_3.ogg"),
        ],
    ),
    (
        Sfx::ZombieBrains,
        &[include_bytes!("../assets/sounds/zombie_brains_1.ogg"), include_bytes!("../assets/sounds/zombie_brains_2.ogg")],
    ),
    (
        Sfx::ZombieHurt,
        &[include_bytes!("../assets/sounds/zombie_scream_1.ogg"), include_bytes!("../assets/sounds/zombie_scream_2.ogg")],
    ),
    (
        Sfx::ZombieBite,
        &[
            include_bytes!("../assets/sounds/zombie_bite_1.ogg"),
            include_bytes!("../assets/sounds/zombie_bite_2.ogg"),
            include_bytes!("../assets/sounds/zombie_bite_3.ogg"),
        ],
    ),
    (
        Sfx::ZombieDeath,
        &[
            include_bytes!("../assets/sounds/zombie_death_1.ogg"),
            include_bytes!("../assets/sounds/zombie_death_2.ogg"),
            include_bytes!("../assets/sounds/zombie_death_3.ogg"),
            include_bytes!("../assets/sounds/zombie_death_4.ogg"),
        ],
    ),
    (
        Sfx::CreatureHurt,
        &[
            include_bytes!("../assets/sounds/devil_hurt_1.ogg"),
            include_bytes!("../assets/sounds/devil_hurt_2.ogg"),
            include_bytes!("../assets/sounds/devil_hurt_3.ogg"),
            include_bytes!("../assets/sounds/devil_hurt_4.ogg"),
        ],
    ),
    (
        Sfx::DevilSpit,
        &[
            include_bytes!("../assets/sounds/devil_spit_1.ogg"),
            include_bytes!("../assets/sounds/devil_spit_2.ogg"),
            include_bytes!("../assets/sounds/devil_spit_3.ogg"),
        ],
    ),
    (
        Sfx::PlayerScream,
        &[
            include_bytes!("../assets/sounds/player_hurt_1.ogg"),
            include_bytes!("../assets/sounds/player_hurt_2.ogg"),
            include_bytes!("../assets/sounds/player_hurt_3.ogg"),
            include_bytes!("../assets/sounds/player_hurt_4.ogg"),
        ],
    ),
    (
        Sfx::PlayerDeath,
        &[
            include_bytes!("../assets/sounds/player_death_1.ogg"),
            include_bytes!("../assets/sounds/player_death_2.ogg"),
            include_bytes!("../assets/sounds/player_death_3.ogg"),
            include_bytes!("../assets/sounds/player_death_4.ogg"),
        ],
    ),
];

fn samples(s: Sfx) -> Option<&'static [&'static [u8]]> {
    SAMPLES.iter().find(|(x, _)| *x == s).map(|(_, v)| *v)
}

/// Number of variants of a sound: one per recording, 3 for the synthesised ones.
fn variants(s: Sfx) -> u8 {
    samples(s).map_or(3, |v| v.len() as u8)
}

/// All recordings together, against the synthesised effects (≈ −3 dB). Turning a recording down
/// costs nothing: the gain is applied in floating point when it plays.
const VOICES: f32 = 0.7;

/// Volume of a recording relative to the others (the takes are normalised to the same loudness by
/// the script); `VOICES` sets them all against the synthesised effects.
fn sample_gain(s: Sfx) -> f32 {
    match s {
        Sfx::ZombieHurt | Sfx::ZombieDeath | Sfx::CreatureHurt => 0.5,
        Sfx::DevilSpit => 0.6,
        Sfx::PlayerScream => 0.6,
        Sfx::ZombieBite => 0.8,
        Sfx::PlayerDeath => 0.9,
        _ => 1.0,
    }
}

/// At most this many of one recorded sound at once, so a crowd under fire, an explosion killing
/// ten zombies or a zombie chewing on a player does not stack into noise. The ambience limits its
/// moans itself (`ambience.rs`).
fn max_overlap(s: Sfx) -> usize {
    match s {
        Sfx::ZombieHurt | Sfx::ZombieDeath | Sfx::CreatureHurt | Sfx::DevilSpit => 2,
        Sfx::ZombieBite | Sfx::PlayerScream => 1,
        Sfx::PlayerDeath => 2,
        _ => usize::MAX,
    }
}

/// Playing length of an Ogg Vorbis file in seconds: the last page's granule position (samples)
/// divided by the sample rate from the identification header.
fn ogg_secs(bytes: &[u8]) -> f64 {
    let last = bytes.windows(4).rposition(|w| w == b"OggS").unwrap_or(0);
    let granule = u64::from_le_bytes(bytes[last + 6..last + 14].try_into().unwrap());
    // first page: 27-byte header + segment table, then the packet "\x01vorbis", version, channels, rate
    let rate_at = 27 + bytes[26] as usize + 12;
    let rate = u32::from_le_bytes(bytes[rate_at..rate_at + 4].try_into().unwrap());
    granule as f64 / rate.max(1) as f64
}

/// A random variant out of `n`, never `last` again (when there is a choice). `r` is any random
/// number.
fn pick_variant(n: u8, last: Option<u8>, r: u32) -> u8 {
    match last {
        Some(l) if n > 1 => (l + 1 + (r % (n as u32 - 1)) as u8) % n,
        _ => (r % n.max(1) as u32) as u8,
    }
}

/// End times of the recorded sounds still playing, per sound.
#[derive(Default)]
struct Voices(HashMap<Sfx, Vec<f64>>);

impl Voices {
    /// Starts a sound of `secs` at `now` unless `max` of it are already playing.
    fn start(&mut self, s: Sfx, now: f64, secs: f64, max: usize) -> bool {
        let v = self.0.entry(s).or_default();
        v.retain(|&end| end > now);
        if v.len() >= max {
            return false;
        }
        v.push(now + secs);
        true
    }
}

fn render(sp: &Spec, seed: u32) -> Vec<u8> {
    let n = (sp.dur * RATE as f32) as usize;
    let mut s = Synth { seed: seed | 1 };
    let mut phase = 0.0f32;
    let mut lp = 0.0f32;
    // Specs are tuned at 22050 Hz; adjust the 1-pole filter coefficient for `RATE`.
    let lp_k = 1.0 - (1.0 - sp.lp).powf(22050.0 / RATE as f32);
    let mut pcm = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let k = t / sp.dur;
        let f = sp.f0 + (sp.f1 - sp.f0) * k;
        phase += f / RATE as f32;
        let tone = if sp.square { if phase.fract() < 0.5 { 1.0 } else { -1.0 } } else { (phase * std::f32::consts::TAU).sin() };
        let raw = tone * (1.0 - sp.noise) + s.noise() * sp.noise;
        lp += (raw - lp) * lp_k;
        let env = (-sp.decay * t).exp() * (1.0 - (-(t * 400.0)).exp());
        pcm.push((lp * env * sp.vol * 32000.0).clamp(-32767.0, 32767.0) as i16);
    }
    wav(&pcm)
}

fn wav(pcm: &[i16]) -> Vec<u8> {
    let data_len = (pcm.len() * 2) as u32;
    let mut v = Vec::with_capacity(44 + data_len as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&RATE.to_le_bytes());
    v.extend_from_slice(&(RATE * 2).to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

pub const ALL_SFX: [Sfx; 26] = [
    Sfx::Pistol,
    Sfx::Uzi,
    Sfx::Shotgun,
    Sfx::Railgun,
    Sfx::Rocket,
    Sfx::PlaceBarrel,
    Sfx::PlaceMine,
    Sfx::Arm,
    Sfx::Explosion,
    Sfx::HitWall,
    Sfx::GrenadeBounce,
    Sfx::Pickup,
    Sfx::CreatureHurt,
    Sfx::HitFloor,
    Sfx::PlayerScream,
    Sfx::ZombieMoan,
    Sfx::LevelUp,
    Sfx::GameOver,
    Sfx::Click,
    Sfx::Empty,
    Sfx::ZombieHurt,
    Sfx::ZombieBite,
    Sfx::ZombieBrains,
    Sfx::ZombieDeath,
    Sfx::PlayerDeath,
    Sfx::DevilSpit,
];

pub struct Audio {
    sounds: HashMap<(Sfx, u8), Sound>,
    /// Playing length of each recorded variant, for `voices`.
    lengths: HashMap<(Sfx, u8), f64>,
    voices: Voices,
    /// The variant of each recorded sound played last, so it does not repeat right away.
    last: HashMap<Sfx, u8>,
    pub enabled: bool,
    played_this_frame: u32,
}

impl Audio {
    pub async fn load() -> Audio {
        let mut wavs: Vec<(Sfx, u8, Cow<'static, [u8]>)> = Vec::with_capacity(ALL_SFX.len() * 3);
        let mut lengths = HashMap::new();
        for (i, &s) in ALL_SFX.iter().enumerate() {
            for v in 0..variants(s) {
                let bytes = match spec(s, v) {
                    Some(sp) => Cow::Owned(render(&sp, 0x9E37_79B9u32.wrapping_mul(i as u32 * 3 + v as u32 + 1))),
                    None => {
                        let ogg = samples(s).expect("a sound without a spec is recorded")[v as usize];
                        lengths.insert((s, v), ogg_secs(ogg));
                        Cow::Borrowed(ogg)
                    }
                };
                wavs.push((s, v, bytes));
            }
        }
        // Poll all decode futures concurrently so wasm32 finishes in a couple of frames
        // instead of 60 sequential frames, with a cap so decode failure never hangs startup.
        let mut pending: Vec<_> = wavs
            .iter()
            .map(|(s, v, bytes)| (*s, *v, Box::pin(load_sound_from_bytes(bytes))))
            .collect();
        let mut sounds = HashMap::with_capacity(pending.len());
        let mut frames = 0u32;
        std::future::poll_fn(|cx| {
            let mut i = 0;
            while i < pending.len() {
                match pending[i].2.as_mut().poll(cx) {
                    std::task::Poll::Ready(res) => {
                        let (s, v, _) = pending.swap_remove(i);
                        if let Ok(snd) = res {
                            sounds.insert((s, v), snd);
                        }
                    }
                    std::task::Poll::Pending => i += 1,
                }
            }
            if pending.is_empty() || frames >= 120 {
                std::task::Poll::Ready(())
            } else {
                frames += 1;
                std::task::Poll::Pending
            }
        })
        .await;
        Audio { sounds, lengths, voices: Voices::default(), last: HashMap::new(), enabled: true, played_this_frame: 0 }
    }

    pub fn begin_frame(&mut self) {
        self.played_this_frame = 0;
    }

    pub fn play(&mut self, s: Sfx, variant: u8, volume: f32) {
        if !self.enabled || self.played_this_frame > 12 {
            return;
        }
        let (variant, volume) = if samples(s).is_some() {
            // recordings: the client picks the take (the sim's variant is ignored)
            let v = pick_variant(variants(s), self.last.get(&s).copied(), macroquad::rand::rand());
            let secs = self.lengths.get(&(s, v)).copied().unwrap_or(1.0);
            if !self.voices.start(s, macroquad::time::get_time(), secs, max_overlap(s)) {
                return;
            }
            self.last.insert(s, v);
            (v, volume * sample_gain(s) * VOICES)
        } else {
            (variant % 3, volume)
        };
        if let Some(snd) = self.sounds.get(&(s, variant)) {
            self.played_this_frame += 1;
            play_sound(snd, PlaySoundParams { looped: false, volume });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sfx_render_valid_non_silent_wav() {
        for (i, &s) in ALL_SFX.iter().enumerate() {
            for v in 0..3u8 {
                let Some(sp) = spec(s, v) else { continue };
                let bytes = render(&sp, 0x9E37_79B9u32.wrapping_mul(i as u32 * 3 + v as u32 + 1));
                assert!(bytes.len() > 44);
                assert_eq!(&bytes[0..4], b"RIFF");
                assert_eq!(&bytes[8..16], b"WAVEfmt ");
                assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), RATE);
                let data_len = u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize;
                assert_eq!(bytes.len(), 44 + data_len);
                let peak = bytes[44..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| i16::from_le_bytes(c).unsigned_abs())
                    .max()
                    .unwrap_or(0);
                assert!(peak > 500, "{s:?} v{v} peak too quiet: {peak}");
            }
        }
    }

    #[test]
    fn every_sfx_is_either_synthesised_or_recorded() {
        for &s in &ALL_SFX {
            assert!(spec(s, 0).is_some() != samples(s).is_some(), "{s:?}");
        }
    }

    #[test]
    fn recordings_are_ogg_and_short() {
        for (s, takes) in SAMPLES {
            for (i, ogg) in takes.iter().enumerate() {
                assert_eq!(&ogg[0..4], b"OggS", "{s:?} {i}");
                let secs = ogg_secs(ogg);
                assert!((0.2..3.0).contains(&secs), "{s:?} {i}: {secs:.2} s");
            }
        }
    }

    #[test]
    fn ambience_voices_are_no_longer_than_moan_secs() {
        for s in [Sfx::ZombieMoan, Sfx::ZombieBrains] {
            for ogg in samples(s).unwrap() {
                assert!(ogg_secs(ogg) <= crate::ambience::MOAN_SECS, "{s:?}: {:.2} s", ogg_secs(ogg));
            }
        }
    }

    #[test]
    fn variants_do_not_repeat_right_away() {
        for r in 0..100 {
            assert_ne!(pick_variant(3, Some(1), r), 1);
            assert_ne!(pick_variant(2, Some(0), r), 0);
            assert!(pick_variant(3, None, r) < 3);
            assert_eq!(pick_variant(1, Some(0), r), 0);
        }
    }

    #[test]
    fn voices_cap_overlap_and_free_up_when_done() {
        let mut v = Voices::default();
        assert!(v.start(Sfx::ZombieBite, 0.0, 1.0, 1));
        assert!(!v.start(Sfx::ZombieBite, 0.5, 1.0, 1));
        assert!(v.start(Sfx::ZombieHurt, 0.5, 1.0, 1), "other sounds are counted apart");
        assert!(v.start(Sfx::ZombieBite, 1.0, 1.0, 1));
    }

    #[test]
    fn synth_never_clips() {
        for (i, &s) in ALL_SFX.iter().enumerate() {
            for v in 0..3u8 {
                let Some(sp) = spec(s, v) else { continue };
                let bytes = render(&sp, 0x9E37_79B9u32.wrapping_mul(i as u32 * 3 + v as u32 + 1));
                let peak = bytes[44..].as_chunks::<2>().0.iter().map(|&c| i16::from_le_bytes(c).unsigned_abs()).max().unwrap_or(0);
                // ≈ −1 dBFS: keeps the wave from hitting the clamp in `render`
                assert!(peak < 29000, "{s:?} v{v} clips: peak {peak}");
            }
        }
    }
}
