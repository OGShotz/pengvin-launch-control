//! Holds a car's engine at a speed: the clutch opened, the gas taken off and the engine's own speed written, once per
//! round of the game's scripts. How (where the parts are in game build 1.0.2.1, and what to write) is from Kerosene's
//! drivetrain (src/drivetrain_car.cpp and src/vehmods.cpp, MIT, Copyright 2026 ACDevkit and the Kerosene contributors,
//! with VIper's vehicle research and letilav0's VISE). See LICENSE-Kerosene.txt.

/// The game's memory and functions, on the game's script thread.
pub trait Machine {
    fn base(&self) -> usize;
    fn read(&self, at: usize, out: &mut [u8]) -> bool;
    fn write(&self, at: usize, what: &[u8]) -> bool;
    /// One of the game's own functions (Windows' calling convention).
    fn call(&self, at: usize, args: &[u64]) -> Option<u64>;
    /// Whether another mod drives this gearbox.
    fn taken(&self, _gearbox: usize) -> bool {
        false
    }
    /// Whether the game's own gearbox update passes by here (see `hook.rs`).
    fn hooked(&self) -> bool {
        false
    }
    /// The player's gearbox and engine as that update shows them.
    fn seen(&self) -> Option<(usize, usize)> {
        None
    }
    /// From now on every such update holds this engine at that speed, until told again or let go.
    fn hold(&self, _gearbox: usize, _engine: usize, _speed: f32) {}
    fn let_go(&self) {}
}

pub const STAMP: u32 = 1_794_606_036;
pub const IMAGE: u32 = 0x0B06_D000;

const VEHICLE: usize = 0x00D3_5050; // the car's object, from its script handle
const NOT_A_CAR: usize = 0x0057_5280;
const GEARBOX: usize = 0x0505_6860;
const ENGINES: usize = 0x0505_72A0;
const CONTROL: usize = 0x04EC_2D10;
const PEDAL: usize = 0x0529_9A50;
const STOCK: usize = 0x0519_8B80;
const PART: [u8; 16] = [0x89, 0xC8, 0x25, 0, 0, 0x3E, 0, 0x3D, 0, 0, 4, 0, 0x75, 0x3A, 0x81, 0xE1];
/// The first bytes of everything used: any other build, or a game changed there, is left alone.
pub const BYTES: [(usize, &[u8]); 7] = [
    (VEHICLE, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8]),
    (NOT_A_CAR, PART.split_at(13).0),
    (GEARBOX, &PART),
    (ENGINES, &PART),
    (CONTROL, &PART),
    (PEDAL, &[0x48, 0x83, 0xEC, 0x38, 0x8B, 0x44, 0x24, 0x60, 0x4D, 0x8B, 0x10, 0x4C, 0x8D, 0x44, 0x24, 0x30]),
    (STOCK, &[0xE8, 0x6B, 0x0D, 0, 0]),
];
const GAS: u64 = 0xEA01_51DC_0000_0000;
const BRAKE: u64 = 0x0E83_633C_0000_0000;
const PEDAL_MS: u64 = 55;
const RPM: f32 = 9.549_296_6; // one radian per second

type Handle = [u64; 2];

struct Car {
    gearbox: usize,
    engine: usize,
    control: usize,
    first: i32,
    gear: i32,
    next: i32,
    idle: f32,
    red: f32,
    rpm: f32,
}

/// Which of [`BYTES`] are as expected.
#[derive(Clone, Copy)]
struct Fits {
    lookup: bool,
    pedal: bool,
    stock: bool,
}

#[derive(Default)]
pub struct Engine {
    fits: Option<Fits>,
    /// The car whose clutch is open, and its gearbox.
    held: Option<(Handle, usize)>,
    rounds: u32,
    /// Closes the clutch once more in the rounds after: an update may have been under way.
    closing: Option<(Handle, usize, u32)>,
}

fn get<const N: usize>(m: &dyn Machine, at: usize) -> Option<[u8; N]> {
    let mut b = [0; N];
    m.read(at, &mut b).then_some(b)
}
fn int(m: &dyn Machine, at: usize) -> Option<i32> {
    get(m, at).map(i32::from_le_bytes)
}
fn real(m: &dyn Machine, at: usize) -> Option<f32> {
    get(m, at).map(f32::from_le_bytes).filter(|f| f.is_finite())
}
fn place(at: u64) -> Option<usize> {
    ((0x1_0000..1 << 47).contains(&at) && at & 7 == 0).then_some(at as usize)
}
fn pointer(m: &dyn Machine, at: usize) -> Option<usize> {
    place(u64::from_le_bytes(get(m, at)?))
}
fn put(m: &dyn Machine, at: usize, v: f32) -> bool {
    m.write(at, &v.to_le_bytes())
}

impl Car {
    /// By the game's own lookup, or else as its gearbox update showed it.
    fn find(m: &dyn Machine, fits: Fits, handle: Handle) -> Option<Car> {
        let car = if fits.lookup { Car::look_up(m, handle) } else { None };
        let mut car = car.or_else(|| m.seen().and_then(|(gearbox, engine)| Car::at(m, gearbox, engine, 0)))?;
        if !fits.pedal {
            car.control = 0;
        }
        Some(car)
    }
    fn look_up(m: &dyn Machine, handle: Handle) -> Option<Car> {
        #[repr(align(16))]
        struct Aligned(Handle);
        let (base, handle) = (m.base(), Aligned(handle));
        let object = place(m.call(base + VEHICLE, &[&raw const handle.0 as u64])?)?;
        let id = int(m, object + 0x9C)? as u32;
        if id == 0 || m.call(base + NOT_A_CAR, &[id.into()])? != 0 {
            return None;
        }
        let part = |which: usize| place(m.call(base + which, &[id.into()])?);
        let gearbox = part(GEARBOX)? + 0x10;
        let engine = pointer(m, part(ENGINES)? + 0xF0)?;
        Car::at(m, gearbox, engine, part(CONTROL)?)
    }
    fn at(m: &dyn Machine, gearbox: usize, engine: usize, control: usize) -> Option<Car> {
        let (count, first, reverse) = (int(m, gearbox + 0xD4)?, int(m, gearbox + 0xE8)?, int(m, gearbox + 0xE4)?);
        // One gear only, or none at all to feel: nothing to hold.
        if !(2..=16).contains(&count) || !(0..count).contains(&first) || !(-1..first).contains(&reverse) || get::<1>(m, gearbox + 0xF5)? != [0] {
            return None;
        }
        let (gear, next) = (int(m, gearbox + 0xC4)?, int(m, gearbox + 0xCC)?);
        let [rpm, red, idle] = [real(m, engine + 0x34)?, real(m, engine + 0x70)?, real(m, engine + 0x74)?].map(|v| v * RPM);
        if !(0..count).contains(&gear) || !(0.0..40_000.0).contains(&rpm) || !(1_000.0..25_000.0).contains(&red) {
            return None;
        }
        let idle = if (300.0..red * 0.6).contains(&idle) { idle } else { (red * 0.4).min(850.0) };
        Some(Car { gearbox, engine, control, first, gear, next, idle, red, rpm })
    }
    fn clutch(&self, m: &dyn Machine, closed: bool) -> bool {
        let v = if closed { 1.0 } else { 0.0 };
        put(m, self.gearbox + 0x58, v) & put(m, self.gearbox + 0x60, v) & m.write(self.gearbox + 0x6C, &[u8::from(!closed)])
    }
    /// The driver's pedal, for a moment only: it has to be asked for again.
    fn pedal(&self, m: &dyn Machine, which: u64, v: f32) {
        if self.control == 0 {
            return;
        }
        let pair = [v, 0.0f32];
        m.call(m.base() + PEDAL, &[self.control as u64, which, pair.as_ptr() as u64, 1, PEDAL_MS]);
    }
    fn into_first(&self, m: &dyn Machine) -> Option<()> {
        if self.gear == self.first && self.next == self.first {
            return Some(());
        }
        let ratio = real(m, pointer(m, self.gearbox + 0x28)? + 4 * self.first as usize)? * real(m, self.gearbox + 0x78)?;
        if !(0.0001..1_000.0).contains(&ratio.abs()) {
            return None;
        }
        let first = self.first.to_le_bytes();
        let all = m.write(self.gearbox + 0xC4, &first) & m.write(self.gearbox + 0xCC, &first) & put(m, self.gearbox + 0x70, 0.0) & put(m, self.gearbox + 0x84, ratio);
        all.then_some(())
    }
}

impl Engine {
    /// One order from the script, and the answer: `look CAR`, `hold CAR RPM`, `run CAR GAS RPM` or `free`.
    pub fn order(&mut self, m: &dyn Machine, order: &str) -> String {
        self.obey(m, order).unwrap_or_else(|why| {
            self.free(m);
            why.to_owned()
        })
    }

    fn obey(&mut self, m: &dyn Machine, order: &str) -> Result<String, &'static str> {
        let mut words = order.split(' ');
        let what = words.next().unwrap_or("");
        if what == "free" {
            self.free(m);
            return Ok("free".into());
        }
        let fits = self.fits(m);
        if !fits.stock || !(fits.lookup && fits.pedal || m.hooked()) {
            return Err("off");
        }
        let handle = words.next().and_then(handle).ok_or("none")?;
        let mut number = || words.next().and_then(|w| w.parse::<f32>().ok()).filter(|v| v.is_finite()).ok_or("none");
        let car = Car::find(m, fits, handle).ok_or("none")?;
        if m.taken(car.gearbox) {
            return Err("busy");
        }
        match what {
            "look" => {}
            "hold" => {
                let rpm = number()?.clamp(car.idle, car.red);
                if self.held.is_some_and(|h| h != (handle, car.gearbox)) {
                    self.free(m);
                }
                self.held = Some((handle, car.gearbox));
                self.rounds = 0;
                car.into_first(m).ok_or("none")?;
                if !car.clutch(m, false) || !put(m, car.engine + 0x34, rpm / RPM) {
                    return Err("none");
                }
                m.hold(car.gearbox, car.engine, rpm / RPM);
                self.closing = None;
                // The engine turns by itself now, and the brake held at a stop would ask for reverse.
                car.pedal(m, GAS, 0.0);
                car.pedal(m, BRAKE, 0.0);
            }
            "run" => {
                let (gas, floor) = (number()?.clamp(0.0, 1.0), number()?.min(car.red));
                let began = self.held.is_some();
                self.free(m);
                if began || gas < 0.99 {
                    car.pedal(m, GAS, gas);
                }
                if car.rpm < floor {
                    put(m, car.engine + 0x34, floor / RPM);
                }
            }
            _ => return Err("none"),
        }
        Ok(format!("ok {:.0} {:.0} {:.0} {}", car.idle, car.red, car.rpm, if car.gear < car.first { -1 } else { car.gear - car.first + 1 }))
    }

    fn fits(&mut self, m: &dyn Machine) -> Fits {
        *self.fits.get_or_insert_with(|| {
            let same = |(at, want): &(usize, &[u8])| {
                let mut b = [0; 16];
                m.read(m.base() + at, &mut b[..want.len()]) && b[..want.len()] == **want
            };
            Fits { lookup: BYTES[..5].iter().all(same), pedal: same(&BYTES[5]), stock: same(&BYTES[6]) }
        })
    }

    /// Closes the clutch again, if it is still the same car.
    pub fn free(&mut self, m: &dyn Machine) {
        let Some((handle, gearbox)) = self.held.take() else { return };
        m.let_go();
        self.close(m, handle, gearbox);
        self.closing = m.hooked().then_some((handle, gearbox, 3));
    }
    fn close(&mut self, m: &dyn Machine, handle: Handle, gearbox: usize) {
        let fits = self.fits(m);
        if let Some(car) = Car::find(m, fits, handle).filter(|c| c.gearbox == gearbox) {
            car.clutch(m, true);
        }
    }

    /// Once per round: a script that stopped asking doesn't leave a car without its clutch.
    pub fn round(&mut self, m: &dyn Machine) {
        if self.held.is_some() {
            self.rounds += 1;
            if self.rounds > 3 {
                self.free(m);
            }
        } else if let Some((handle, gearbox, left)) = self.closing.take() {
            if get::<1>(m, gearbox + 0x6C) == Some([1]) {
                self.close(m, handle, gearbox);
            }
            self.closing = (left > 1).then_some((handle, gearbox, left - 1));
        }
    }
}

fn handle(hex: &str) -> Option<Handle> {
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let half = |at: usize| u64::from_str_radix(&hex[at..at + 16], 16).ok().map(u64::swap_bytes);
    Some([half(0)?, half(16)?]).filter(|h| *h != [0; 2])
}
