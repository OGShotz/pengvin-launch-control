//! Loads the finished mod as PengVIn does and launches a car with it. MOD is its folder.
#![cfg(target_os = "linux")]
mod pretend;
use std::ffi::{CStr, CString};
use std::mem::MaybeUninit;
use std::ptr::addr_of_mut;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use launchcontrol::engine::{IMAGE, STAMP};
use pengvin_mod::input::Pad;
use pengvin_mod::overlay::Overlay;
use pengvin_mod::{EntryFn, HostApi, ModCallbacks, Utf8};
use pretend::{Feet, World};

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
static DRAWN: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BOXES: AtomicUsize = AtomicUsize::new(0);
static GAME: OnceLock<Mutex<(World, Feet)>> = OnceLock::new();
static HOOK: Mutex<Option<(pengvin_mod::hooks::HookCallback, usize)>> = Mutex::new(None);
static SWITCHES: [AtomicBool; 2] = [const { AtomicBool::new(true) }; 2];
static ASKED: AtomicUsize = AtomicUsize::new(0);
static HANDBRAKE: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn log(_: usize, level: u8, msg: Utf8) {
    let line = unsafe { msg.text(1 << 16) }.unwrap_or("?").to_owned();
    println!("  [{level}] {line}");
    LOG.lock().unwrap().push(line);
}
unsafe extern "C" fn toast(_: usize, msg: Utf8, _: u32) {
    println!("  toast: {}", unsafe { msg.text(4096) }.unwrap_or("?"));
}
extern "C" fn on_script_thread() -> bool {
    true
}
fn game() -> std::sync::MutexGuard<'static, (World, Feet)> {
    GAME.get().unwrap().lock().unwrap()
}
unsafe extern "C" fn invoke(hash: u64, args: *const u64, n: usize, out: *mut u64, cap: usize) -> bool {
    let a = unsafe { std::slice::from_raw_parts(args, n) };
    let r: [u64; 2] = match hash {
        0x6471_F11F_F69D_8A77 | 0x8F49_AC99_44BF_22DD => [1, 2],
        0xE5D1_5782_9F6B_52FE => [3, 4],
        0x6DEF_2C9A_2589_560C => [77, 0],
        0x5385_2E42_645E_00E9 => [1, 0], // IS_THIS_MODEL_A_CAR
        0x5ACC_207E_0494_5AEF => [game().0.speed.to_bits().into(), 0],
        0x6A8D_A5B5_0C5D_E432 => [(a[1] == 0x65D2_4C98 && HANDBRAKE.load(SeqCst)).into(), 0],
        0xF863_0943_0166_4992 => [0, 0],
        _ => panic!("{hash:X}"),
    };
    unsafe { std::slice::from_raw_parts_mut(out, cap)[..2].copy_from_slice(&r) };
    true
}
unsafe extern "C" fn read(at: usize, out: *mut u8, n: usize) -> bool {
    game().0.read(at, unsafe { std::slice::from_raw_parts_mut(out, n) })
}
unsafe extern "C" fn write(at: usize, what: *const u8, n: usize) -> bool {
    game().0.write(at, unsafe { std::slice::from_raw_parts(what, n) })
}
unsafe extern "C" fn call(at: usize, args: *const u64, n: usize, rax: *mut u64, _: *mut u32) -> bool {
    assert!(n <= 8);
    unsafe { rax.write(game().0.call(at, std::slice::from_raw_parts(args, n))) };
    true
}
extern "C" fn key_down(vk: u8) -> bool {
    let f = game().1;
    vk == 0x57 && f.gas > 0.5 || vk == 0x53 && f.brake > 0.5
}
unsafe extern "C" fn pad_state(_: u32, _: *mut Pad) -> bool {
    false
}
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn stage(_: usize, at: usize, want: *const u8, n: usize, before: Option<pengvin_mod::hooks::HookCallback>, after: Option<pengvin_mod::hooks::HookCallback>, user: usize, gate: *const u64) -> bool {
    assert_eq!(at, game().0.base + 0x0519_9C60);
    assert_eq!(unsafe { std::slice::from_raw_parts(want, n) }, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54]);
    assert!(after.is_none() && gate.is_null());
    *HOOK.lock().unwrap() = Some((before.unwrap(), user));
    true
}
unsafe extern "C" fn reg_bool(_: usize, _: Utf8, _: Utf8, _: Utf8, on: bool, _: Option<pengvin_mod::config::ConfigBoolFn>, _: usize) -> u32 {
    assert!(on);
    ASKED.fetch_add(1, SeqCst) as u32 + 1
}
extern "C" fn get_bool(_: usize, id: u32) -> bool {
    SWITCHES[id as usize - 1].load(SeqCst)
}
unsafe extern "C" fn rect(_: usize, x: f32, y: f32, w: f32, h: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
    assert!(x > 0.0 && y > 0.0 && w > 0.0 && h > 0.0 && x + w < 2560.0 && y + h < 1440.0);
    BOXES.fetch_add(1, SeqCst);
}
unsafe extern "C" fn text(_: usize, _: f32, _: f32, t: Utf8, scale: f32, _: f32, _: f32, _: f32, _: f32, align: i32) {
    assert!(scale > 0.3 && scale < 5.0 && align == 1, "{scale}");
    DRAWN.lock().unwrap().push(unsafe { t.text(99) }.unwrap().to_owned());
}
unsafe extern "C" fn measure(_: usize, _: Utf8, scale: f32, w: *mut f32, h: *mut f32) {
    unsafe { (w.write(50.0 * scale), h.write(18.0 * scale)) };
}

#[test]
fn the_finished_mod_loads_and_launches() {
    let Some(own) = std::env::var_os("MOD") else { return println!("no MOD, nothing to test") };
    let own = std::fs::canonicalize(own).unwrap();
    let data = std::env::temp_dir().join(format!("launch-data-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let base = GAME.get_or_init(|| Mutex::new((World::new(), Feet::default()))).lock().unwrap().0.base;
    let utf = |p: &std::path::Path| Utf8::new(String::leak(p.to_str().unwrap().to_owned()));
    let h = Box::leak(Box::new(MaybeUninit::<HostApi>::zeroed())).as_mut_ptr();
    let s = Box::leak(Box::new(MaybeUninit::<Overlay>::zeroed())).as_mut_ptr();
    let mut back: ModCallbacks;
    unsafe {
        addr_of_mut!((*s).size).write(size_of::<Overlay>() as u32);
        addr_of_mut!((*s).width).write(2560.0);
        addr_of_mut!((*s).height).write(1440.0);
        addr_of_mut!((*s).rect).write(rect);
        addr_of_mut!((*s).text).write(text);
        addr_of_mut!((*s).measure).write(measure);
        addr_of_mut!((*h).abi_version).write(1);
        addr_of_mut!((*h).size).write(size_of::<HostApi>() as u32);
        addr_of_mut!((*h).title_base).write(base);
        addr_of_mut!((*h).title_image_size).write(IMAGE);
        addr_of_mut!((*h).title_timestamp).write(STAMP);
        addr_of_mut!((*h).data_dir).write(utf(&data));
        addr_of_mut!((*h).mod_dir).write(utf(&own));
        addr_of_mut!((*h).log).write(log);
        addr_of_mut!((*h).toast).write(toast);
        addr_of_mut!((*h).natives.on_script_thread).write(on_script_thread);
        addr_of_mut!((*h).natives.invoke).write(invoke);
        addr_of_mut!((*h).memory.read).write(read);
        addr_of_mut!((*h).memory.write).write(write);
        addr_of_mut!((*h).memory.call_win64).write(call);
        addr_of_mut!((*h).hooks.stage_entry).write(stage);
        addr_of_mut!((*h).config.register_bool).write(reg_bool);
        addr_of_mut!((*h).config.get_bool).write(get_bool);
        addr_of_mut!((*h).input.is_key_down).write(key_down);
        addr_of_mut!((*h).input.pad_state).write(pad_state);
        let so = CString::new(own.join("liblaunchcontrol.so").to_str().unwrap()).unwrap();
        let lib = libc::dlopen(so.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        assert!(!lib.is_null(), "{}", CStr::from_ptr(libc::dlerror()).to_string_lossy());
        let entry = libc::dlsym(lib, c"pengvin_mod_entry".as_ptr());
        assert!(!entry.is_null());
        back = std::mem::zeroed();
        back.size = size_of::<ModCallbacks>() as u32;
        assert!(std::mem::transmute::<*mut libc::c_void, EntryFn>(entry)(h, &mut back), "the mod refused");
    }
    let (tick, draw, key, pad) = (back.tick.unwrap(), back.overlay.unwrap(), back.on_key.unwrap(), back.on_gamepad.unwrap());
    let (mut frame, mut slowest) = (0u32, Duration::ZERO);
    let mut go = |seconds: f32, gas: f32, brake: f32, handbrake: bool| {
        for _ in 0..(seconds * 60.0) as u32 {
            HANDBRAKE.store(handbrake, SeqCst);
            let f = Feet { gas, brake, handbrake };
            game().1 = f;
            frame += 1;
            let t = Instant::now();
            unsafe { tick(back.user, frame, 1.0 / 60.0, true) };
            slowest = slowest.max(t.elapsed());
            DRAWN.lock().unwrap().clear();
            unsafe { draw(back.user, s) };
            // The hook asks the host for memory, so the game isn't locked while it runs.
            let (before, user) = HOOK.lock().unwrap().unwrap();
            let mut calls = Vec::new();
            game().0.drive_hooked(0.0, f, &mut |_, g, e, gas| { calls.push((g, e, gas)); None });
            let mut mine = None;
            for (i, (g, e, gas)) in calls.into_iter().enumerate() {
                let mut r = pengvin_mod::hooks::Regs { rcx: g as u64, rbx: e as u64, ..Default::default() };
                r.set_xmm_f32(1, gas);
                unsafe { before(user, &mut r) };
                assert!(i == 1 || r.xmm_f32(1) == gas);
                if r.xmm_f32(1) != gas { mine = Some(r.xmm_f32(1)) }
            }
            game().0.drive_hooked(1.0 / 60.0, f, &mut |w, g, _, _| if g == w.gearbox() { mine } else { None });
        }
    };
    let shown = |what: &str| DRAWN.lock().unwrap().iter().any(|t| t == what);
    let right = |down| unsafe { key(back.user, 0x27, down, 1, 0) };
    let dpad = |buttons| unsafe { pad(back.user, 0, true, &mut Pad { buttons, ..std::mem::zeroed() }) };
    go(0.7, 0.0, 0.0, false);
    assert!(!right(true) && !right(false) && dpad(1 << 9) == 0 && dpad(0) == 0, "the arrows are the game's");
    go(0.6, 1.0, 1.0, true);
    go(1.5, 1.0, 0.0, true);
    assert!(shown("5,000 rpm") && BOXES.load(SeqCst) > 0);
    assert!((game().0.rpm() - 5000.0).abs() < 100.0 && !game().0.clutch());
    assert!(right(true), "the arrow is kept");
    go(0.1, 1.0, 0.0, true);
    right(false);
    go(0.1, 1.0, 0.0, true);
    assert!(shown("5,500 rpm"));
    for (button, wants) in [(1 << 8, "5,000 rpm"), (1 << 8, "4,500 rpm"), (1 << 9, "5,000 rpm"), (1 << 9, "5,500 rpm"), (1 << 9, "6,000 rpm")] {
        assert_eq!(dpad(button | 4), button, "only left and right are kept");
        go(0.1, 1.0, 0.0, true);
        dpad(0);
        go(0.1, 1.0, 0.0, true);
        assert!(shown(wants), "{wants}: {:?}", DRAWN.lock().unwrap());
    }
    go(0.5, 1.0, 0.0, true);
    assert!((game().0.rpm() - 6000.0).abs() < 100.0);
    go(1.0, 1.0, 0.0, false);
    assert!(game().0.speed > 4.0 && game().0.clutch() && DRAWN.lock().unwrap().is_empty() && !right(true));
    go(7.0, 1.0, 0.0, false);
    right(false);
    // switched off in the settings, in the middle of it
    go(9.0, 0.0, 1.0, false);
    game().0.to_gear(1);
    go(1.5, 1.0, 1.0, true);
    assert!(!game().0.clutch() && shown("6,000 rpm"));
    SWITCHES[1].store(false, SeqCst);
    go(0.1, 1.0, 1.0, true);
    assert!(!game().0.clutch() && DRAWN.lock().unwrap().is_empty());
    SWITCHES[0].store(false, SeqCst);
    go(0.1, 1.0, 1.0, true);
    assert!(game().0.clutch() && !right(true));
    println!("slowest round {slowest:?}");
    assert!(slowest < Duration::from_millis(10));
    unsafe { back.shutdown.unwrap()(back.user) };
    assert!(LOG.lock().unwrap().iter().any(|l| l.contains("launch from ")));
    assert!(!LOG.lock().unwrap().iter().any(|l| l.contains("off now") || l.contains("traceback")));
    assert!(std::fs::read_to_string(data.join("launch_control.json")).unwrap().contains("\"6000\""));
}
