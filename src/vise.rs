//! The engine part as a plugin for VISE on Windows (sdk/include/vise.h, MIT, Copyright 2026 letilav0). The script
//! `launch_control.luau` sends its orders over VISE's events.
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr::null_mut;

use crate::engine::{Engine, IMAGE, Machine, STAMP};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    at: *const u8,
    len: usize,
}
impl Text {
    const fn new(s: &'static str) -> Text {
        Text { at: s.as_ptr(), len: s.len() }
    }
}
type Any = *const c_void;
/// VISE's table, as far as it is used.
#[repr(C)]
pub struct Host {
    size: u32,
    major: u16,
    minor: u16,
    ctx: *mut c_void,
    log: unsafe extern "C" fn(*mut c_void, i32, Text),
    register_tick: unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(*mut c_void, f64), *mut c_void, *mut u64) -> i32,
    not_used: [Any; 8],
    target_image: unsafe extern "C" fn(*mut c_void, *mut Image) -> i32,
    subscribe: unsafe extern "C" fn(*mut c_void, Text, unsafe extern "C" fn(*mut c_void, Text, Text), *mut c_void, *mut u64) -> i32,
    unsubscribe: Any,
    emit: unsafe extern "C" fn(*mut c_void, Text, Text, u32) -> i32,
}
const _: () = assert!(std::mem::offset_of!(Host, target_image) == 96 && size_of::<Host>() == 128);
#[repr(C)]
pub struct Image {
    size: u32,
    stamp: u32,
    base: u64,
    length: u64,
    build: Text,
}
#[repr(C)]
pub struct Info {
    size: u32,
    major: u16,
    minor: u16,
    name: Text,
    version: Text,
    author: Text,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn ReadProcessMemory(process: *mut c_void, at: usize, out: *mut u8, n: usize, done: *mut usize) -> i32;
    fn WriteProcessMemory(process: *mut c_void, at: usize, what: *const u8, n: usize, done: *mut usize) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn MapViewOfFile(map: *mut c_void, access: u32, high: u32, low: u32, n: usize) -> *const u64;
}

/// The game this runs in. Reading and writing through Windows never faults.
struct Game {
    base: usize,
    kerosene: UnsafeCell<(*const u64, u32)>,
}
impl Machine for Game {
    fn base(&self) -> usize {
        self.base
    }
    fn read(&self, at: usize, out: &mut [u8]) -> bool {
        let mut n = 0;
        unsafe { ReadProcessMemory(GetCurrentProcess(), at, out.as_mut_ptr(), out.len(), &mut n) != 0 && n == out.len() }
    }
    fn write(&self, at: usize, what: &[u8]) -> bool {
        let mut n = 0;
        unsafe { WriteProcessMemory(GetCurrentProcess(), at, what.as_ptr(), what.len(), &mut n) != 0 && n == what.len() }
    }
    fn call(&self, at: usize, a: &[u64]) -> Option<u64> {
        // SAFETY: only what `Engine` calls: the game's own functions, checked by their first bytes, on its script
        // thread, with whole numbers and pointers. More numbers than a function takes do no harm.
        let f: extern "win64" fn(u64, u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(at) };
        let n = |i: usize| a.get(i).copied().unwrap_or(0);
        Some(f(n(0), n(1), n(2), n(3), n(4)))
    }
    /// Kerosene notes the gearbox it drives where its next copy finds it: who, then which.
    fn taken(&self, gearbox: usize) -> bool {
        // SAFETY: the script thread only.
        let (note, asked) = unsafe { &mut *self.kerosene.get() };
        if note.is_null() {
            *asked = asked.wrapping_add(1);
            if *asked % 64 == 1 {
                let name: Vec<u16> = format!("Local\\Kerosene.Drivetrain.{}\0", unsafe { GetCurrentProcessId() }).encode_utf16().collect();
                let map = unsafe { OpenFileMappingW(4, 0, name.as_ptr()) };
                if !map.is_null() {
                    *note = unsafe { MapViewOfFile(map, 4, 0, 0, 16) };
                }
            }
        }
        // SAFETY: 16 bytes of a view that stays.
        !note.is_null() && unsafe { note.read_volatile() != 0 && note.add(1).read_volatile() == gearbox as u64 }
    }
}

struct Plugin {
    host: *const Host,
    game: Game,
    engine: Engine,
}

unsafe extern "C" fn order(user: *mut c_void, _: Text, what: Text) {
    // SAFETY: `user` is the plugin, which stays; VISE calls on the script thread, one after the other.
    let p = unsafe { &mut *user.cast::<Plugin>() };
    if what.len < 2 || what.at.is_null() {
        return;
    }
    let what = unsafe { std::slice::from_raw_parts(what.at, what.len) };
    let answer = format!("\"{}\"", p.engine.order(&p.game, std::str::from_utf8(what).unwrap_or("").trim_matches('"')));
    let host = unsafe { &*p.host };
    unsafe { (host.emit)(host.ctx, Text::new("launch.car"), Text { at: answer.as_ptr(), len: answer.len() }, 0) };
}
unsafe extern "C" fn round(user: *mut c_void, _: f64) {
    let p = unsafe { &mut *user.cast::<Plugin>() };
    p.engine.round(&p.game);
}

/// # Safety
/// Called by VISE.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vise_plugin_init(host: *const Host, info: *mut Info) -> i32 {
    let Some(h) = (unsafe { host.as_ref() }) else { return 1 };
    if info.is_null() {
        return 1;
    }
    if h.major != 1 || h.minor < 3 || (h.size as usize) < size_of::<Host>() {
        return 2;
    }
    let mine = Info { size: size_of::<Info>() as u32, major: 1, minor: 3, name: Text::new("LaunchControl"), version: Text::new(env!("CARGO_PKG_VERSION")), author: Text::new("OGShotz") };
    unsafe { info.write(mine) };
    let say = |s: &'static str| unsafe { (h.log)(h.ctx, 2, Text::new(s)) };
    let mut image = Image { size: size_of::<Image>() as u32, stamp: 0, base: 0, length: 0, build: Text { at: null_mut(), len: 0 } };
    if unsafe { (h.target_image)(h.ctx, &mut image) } != 0 || image.stamp != STAMP || image.length != u64::from(IMAGE) {
        say("LaunchControl: this isn't game version 1.0.2.1, nothing to do");
        return 0;
    }
    let game = Game { base: image.base as usize, kerosene: UnsafeCell::new((null_mut(), 0)) };
    let p = Box::into_raw(Box::new(Plugin { host, game, engine: Engine::default() })).cast();
    let mut token = 0;
    let ok = unsafe { (h.subscribe)(h.ctx, Text::new("launch.engine"), order, p, &mut token) == 0 && (h.register_tick)(h.ctx, round, p, &mut token) == 0 };
    say(if ok { "LaunchControl 2.0.0: ready to hold the revs" } else { "LaunchControl: VISE took no orders for it" });
    0
}
