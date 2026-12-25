//! The script and the engine part together, in the pretend game.
mod pretend;
use launchcontrol::engine::{BYTES, Machine};
use launchcontrol::hook::Hook;
use launchcontrol::script::{Game, Mark, Pad, Script};
use pretend::{Feet, IDLE, RED, World};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
struct Hands {
    feet: Feet,
    dir: i32,
    pad: bool,
    car: [u64; 2],
    model: u64,
    kept: bool,
    log: Vec<String>,
    notices: Vec<String>,
}
struct Sim(Mutex<World>, Mutex<Hands>, Option<Hook>);
impl Sim {
    fn w(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }
    fn h(&self) -> MutexGuard<'_, Hands> {
        self.1.lock().unwrap()
    }
}
// The world has only numbers for its places.
impl Machine for Sim {
    fn base(&self) -> usize {
        self.w().base
    }
    fn read(&self, at: usize, out: &mut [u8]) -> bool {
        self.w().read(at, out)
    }
    fn write(&self, at: usize, what: &[u8]) -> bool {
        self.w().write(at, what)
    }
    fn call(&self, at: usize, args: &[u64]) -> Option<u64> {
        Some(self.w().call(at, args))
    }
    fn hooked(&self) -> bool {
        self.2.is_some()
    }
    fn seen(&self) -> Option<(usize, usize)> {
        let gas = self.h().feet.gas;
        self.2.as_ref()?.seen(gas)
    }
    fn hold(&self, gearbox: usize, engine: usize, speed: f32) {
        if let Some(h) = &self.2 {
            h.hold(gearbox, engine, speed);
        }
    }
    fn let_go(&self) {
        if let Some(h) = &self.2 {
            h.let_go();
        }
    }
}
impl Game for Sim {
    fn native(&self, hash: u64, a: &[u64], out: &mut [u64; 16]) -> bool {
        let h = self.h();
        match hash {
            0x6471_F11F_F69D_8A77 | 0x8F49_AC99_44BF_22DD => out[..2].copy_from_slice(&[1, 2]),
            0xE5D1_5782_9F6B_52FE => out[..2].copy_from_slice(&h.car),
            0x6DEF_2C9A_2589_560C => out[0] = h.model,
            0x5385_2E42_645E_00E9 => out[0] = (h.model != 99).into(), // IS_THIS_MODEL_A_CAR
            0x5ACC_207E_0494_5AEF => out[0] = self.w().speed.to_bits().into(),
            0x6A8D_A5B5_0C5D_E432 => out[0] = (a[1] == 0x65D2_4C98 && h.feet.handbrake).into(),
            0xF863_0943_0166_4992 => {}
            _ => panic!("{hash:X}"),
        }
        true
    }
    fn key(&self, vk: u8) -> bool {
        let h = self.h();
        !h.pad && match vk { 0x57 => h.feet.gas > 0.5, 0x53 => h.feet.brake > 0.5, 0x25 => h.dir < 0, 0x27 => h.dir > 0, _ => false }
    }
    fn pad(&self) -> Option<Pad> {
        let h = self.h();
        h.pad.then_some(Pad { lt: h.feet.brake, rt: h.feet.gas, lx: 0.0, left: h.dir < 0, right: h.dir > 0 })
    }
    fn keep_arrows(&self, on: bool) {
        self.h().kept = on;
    }
    fn notice(&self, text: &str, _: f64) {
        self.h().notices.push(text.into());
    }
    fn log(&self, line: &str) {
        self.h().log.push(line.into());
    }
}

struct Drive {
    sim: Arc<Sim>,
    script: Script,
    marks: Vec<Mark>,
    keeps: std::path::PathBuf,
}
impl Drive {
    fn new(name: &str) -> Drive {
        Drive::with(name, None)
    }
    fn with(name: &str, hook: Option<Hook>) -> Drive {
        let keeps = std::env::temp_dir().join(format!("launch-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&keeps);
        let sim = Arc::new(Sim(Mutex::new(World::new()), Mutex::new(Hands { car: [3, 4], model: 77, ..Default::default() }), hook));
        let script = Script::new(sim.clone(), &keeps).unwrap();
        Drive { sim, script, marks: Vec::new(), keeps }
    }
    fn go(&mut self, seconds: f32, gas: f32, brake: f32, handbrake: bool) {
        for _ in 0..(seconds * 60.0).round() as u32 {
            let feet = Feet { gas, brake, handbrake };
            self.sim.h().feet = feet;
            self.marks = self.script.round(1.0 / 60.0, (1920.0, 1080.0));
            let sim = &self.sim;
            sim.w().drive_hooked(1.0 / 60.0, feet, &mut |w, gearbox, engine, gas| {
                sim.2.as_ref()?.update(&|at, out| w.read(at, out), &|at, what| _ = w.write(at, what), gearbox, engine, gas)
            });
        }
    }
    fn press(&mut self, dir: i32, seconds: f32) {
        self.sim.h().dir = dir;
        self.go(seconds, 1.0, 0.0, true);
        self.sim.h().dir = 0;
        self.go(0.05, 1.0, 0.0, true);
    }
    fn arm(&mut self) {
        self.go(0.6, 0.0, 0.0, false);
        self.go(0.6, 1.0, 1.0, true);
        self.go(1.2, 1.0, 0.0, true);
    }
    fn shown(&self) -> Option<String> {
        self.marks.iter().find_map(|m| match m { Mark::Text { text, .. } if text.ends_with(" rpm") => Some(text.clone()), _ => None })
    }
    fn rpm(&self) -> f32 {
        self.sim.w().rpm()
    }
    fn logged(&self, what: &str) -> usize {
        self.sim.h().log.iter().filter(|l| l.contains(what)).count()
    }
}
impl Drop for Drive {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.keeps);
        if !std::thread::panicking() {
            assert!(self.logged("traceback") + self.logged(".luau") == 0, "{:?}", self.sim.h().log);
        }
    }
}

#[test]
fn the_revs_stay_where_they_are_set() {
    for (name, pad, hook) in [("set", false, false), ("set-pad", true, false), ("set-hook", true, true)] {
        let mut d = Drive::with(name, hook.then(Hook::default));
        d.sim.h().pad = pad;
        d.arm();
        assert_eq!(d.shown().as_deref(), Some("5,000 rpm")); // 55% of the way
        // What the script asks for is in the engine right after its round; the game's own part moves it a little.
        let locked = |want: f32, d: &mut Drive| {
            for _ in 0..60 {
                d.go(1.0 / 60.0, 1.0, 0.0, true);
                assert!((d.rpm() - want).abs() < 100.0 && !d.sim.w().clutch() && d.sim.w().gear() == 1, "{} instead of {want}", d.rpm());
            }
        };
        locked(5000.0, &mut d);
        assert!(d.sim.h().kept);
        for (dir, seconds, wants, rpm) in [
            (1, 0.05, "5,500 rpm", 5500.0),
            (-1, 0.05, "5,000 rpm", 5000.0),
            (-1, 0.05, "4,500 rpm", 4500.0),
            (1, 0.9, "6,500 rpm", 6500.0), // held: one at once, three more after half a second
            (1, 5.0, "8,800 rpm", RED),
            (-1, 0.05, "8,500 rpm", 8500.0),
            (-1, 5.0, "1,100 rpm", 1100.0),
            (1, 0.05, "1,500 rpm", 1500.0),
        ] {
            d.press(dir, seconds);
            assert_eq!(d.shown().as_deref(), Some(wants));
            d.go(1.5, 1.0, 0.0, true);
            locked(rpm, &mut d);
        }
    }
}

#[test]
fn it_launches_from_there() {
    let mut d = Drive::new("launch");
    for (tries, want) in [(0, 5000.0), (4, 7000.0)] {
        d.arm();
        for _ in 0..tries {
            d.press(1, 0.05);
        }
        d.go(0.5, 1.0, 0.0, true);
        let began = d.rpm();
        assert!((began - want).abs() < 100.0, "{began}");
        d.go(0.1, 1.0, 0.0, false);
        assert!(d.sim.w().clutch() && !d.sim.h().kept && d.shown().is_none());
        assert!(d.rpm() > want * 0.9, "the revs fell to {}", d.rpm());
        assert!(d.sim.w().told_gas().is_some_and(|g| g > 0.3), "the gas is back");
        d.go(1.0, 1.0, 0.0, false);
        assert!(d.sim.w().speed > 5.0, "{}", d.sim.w().speed);
        d.go(6.0, 1.0, 0.0, false);
        assert!(d.sim.w().told_gas().is_none() && d.sim.w().gear() == 2);
        d.go(8.0, 0.0, 1.0, false);
        assert_eq!(d.sim.w().speed, 0.0);
        d.sim.w().to_gear(1);
    }
    assert_eq!((d.logged("launch from"), d.logged("over after")), (2, 2), "{:?}", d.sim.h().log);
    assert!(d.sim.h().notices.iter().any(|n| n.starts_with("Launch control: 0-60 mph")));
}

#[test]
fn each_car_keeps_its_own_also_after_a_restart() {
    let mut d = Drive::new("own");
    d.arm();
    d.press(1, 0.05);
    d.go(0.2, 0.0, 0.0, true); // let go: called off
    assert!(d.sim.w().clutch() && d.logged("launch from") == 0);
    d.sim.h().car = [5, 6];
    d.sim.h().model = 78;
    d.arm();
    assert_eq!(d.shown().as_deref(), Some("5,000 rpm"));
    d.press(-1, 0.05);
    d.go(0.2, 0.0, 0.0, false);
    d.script.end();
    d.script = Script::new(d.sim.clone(), &d.keeps).unwrap();
    d.arm();
    assert_eq!(d.shown().as_deref(), Some("4,500 rpm"));
    d.go(0.2, 0.0, 0.0, false);
    d.sim.h().car = [3, 4];
    d.sim.h().model = 77;
    d.arm();
    assert_eq!(d.shown().as_deref(), Some("5,500 rpm"));
}

#[test]
fn the_clutch_always_comes_back() {
    // the script ends
    let mut d = Drive::new("back");
    d.arm();
    assert!(!d.sim.w().clutch());
    d.script.end();
    assert!(d.sim.w().clutch() && !d.sim.h().kept);
    // the driver gets out
    let mut d = Drive::new("out");
    d.arm();
    d.sim.h().car = [0, 0];
    d.go(0.7, 0.0, 0.0, false);
    assert!(d.sim.w().clutch() && !d.sim.h().kept && d.shown().is_none());
    // nobody asks any more
    let mut d = Drive::new("nobody");
    d.arm();
    let mut e = launchcontrol::engine::Engine::default();
    assert!(e.order(&*d.sim, "hold 03000000000000000400000000000000 3000 ").starts_with("ok "));
    (0..5).for_each(|_| e.round(&*d.sim));
    assert!(d.sim.w().clutch());
}

#[test]
fn everything_else_is_left_alone() {
    let mut d = Drive::new("alone");
    d.go(1.0, 1.0, 0.0, true); // free revs
    assert!(d.rpm() > 8_000.0 && d.shown().is_none());
    d.go(1.0, 1.0, 1.0, false); // a burnout
    d.go(8.0, 1.0, 0.0, false);
    d.go(9.0, 0.0, 1.0, false);
    assert_eq!(d.sim.w().writes.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(d.logged("armed"), 0);
    // one gear only, as in an electric car
    let mut d = Drive::new("electric");
    let (at, one) = (d.sim.w().gearbox() + 0xD4, 1i32);
    d.sim.w().set(at, one);
    d.arm();
    assert_eq!((d.sim.w().writes.load(std::sync::atomic::Ordering::SeqCst), d.logged("armed")), (0, 0));
    // a game that isn't as expected at just one of the places
    for (place, _) in BYTES {
        let mut d = Drive::new("other");
        let at = d.sim.w().base + place;
        d.sim.w().set(at, 0x90u8);
        d.arm();
        assert_eq!((d.sim.w().writes.load(std::sync::atomic::Ordering::SeqCst), d.logged("armed"), d.logged("can't hold")), (0, 0, 1));
    }
}

#[test]
fn brake_and_reverse() {
    let mut d = Drive::new("reverse");
    d.go(0.6, 0.0, 0.0, false);
    d.sim.w().to_gear(0); // it had asked for reverse
    d.go(1.5, 1.0, 1.0, true); // the brake stays on
    assert!(d.sim.w().gear() == 1 && !d.sim.w().clutch());
    d.go(0.5, 1.0, 1.0, false); // on the brake alone: still held
    assert!(!d.sim.w().clutch() && (d.rpm() - 5000.0).abs() < 100.0);
    d.go(1.0, 1.0, 0.0, false);
    assert!(d.sim.w().speed > 4.0 && d.rpm() > IDLE);
}

/// As Manual 6 does it: from inside the gearbox update, also where the game's own lookup can't be used.
#[test]
fn the_gearbox_update_is_enough() {
    for broken in 0..6 {
        let mut d = Drive::with(&format!("hook-{broken}"), Some(Hook::default()));
        let at = d.sim.w().base + BYTES[broken].0;
        d.sim.w().set(at, 0x90u8);
        d.go(1.0, 0.6, 0.0, false); // a little driving, so the car is known by its gas
        d.go(8.0, 0.0, 1.0, false);
        d.sim.w().to_gear(1);
        d.arm();
        assert_eq!(d.shown().as_deref(), Some("5,000 rpm"), "{broken}: {:?}", d.sim.h().log);
        d.press(1, 0.05);
        d.go(0.8, 1.0, 0.0, true);
        assert!((d.rpm() - 5500.0).abs() < 200.0 && !d.sim.w().clutch(), "{broken}: {}", d.rpm());
        d.go(1.0, 1.0, 0.0, false);
        assert!(d.sim.w().clutch() && d.sim.w().speed > 4.0 && d.logged("launch from") == 1, "{broken}: {}", d.sim.w().speed);
        d.go(6.0, 1.0, 0.0, false);
        assert!(d.sim.w().clutch());
    }
}

#[test]
fn a_helicopter_is_no_car() {
    let mut d = Drive::new("heli");
    d.sim.h().model = 99;
    d.arm();
    assert_eq!((d.logged("armed"), d.logged("isn't a car")), (0, 1));
}

#[test]
fn switched_off_nothing_is_held() {
    let mut d = Drive::with("rest", Some(Hook::default()));
    d.arm();
    assert!(!d.sim.w().clutch());
    d.script.rest();
    assert!(d.sim.w().clutch() && !d.sim.h().kept);
}
