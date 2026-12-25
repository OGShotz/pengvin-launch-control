//! The mod as PengVIn loads it.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use pengvin_mod::input::{PAD_DPAD_LEFT, PAD_DPAD_RIGHT};
use pengvin_mod::overlay::Overlay;
use pengvin_mod::{Host, LogLevel, NativeMod, declare_mod};

use pengvin_mod::config::ConfigId;
use pengvin_mod::hooks::Regs;

use crate::engine::{IMAGE, Machine, STAMP};
use crate::hook::{Hook, UPDATE, UPDATE_BYTES};
use crate::script::{Game, Mark, Pad, Script};

const LEFT: u8 = 0x25;
const RIGHT: u8 = 0x27;

struct Real {
    host: Host,
    arrows: AtomicBool,
    /// Left and right as the keyboard and the pad last told: what is kept from the game may not show elsewhere.
    keys: [AtomicBool; 2],
    pad: AtomicU32,
    hook: &'static Hook,
    on: AtomicBool,
}
impl Machine for Real {
    fn base(&self) -> usize {
        self.host.title_base()
    }
    fn read(&self, at: usize, out: &mut [u8]) -> bool {
        self.host.memory().read(at, out)
    }
    fn write(&self, at: usize, what: &[u8]) -> bool {
        // SAFETY: only fields of the player's own car that `Engine` has just looked up, on the script thread.
        unsafe { self.host.memory().write(at, what) }
    }
    fn call(&self, at: usize, args: &[u64]) -> Option<u64> {
        // SAFETY: the game's own functions, checked by their first bytes, with what they take, on the script thread.
        unsafe { self.host.memory().call_win64(at, args) }.ok()
    }
    fn hooked(&self) -> bool {
        self.on.load(Relaxed)
    }
    fn seen(&self) -> Option<(usize, usize)> {
        let pad = self.host.input().pad_state(0).map_or(0.0, |p| p.right_trigger);
        self.hook.seen(if self.host.input().is_key_down(b'W') { 1.0 } else { pad })
    }
    fn hold(&self, gearbox: usize, engine: usize, speed: f32) {
        self.hook.hold(gearbox, engine, speed);
    }
    fn let_go(&self) {
        self.hook.let_go();
    }
}
impl Game for Real {
    fn native(&self, hash: u64, args: &[u64], out: &mut [u64; 16]) -> bool {
        let n = self.host.natives();
        // SAFETY: only from `tick`, on the script thread; the script's signatures say what each function takes.
        n.on_script_thread() && unsafe { n.invoke(hash, args, out) }
    }
    fn key(&self, vk: u8) -> bool {
        match vk {
            LEFT | RIGHT => self.keys[usize::from(vk == RIGHT)].load(Relaxed),
            _ => self.host.input().is_key_down(vk),
        }
    }
    fn pad(&self) -> Option<Pad> {
        let (p, told) = (self.host.input().pad_state(0), self.pad.load(Relaxed));
        let (lt, rt, lx) = p.map_or((0.0, 0.0, 0.0), |p| (p.left_trigger, p.right_trigger, p.left_x));
        Some(Pad { lt, rt, lx, left: told & PAD_DPAD_LEFT != 0, right: told & PAD_DPAD_RIGHT != 0 })
    }
    fn keep_arrows(&self, on: bool) {
        self.arrows.store(on, Relaxed);
    }
    fn notice(&self, text: &str, seconds: f64) {
        self.host.toast(text, (seconds * 1000.0) as u32);
    }
    fn log(&self, line: &str) {
        self.host.log(LogLevel::Info, line);
    }
}

/// The game's gearbox update, about to run. `user` is the [`Hook`], which stays for good.
unsafe extern "C" fn before(user: usize, regs: *mut Regs) {
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: PengVIn hands back what `init` gave it, and the registers of the call under way.
        let (Some(hook), Some(regs)) = (unsafe { (user as *const (Hook, Host)).as_ref() }, unsafe { regs.as_mut() }) else { return };
        let m = hook.1.memory();
        let write = |at: usize, what: &[u8]| {
            // SAFETY: the gearbox and engine that this very update is about.
            unsafe { m.write(at, what) };
        };
        let gas = hook.0.update(&|at, out| m.read(at, out), &write, regs.rcx as usize, regs.rbx as usize, regs.xmm_f32(1));
        if let Some(gas) = gas {
            regs.set_xmm_f32(1, gas);
        }
    });
}

struct Launch {
    switches: [Option<ConfigId>; 2],
    game: Arc<Real>,
    script: Mutex<Script>,
    /// What to draw, and when it was made: without the game's rounds (a menu, loading) nothing stays on the screen.
    marks: Mutex<(Vec<Mark>, Instant)>,
    screen: [AtomicU32; 2],
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl NativeMod for Launch {
    const HAS_OVERLAY: bool = true;
    const HAS_KEY_LISTENER: bool = true;
    const HAS_GAMEPAD_LISTENER: bool = true;

    fn init(host: Host) -> Result<Self, String> {
        if host.title_timestamp() != STAMP || host.title_image_size() != IMAGE {
            host.toast("Launch control needs GTA VI 1.0.2.1", 8_000);
            return Err("this isn't game version 1.0.2.1".into());
        }
        let both: &'static (Hook, Host) = Box::leak(Box::new((Hook::default(), host)));
        // SAFETY: the start of the gearbox update of this version, checked by PengVIn against these bytes.
        let on = unsafe { host.hooks().stage_entry(host.title_base() + UPDATE, &UPDATE_BYTES, Some(before), None, std::ptr::from_ref(both) as usize, None) };
        host.log(LogLevel::Info, if on { "gearbox update hooked" } else { "the gearbox update can't be hooked, holding the revs from the script round only" });
        let c = host.config();
        let switches = [
            c.register_bool("on", "Launch control", "Stop, hold the handbrake, brake and gas: the revs lock. D-pad left and right set them", true, None, 0),
            c.register_bool("panel", "Show the rpm", "The small panel while the revs are held", true, None, 0),
        ];
        let game = Arc::new(Real { hook: &both.0, on: AtomicBool::new(on), host, arrows: AtomicBool::new(false), keys: [const { AtomicBool::new(false) }; 2], pad: AtomicU32::new(0) });
        let script = Script::new(game.clone(), &PathBuf::from(host.data_dir()).join("launch_control.json"))?;
        Ok(Launch { switches, game, script: Mutex::new(script), marks: Mutex::new((Vec::new(), Instant::now())), screen: [1920.0f32, 1080.0].map(|v| AtomicU32::new(v.to_bits())) })
    }

    fn tick(&self, _: u32, dt: f64, player_ready: bool) {
        if !player_ready || !self.game.host.natives().on_script_thread() {
            return;
        }
        let c = self.game.host.config();
        let [on, panel] = self.switches.map(|id| id.is_none_or(|id| c.get_bool(id)));
        if !on {
            lock(&self.script).rest();
            lock(&self.marks).0.clear();
            return;
        }
        let [w, h] = [0, 1].map(|i| f32::from_bits(self.screen[i].load(Relaxed)));
        let marks = lock(&self.script).round(dt, (w, h));
        *lock(&self.marks) = (if panel { marks } else { Vec::new() }, Instant::now());
    }

    fn overlay(&self, s: &Overlay) {
        if s.width > 0.0 && s.height > 0.0 {
            self.screen[0].store(s.width.to_bits(), Relaxed);
            self.screen[1].store(s.height.to_bits(), Relaxed);
        }
        let marks = lock(&self.marks);
        if marks.1.elapsed().as_millis() > 300 {
            return;
        }
        for m in &marks.0 {
            match m {
                Mark::Box { at: [x, y, w, h], colour, round } => s.rect(*x, *y, *w, *h, *colour, *round),
                Mark::Text { at: [x, y], text, size, colour, align } => {
                    // PengVIn counts text in shares of its own size: ask it how tall that is.
                    let tall = s.measure(text, 1.0).1;
                    let scale = if tall > 1.0 { size * 1.2 / tall } else { size / 16.0 };
                    s.text(*x, *y, text, scale, *colour, *align);
                }
            }
        }
    }

    fn on_key(&self, vk: u8, down: bool, _: u16, _: u8) -> bool {
        if !matches!(vk, LEFT | RIGHT) {
            return false;
        }
        self.game.keys[usize::from(vk == RIGHT)].store(down, Relaxed);
        down && self.game.arrows.load(Relaxed)
    }

    fn on_gamepad(&self, slot: u32, connected: bool, pad: &mut pengvin_mod::input::Pad) -> u32 {
        if slot != 0 {
            return 0;
        }
        self.game.pad.store(if connected { pad.buttons } else { 0 }, Relaxed);
        if self.game.arrows.load(Relaxed) { pad.buttons & (PAD_DPAD_LEFT | PAD_DPAD_RIGHT) } else { 0 }
    }

    fn shutdown(&self) {
        self.game.arrows.store(false, Relaxed);
        lock(&self.script).end();
    }
}

declare_mod!(Launch);
