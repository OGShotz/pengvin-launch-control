//! Loads the finished Windows plugin as VISE does and gives it orders. ASI is the file.
#![cfg(windows)]
mod pretend;
use launchcontrol::engine::{IMAGE, STAMP};
use pretend::{Feet, World};
use std::ffi::c_void;
use std::sync::Mutex;

type P = *mut c_void;
#[repr(C)]
#[derive(Clone, Copy)]
struct Text(*const u8, usize);
fn text(t: Text) -> String {
    unsafe { String::from_utf8(std::slice::from_raw_parts(t.0, t.1).to_vec()).unwrap() }
}
static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
static TOOK: Mutex<[usize; 4]> = Mutex::new([0; 4]); // order, its user, round, its user
static BASE: Mutex<(usize, u32)> = Mutex::new((0, STAMP));
unsafe extern "C" fn log(_: P, _: i32, t: Text) {
    SAID.lock().unwrap().push(text(t));
}
unsafe extern "C" fn register_tick(_: P, f: usize, user: usize, h: *mut u64) -> i32 {
    TOOK.lock().unwrap()[2..].copy_from_slice(&[f, user]);
    unsafe { h.write(1) };
    0
}
unsafe extern "C" fn target_image(_: P, i: *mut u64) -> i32 {
    let b = BASE.lock().unwrap();
    unsafe {
        assert_eq!(i.cast::<u32>().read(), 40);
        i.cast::<u32>().add(1).write(b.1);
        i.add(1).write(b.0 as u64);
        i.add(2).write(IMAGE.into());
    }
    0
}
unsafe extern "C" fn subscribe(_: P, name: Text, f: usize, user: usize, h: *mut u64) -> i32 {
    assert_eq!(text(name), "launch.engine");
    TOOK.lock().unwrap()[..2].copy_from_slice(&[f, user]);
    unsafe { h.write(2) };
    0
}
unsafe extern "C" fn emit(_: P, name: Text, what: Text, flags: u32) -> i32 {
    assert_eq!((text(name).as_str(), flags), ("launch.car", 0));
    SAID.lock().unwrap().push(text(what));
    0
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> P;
    fn GetProcAddress(lib: P, name: *const u8) -> usize;
    fn CreateFileMappingW(file: isize, security: P, rights: u32, high: u32, low: u32, name: *const u16) -> P;
    fn MapViewOfFile(map: P, access: u32, high: u32, low: u32, n: usize) -> *mut u64;
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[test]
fn the_finished_plugin_holds_the_revs() {
    let Ok(asi) = std::env::var("ASI") else { return println!("no ASI, nothing to test") };
    let mut w = World::new();
    BASE.lock().unwrap().0 = w.base;
    let table: Vec<usize> = {
        let mut t = vec![0usize; 16];
        t[0] = 128 | 1 << 32 | 10 << 48;
        t[2] = log as *const () as usize;
        t[3] = register_tick as *const () as usize;
        t[12] = target_image as *const () as usize;
        t[13] = subscribe as *const () as usize;
        t[15] = emit as *const () as usize;
        t
    };
    let init: extern "C" fn(*const usize, *mut u64) -> i32 = unsafe {
        let lib = LoadLibraryW(wide(&asi).as_ptr());
        assert!(!lib.is_null());
        std::mem::transmute(GetProcAddress(lib, c"vise_plugin_init".as_ptr().cast()))
    };
    let mut info = [0u64; 7];
    // another version of the game: loaded, and does nothing
    BASE.lock().unwrap().1 = 5;
    assert_eq!(init(table.as_ptr(), info.as_mut_ptr()), 0);
    assert_eq!(TOOK.lock().unwrap()[0], 0);
    BASE.lock().unwrap().1 = STAMP;
    assert_eq!(init(table.as_ptr(), info.as_mut_ptr()), 0);
    assert_eq!((info[0] as u32, text(Text(info[1] as _, info[2] as _)).as_str()), (56, "LaunchControl"));
    let took = *TOOK.lock().unwrap();
    let order: extern "C" fn(usize, Text, Text) = unsafe { std::mem::transmute(took[0]) };
    let round: extern "C" fn(usize, f64) = unsafe { std::mem::transmute(took[2]) };
    let ask = |s: &str| {
        let s = format!("\"{s}\"");
        order(took[1], Text("launch.engine".as_ptr(), 13), Text(s.as_ptr(), s.len()));
        SAID.lock().unwrap().pop().unwrap()
    };
    const CAR: &str = "03000000000000000400000000000000";
    let feet = Feet { gas: 1.0, brake: 0.0, handbrake: true };
    assert_eq!(ask(&format!("look {CAR}")), "\"ok 900 8800 900 1\"");
    for _ in 0..120 {
        ask(&format!("hold {CAR} 6300.0"));
        round(took[3], 0.016);
        assert!((w.rpm() - 6300.0).abs() < 1.0 && !w.clutch());
        w.drive(1.0 / 60.0, feet);
    }
    assert!((w.rpm() - 6300.0).abs() < 100.0);
    ask(&format!("run {CAR} 1.000 6300.0"));
    w.drive(1.0 / 60.0, Feet { gas: 1.0, ..Default::default() });
    assert!(w.clutch() && w.told_gas() == Some(1.0));
    // nobody asks any more
    ask(&format!("hold {CAR} 3000"));
    assert!(!w.clutch());
    (0..5).for_each(|_| round(took[3], 0.016));
    assert!(w.clutch());
    for wrong in ["", "hold", "hold x 1", &format!("hold {CAR}"), &format!("hold {CAR} nan"), "look 00000000000000000000000000000000", "\u{e9}"] {
        assert_eq!(ask(wrong), "\"none\"", "{wrong}");
    }
    assert!(w.clutch());
    // Kerosene drives this gearbox: hands off
    unsafe {
        let name = wide(&format!("Local\\Kerosene.Drivetrain.{}", std::process::id()));
        let note = MapViewOfFile(CreateFileMappingW(-1, std::ptr::null_mut(), 4, 0, 64, name.as_ptr()), 6, 0, 0, 64);
        note.add(1).write(w.gearbox() as u64);
        (0..70).for_each(|_| _ = ask(&format!("look {CAR}")));
        assert!(ask(&format!("hold {CAR} 3000")).starts_with("\"ok"));
        note.write(9);
        let before = w.clutch();
        assert_eq!(ask(&format!("hold {CAR} 3000")), "\"busy\"");
        assert!(!before);
        note.add(1).write(1);
        assert!(ask(&format!("run {CAR} 1 0")).starts_with("\"ok"));
        assert!(w.clutch());
    }
}
