//! Runs `launch.luau`: the part of VISE's functions that it uses, with the game behind [`Game`]. What each function
//! takes and gives is as VISE describes it (sdk/luau/vise.d.luau, MIT, Copyright 2026 letilav0).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use mlua::{Function, Lua, MultiValue, RegistryKey, Table, Value};

use crate::engine::{Engine, Machine};

/// Which key or button is down.
#[derive(Clone, Copy)]
pub struct Pad {
    pub lt: f32,
    pub rt: f32,
    pub lx: f32,
    pub left: bool,
    pub right: bool,
}

/// What the game and PengVIn do for the script.
pub trait Game: Machine + Send + Sync + 'static {
    /// Calls one of the game's functions for scripts, on the game's script thread only.
    fn native(&self, hash: u64, args: &[u64], out: &mut [u64; 16]) -> bool;
    fn key(&self, vk: u8) -> bool;
    fn pad(&self) -> Option<Pad>;
    /// Whether the arrow keys and the D-pad's left and right are kept from the game.
    fn keep_arrows(&self, on: bool);
    fn notice(&self, text: &str, seconds: f64);
    fn log(&self, line: &str);
}

const NAMES: &[(&str, u64)] = &include!("names.in");
fn native(name: &str) -> Option<u64> {
    match name.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => NAMES.iter().find(|n| n.0 == name).map(|n| n.1),
    }
}

fn bad(what: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(what.to_string())
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn number(v: Option<&Value>) -> mlua::Result<f64> {
    match v {
        Some(Value::Number(n)) => Ok(*n),
        Some(Value::Integer(n)) => Ok(*n as f64),
        _ => Err(bad("a number was expected")),
    }
}
fn thing(v: Option<&Value>) -> Option<[u64; 2]> {
    let Some(Value::String(s)) = v else { return None };
    let b: [u8; 16] = s.as_bytes().as_ref().try_into().ok()?;
    Some([0, 8].map(|i| u64::from_le_bytes(b[i..i + 8].try_into().unwrap_or([0; 8]))))
}

/// `vise.native.call(name, "h,i32->b", ...)`.
fn call(lua: &Lua, game: &dyn Game, args: MultiValue) -> mlua::Result<MultiValue> {
    let args: Vec<Value> = args.into_iter().collect();
    let text = |i: usize| match args.get(i) {
        Some(Value::String(s)) => Ok(s.to_str()?.to_owned()),
        _ => Err(bad("a name and a signature were expected")),
    };
    let (name, sig) = (text(0)?, text(1)?);
    let hash = native(&name).ok_or_else(|| bad(format!("{name} isn't known here")))?;
    let (takes, gives) = sig.split_once("->").ok_or_else(|| bad("a signature has ->"))?;
    let mut cells: Vec<u64> = Vec::new();
    for (i, t) in takes.split(',').filter(|t| !t.is_empty()).enumerate() {
        let v = args.get(i + 2);
        match t {
            "i32" => cells.push(number(v)? as i32 as u32 as u64),
            "u32" => cells.push((number(v)? as u32).into()),
            "b" => cells.push(matches!(v, Some(Value::Boolean(true))).into()),
            "h" => cells.extend(thing(v).ok_or_else(|| bad("a handle was expected"))?),
            "u64" => {
                let Some(Value::String(s)) = v else { return Err(bad("0x… was expected")) };
                cells.push(s.to_str()?.strip_prefix("0x").and_then(|h| u64::from_str_radix(h, 16).ok()).ok_or_else(|| bad("0x… was expected"))?);
            }
            _ => return Err(bad(format!("{t} isn't known here"))),
        }
    }
    let mut out = [0u64; 16];
    if !game.native(hash, &cells, &mut out) {
        static SAID: Mutex<Vec<u64>> = Mutex::new(Vec::new());
        let mut said = lock(&SAID);
        if !said.contains(&hash) {
            said.push(hash);
            game.log(&format!("{name} can't be called here"));
        }
        return Err(bad(format!("{name} can't be called now")));
    }
    let back = match gives {
        "" => return Ok(MultiValue::new()),
        "b" => Value::Boolean(out[0] & 0xFF != 0),
        "f32" => Value::Number(f32::from_bits(out[0] as u32).into()),
        "u64" => Value::String(lua.create_string(format!("0x{:016X}", out[0]))?),
        "h" => Value::String(lua.create_string([out[0], out[1]].map(u64::to_le_bytes).concat())?),
        _ => return Err(bad(format!("{gives} isn't known here"))),
    };
    Ok(MultiValue::from_iter([back]))
}

/// What the script draws, in the order it does.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Box { at: [f32; 4], colour: [f32; 4], round: f32 },
    Text { at: [f32; 2], text: String, size: f32, colour: [f32; 4], align: i32 },
}

#[derive(Default)]
struct Shared {
    ticks: Vec<RegistryKey>,
    huds: Vec<RegistryKey>,
    unloads: Vec<RegistryKey>,
    events: HashMap<String, Vec<RegistryKey>>,
    marks: Vec<Mark>,
}

/// For the thread that saves: a disk can take a tenth of a second, and the game mustn't wait for it.
enum Save {
    All(Vec<u8>),
    End,
}

pub struct Script {
    lua: Lua,
    save: Sender<Save>,
    saver: Mutex<Option<JoinHandle<()>>>,
    shared: Arc<Mutex<Shared>>,
    engine: Arc<Mutex<Engine>>,
    game: Arc<dyn Game>,
    screen: Arc<Mutex<(f32, f32)>>,
    said: Vec<String>,
    failed: u32,
}

impl Script {
    /// `keeps` is the file with what the script remembers.
    pub fn new(game: Arc<dyn Game>, keeps: &Path) -> Result<Script, String> {
        let (save, saves) = channel();
        let to = keeps.to_owned();
        let saver = std::thread::Builder::new().name("launch saves".into()).spawn(move || {
            let half = to.with_extension("new");
            for s in saves {
                match s {
                    Save::All(b) => _ = std::fs::write(&half, b).and_then(|()| std::fs::rename(&half, &to)),
                    Save::End => return,
                }
            }
        }).map_err(|e| e.to_string())?;
        let s = Script { lua: Lua::new(), save, saver: Mutex::new(Some(saver)), shared: Arc::default(), engine: Arc::default(), game, screen: Arc::new(Mutex::new((1920.0, 1080.0))), said: Vec::new(), failed: 0 };
        s.vise(keeps.to_owned()).and_then(|v| s.lua.globals().set("vise", v)).map_err(|e| e.to_string())?;
        s.lua.load(include_str!("launch.luau")).set_name("@launch_control").exec().map_err(|e| e.to_string())?;
        Ok(s)
    }

    fn vise(&self, keeps: PathBuf) -> mlua::Result<Table> {
        let lua = &self.lua;
        let (g, sh) = (&self.game, &self.shared);
        let vise = lua.create_table()?;
        macro_rules! f {
            ($t:expr, $n:literal, [$($c:ident = $v:expr),*], $f:expr) => {{ $(let $c = $v.clone();)* $t.set($n, lua.create_function($f)?)?; }};
        }
        f!(vise, "log", [g = g], move |_, s: String| { g.log(&s); Ok(()) });
        f!(vise, "on_tick", [sh = sh], move |lua, f: Function| { let k = lua.create_registry_value(f)?; lock(&sh).ticks.push(k); Ok(()) });
        f!(vise, "on_unload", [sh = sh], move |lua, f: Function| { let k = lua.create_registry_value(f)?; lock(&sh).unloads.push(k); Ok(()) });

        let native = lua.create_table()?;
        f!(native, "available", [], |_, ()| Ok(true));
        f!(native, "handle_valid", [], |_, v: Value| Ok(thing(Some(&v)).is_some_and(|t| t != [0; 2])));
        f!(native, "call", [g = g], move |lua, args: MultiValue| call(lua, &*g, args));
        vise.set("native", native)?;

        let input = lua.create_table()?;
        f!(input, "is_down", [g = g], move |_, k: String| Ok(match k.as_str() { "W" => g.key(0x57), "S" => g.key(0x53), "LEFT" => g.key(0x25), "RIGHT" => g.key(0x27), _ => false }));
        f!(input, "pad_is_down", [g = g], move |_, k: String| Ok(g.pad().is_some_and(|p| match k.as_str() { "DPAD_LEFT" => p.left, "DPAD_RIGHT" => p.right, _ => false })));
        f!(input, "pad_axis", [g = g], move |_, k: String| Ok(g.pad().map_or(0.0, |p| match k.as_str() { "LT" => p.lt, "RT" => p.rt, "LX" => p.lx, _ => 0.0 })));
        f!(input, "block_game_key", [g = g], move |_, (_, on): (String, bool)| { g.keep_arrows(on); Ok(true) });
        vise.set("input", input)?;

        let events = lua.create_table()?;
        f!(events, "on", [sh = sh], move |lua, (name, f): (String, Function)| { let k = lua.create_registry_value(f)?; lock(&sh).events.entry(name).or_default().push(k); Ok(()) });
        f!(events, "emit", [sh = sh, g = g, engine = self.engine], move |lua, (name, what): (String, String)| {
            if name == "launch.engine" {
                let answer = lock(&engine).order(&*g, &what);
                let all: Vec<Function> = lock(&sh).events.get("launch.car").into_iter().flatten().map(|k| lua.registry_value(k)).collect::<mlua::Result<_>>()?;
                all.iter().try_for_each(|f| f.call::<()>(answer.as_str()))?;
            }
            Ok(())
        });
        vise.set("events", events)?;

        let kept: serde_json::Map<String, serde_json::Value> = std::fs::read(&keeps).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let kept = Arc::new(Mutex::new(kept));
        let storage = lua.create_table()?;
        f!(storage, "get", [kept = kept], move |_, k: String| Ok(lock(&kept).get(&k).and_then(|v| v.as_str().map(str::to_owned))));
        f!(storage, "set", [kept = kept, save = self.save], move |_, (k, v): (String, String)| {
            let mut all = lock(&kept);
            all.insert(k, v.into());
            Ok(serde_json::to_vec(&*all).is_ok_and(|b| save.send(Save::All(b)).is_ok()))
        });
        vise.set("storage", storage)?;

        let gameui = lua.create_table()?;
        f!(gameui, "notice", [g = g], move |_, (_, title, text, _, seconds): (String, String, String, Value, f64)| { g.notice(&format!("{title}: {text}"), seconds); Ok(()) });
        vise.set("gameui", gameui)?;

        let ui = lua.create_table()?;
        f!(ui, "on_hud", [sh = sh], move |lua, f: Function| { let k = lua.create_registry_value(f)?; lock(&sh).huds.push(k); Ok(()) });
        f!(ui, "viewport_size", [screen = self.screen], move |_, ()| Ok(*lock(&screen)));
        type Boxed = (f32, f32, f32, f32, f32, f32, f32, f32, Option<f32>);
        f!(ui, "draw_rect", [sh = sh], move |_, (x, y, w, h, r, g, b, a, round): Boxed| {
            lock(&sh).marks.push(Mark::Box { at: [x, y, w, h], colour: [r, g, b, a], round: round.unwrap_or(0.0) });
            Ok(())
        });
        type Written = (f32, f32, String, f32, f32, f32, f32, f32, Option<i32>, Option<i32>);
        f!(ui, "draw_text_px", [sh = sh], move |_, (x, y, text, size, r, g, b, a, _, align): Written| {
            lock(&sh).marks.push(Mark::Text { at: [x, y], text, size, colour: [r, g, b, a], align: align.unwrap_or(0) });
            Ok(true)
        });
        vise.set("ui", ui)?;
        Ok(vise)
    }

    fn all(&self, which: impl Fn(&Shared) -> &Vec<RegistryKey>) -> Vec<Function> {
        which(&lock(&self.shared)).iter().filter_map(|k| self.lua.registry_value(k).ok()).collect()
    }

    /// One of the game's rounds, `dt` seconds after the last, on a screen this large. Gives what to draw.
    pub fn round(&mut self, dt: f64, screen: (f32, f32)) -> Vec<Mark> {
        *lock(&self.screen) = screen;
        lock(&self.shared).marks.clear();
        if self.failed < 60 {
            let went = self.all(|s| &s.ticks).iter().try_for_each(|f| f.call::<()>(dt)).and_then(|()| self.all(|s| &s.huds).iter().try_for_each(|f| f.call::<()>(())));
            match went {
                Ok(()) => self.failed = 0,
                Err(e) => {
                    self.failed += 1;
                    let line = if self.failed == 60 { "off now: it failed 60 times in a row".to_owned() } else { e.to_string() };
                    if self.said.len() < 20 && !self.said.contains(&line) {
                        self.game.log(&line);
                        self.said.push(line);
                    }
                    if self.failed == 60 {
                        self.game.keep_arrows(false);
                    }
                }
            }
        }
        lock(&self.engine).round(&*self.game);
        std::mem::take(&mut lock(&self.shared).marks)
    }

    /// Switched off: nothing is held.
    pub fn rest(&self) {
        lock(&self.engine).free(&*self.game);
        self.game.keep_arrows(false);
    }

    /// The script's last words, and everything saved.
    pub fn end(&self) {
        self.all(|s| &s.unloads).iter().for_each(|f| _ = f.call::<()>(()));
        let _ = self.save.send(Save::End);
        // Joined: no thread of ours may be left when the mod is unloaded.
        if let Some(t) = lock(&self.saver).take() {
            let _ = t.join();
        }
    }
}
