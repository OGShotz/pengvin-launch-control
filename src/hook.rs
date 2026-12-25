//! Holding an engine from inside the game's own gearbox update, as Manual 6 does for its gears. That update gets the
//! gearbox and, in passing, its engine; what is written there counts for that very step of the car.
//!
//! The place of the update and how the player's gearbox is told from the others (its gas follows the player's) are
//! from Manual 6, GPL-3.0-or-later, by jackonick / Villain-GH (victory-mods), in pengvin-community-mods.
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub const UPDATE: usize = 0x0519_9C60;
pub const UPDATE_BYTES: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];

/// Without a new word from the script for this long, nothing is held any more.
const HOLD_MS: u64 = 150;
/// So long after the script last asked who the player is, the updates are watched for it.
const WATCH_MS: u64 = 2_000;
const SURE: u32 = 20;

struct Seen {
    gearbox: usize,
    engine: usize,
    score: u32,
    at: u64,
}

#[derive(Default)]
pub struct Hook {
    gearbox: AtomicUsize,
    engine: AtomicUsize,
    speed: AtomicU32,
    until: AtomicU64,
    gas: AtomicU32,
    watch: AtomicU64,
    all: Mutex<Vec<Seen>>,
}

fn now() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}
fn place(at: usize) -> bool {
    at >= 0x1_0000 && at >> 47 == 0 && at & 7 == 0
}

impl Hook {
    pub fn hold(&self, gearbox: usize, engine: usize, speed: f32) {
        self.speed.store(speed.to_bits(), Relaxed);
        self.engine.store(engine, Relaxed);
        self.until.store(now() + HOLD_MS, Relaxed);
        self.gearbox.store(gearbox, Relaxed);
    }
    pub fn let_go(&self) {
        self.gearbox.store(0, Relaxed);
        self.until.store(0, Relaxed);
    }
    /// The gearbox and engine whose gas follows the player's, which is `gas` now.
    pub fn seen(&self, gas: f32) -> Option<(usize, usize)> {
        self.gas.store(gas.to_bits(), Relaxed);
        self.watch.store(now() + WATCH_MS, Relaxed);
        let all = self.all.lock().unwrap_or_else(|e| e.into_inner());
        let best = all.iter().filter(|s| s.at + 400 > now()).max_by_key(|s| s.score).filter(|s| s.score >= SURE)?;
        // Two that fit as well as each other are no answer.
        let only = all.iter().filter(|s| s.at + 400 > now() && s.score == best.score).count() == 1;
        only.then_some((best.gearbox, best.engine))
    }

    /// One car's update is about to run with this gas. Gives the gas it must run with instead, if any.
    pub fn update(&self, read: &dyn Fn(usize, &mut [u8]) -> bool, write: &dyn Fn(usize, &[u8]), gearbox: usize, engine: usize, gas: f32) -> Option<f32> {
        let held = self.gearbox.load(Relaxed) == gearbox && gearbox != 0 && self.engine.load(Relaxed) == engine && now() < self.until.load(Relaxed);
        if self.watch.load(Relaxed) > now() {
            self.watch(read, gearbox, engine, gas, held);
        }
        if !held {
            return None;
        }
        write(gearbox + 0x58, &0.0f32.to_le_bytes());
        write(gearbox + 0x60, &0.0f32.to_le_bytes());
        write(gearbox + 0x6C, &[1]);
        write(engine + 0x34, &f32::from_bits(self.speed.load(Relaxed)).to_le_bytes());
        Some(0.0)
    }

    fn watch(&self, read: &dyn Fn(usize, &mut [u8]) -> bool, gearbox: usize, engine: usize, gas: f32, held: bool) {
        let real = |at: usize| {
            let mut b = [0; 4];
            read(at, &mut b).then(|| f32::from_le_bytes(b)).filter(|v| v.is_finite())
        };
        // The register that holds the engine is only looked at if it is one: a redline and an idle speed.
        let engine_like = || Some((100.0..2_700.0).contains(&real(engine + 0x70)?) && (20.0..400.0).contains(&real(engine + 0x74)?));
        if !place(gearbox) || !place(engine) || engine_like() != Some(true) {
            return;
        }
        let mine = f32::from_bits(self.gas.load(Relaxed));
        let fits = if held {
            0 // its gas is taken off by us
        } else if mine > 0.05 && mine < 0.95 {
            if (gas - mine).abs() < 0.1 { 3 } else { -1 }
        } else if mine <= 0.05 {
            if gas < 0.05 { 1 } else if gas > 0.3 { -1 } else { 0 }
        } else if gas > 0.9 {
            1
        } else {
            -1
        };
        let mut all = self.all.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|s| s.at + 2_000 > now());
        let i = all.iter().position(|s| s.gearbox == gearbox).unwrap_or_else(|| {
            all.push(Seen { gearbox, engine, score: 0, at: 0 });
            all.len() - 1
        });
        let s = &mut all[i];
        (s.engine, s.at) = (engine, now());
        s.score = match fits {
            1.. => (s.score + fits as u32).min(SURE * 4),
            0 => s.score,
            _ => s.score.saturating_sub(4),
        };
    }
}
