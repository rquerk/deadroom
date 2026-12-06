//! Zombie ambience: moans from the zombies on screen, played like a group instead of a metronome.
//!
//! The original (CWorld.ProcessAmbience) starts a moan on a fixed timer picked from the zombie
//! count; at 9+ zombies that is every 0.2 s and the moans stack into a buzz (issue #3). Here the
//! gaps are random, a few moans may overlap, and each moan gets a random volume (audio.rs picks
//! the recording). Now and then a zombie says "brains" instead. More zombies on screen means
//! shorter gaps and more overlap, up to `MAX_VOICES` at once.

/// Length of the longest moan or "brains" recording (audio.rs, a test checks it); a voice counts
/// as busy for this long.
pub const MOAN_SECS: f64 = 2.4;
/// Share of the voices that say "brains" instead of moaning.
const BRAINS_CHANCE: f64 = 1.0 / 6.0;
/// Never more moans at once than this, however many zombies there are (the original's 3 channels).
pub const MAX_VOICES: usize = 3;
/// Average gap between moan starts for a single zombie.
const LONE_GAP_SECS: f64 = 6.0;
/// The average gap never gets shorter than this, however big the crowd.
const MIN_GAP_SECS: f64 = 0.7;

/// One moan to play.
#[derive(Debug, PartialEq)]
pub struct Moan {
    /// "Brains" (`Sfx::ZombieBrains`) instead of a moan (`Sfx::ZombieMoan`).
    pub brains: bool,
    pub volume: f32,
}

#[derive(Default)]
pub struct Ambience {
    /// Seconds until the next moan may start.
    wait: f64,
    /// Remaining playing time of each moan that is still sounding.
    voices: Vec<f64>,
}

impl Ambience {
    /// Advances by `dt` seconds with `n` zombies on screen and returns a moan to start, if any.
    /// `rand(lo, hi)` must return a uniformly random value in `[lo, hi)`.
    pub fn update(&mut self, dt: f64, n: usize, mut rand: impl FnMut(f64, f64) -> f64) -> Option<Moan> {
        for v in &mut self.voices {
            *v -= dt;
        }
        self.voices.retain(|&v| v > 0.0);
        if n == 0 {
            // when zombies show up, the first moan comes after a short random pause
            self.wait = rand(0.3, 1.5);
            return None;
        }
        self.wait -= dt;
        if self.wait > 0.0 {
            return None;
        }
        if self.voices.len() >= max_voices(n) {
            // all voices busy: try again a moment after one of them ends
            self.wait = rand(0.1, 0.4);
            return None;
        }
        let mean = mean_gap(n);
        self.wait = rand(0.4 * mean, 1.6 * mean);
        self.voices.push(MOAN_SECS);
        Some(Moan { brains: rand(0.0, 1.0) < BRAINS_CHANCE, volume: rand(0.3, 0.5) as f32 })
    }
}

/// How many moans may overlap: 1 for one or two zombies, 2 for 3-5, `MAX_VOICES` for a crowd.
fn max_voices(n: usize) -> usize {
    (1 + n / 3).min(MAX_VOICES)
}

/// Average seconds between moan starts: 6 s for one zombie, ~2 s for 4, ~1.3 s for 8, then
/// levelling off at `MIN_GAP_SECS`.
fn mean_gap(n: usize) -> f64 {
    (LONE_GAP_SECS / (n as f64).powf(0.75)).max(MIN_GAP_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic random generator, so the tests give the same result on every run.
    fn rng(seed: u32) -> impl FnMut(f64, f64) -> f64 {
        let mut s = seed | 1;
        move |lo, hi| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            lo + (hi - lo) * (s as f64 / (u32::MAX as f64 + 1.0))
        }
    }

    /// Runs the ambience for `secs` at 60 fps with `n` zombies; returns the start time of each moan.
    fn run(n: usize, secs: f64) -> Vec<f64> {
        let mut amb = Ambience::default();
        let mut r = rng(42);
        let dt = 1.0 / 60.0;
        let mut starts = Vec::new();
        for frame in 0..(secs / dt) as usize {
            if amb.update(dt, n, &mut r).is_some() {
                starts.push(frame as f64 * dt);
            }
        }
        starts
    }

    #[test]
    fn silent_without_zombies() {
        assert!(run(0, 60.0).is_empty());
    }

    #[test]
    fn a_crowd_never_overlaps_more_than_max_voices() {
        let starts = run(50, 120.0);
        for &t in &starts {
            let sounding = starts.iter().filter(|&&s| s <= t && t < s + MOAN_SECS).count();
            assert!(sounding <= MAX_VOICES, "{sounding} moans at {t:.2} s");
        }
    }

    #[test]
    fn gaps_are_irregular() {
        let starts = run(10, 60.0);
        let gaps: Vec<f64> = starts.windows(2).map(|w| w[1] - w[0]).collect();
        let min = gaps.iter().cloned().fold(f64::MAX, f64::min);
        let max = gaps.iter().cloned().fold(0.0, f64::max);
        assert!(max - min > 0.5, "gaps between {min:.2} and {max:.2} s look like a fixed rhythm");
    }

    #[test]
    fn more_zombies_moan_more_often() {
        let one = run(1, 120.0).len();
        let few = run(4, 120.0).len();
        let crowd = run(20, 120.0).len();
        assert!(one < few && few < crowd, "1: {one}, 4: {few}, 20: {crowd} moans in 2 min");
    }
}
