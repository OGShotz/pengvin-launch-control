//! A pretend game: an image with real machine code where the engine part calls and looks, and a car that drives.
#![allow(dead_code)]
use launchcontrol::engine::{BYTES, IMAGE};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

#[cfg(windows)]
unsafe fn room(n: usize) -> usize {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(at: usize, n: usize, kind: u32, rights: u32) -> usize;
    }
    unsafe { VirtualAlloc(0, n, 0x3000, 0x40) }
}
#[cfg(target_os = "linux")]
unsafe fn room(n: usize) -> usize {
    unsafe { libc::mmap(std::ptr::null_mut(), n, 7, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE, -1, 0) as usize }
}

/// What the car is told by its driver.
#[derive(Clone, Copy, Default)]
pub struct Feet {
    pub gas: f32,
    pub brake: f32,
    pub handbrake: bool,
}

pub struct World {
    pub base: usize,
    data: usize,
    /// Where the pedal function leaves the last gas and brake: two numbers each.
    pedals: usize,
    left: [f32; 2],
    now: [f32; 2],
    pub speed: f32,
    pub writes: AtomicU64,
}

pub const IDLE: f32 = 900.0;
pub const RED: f32 = 8800.0;
const RPM: f32 = 9.549_296_6;
const K: f32 = 432.0; // revs for each m/s in first gear

impl World {
    pub fn new() -> World {
        unsafe {
            let (base, data) = (room(IMAGE as usize), room(0x10000));
            assert!(base > 0x10000 && data > 0x10000);
            let w = World { base, data, pedals: data + 0x8000, left: [0.0; 2], now: [0.0; 2], speed: 0.0, writes: AtomicU64::new(0) };
            let code = |at: usize, b: &[u8]| std::ptr::copy_nonoverlapping(b.as_ptr(), (base + at) as *mut u8, b.len());
            let give = |v: usize| [&[0x48, 0xB8][..], &(v as u64).to_le_bytes(), &[0xC3]].concat(); // mov rax, v; ret
            BYTES.iter().for_each(|(at, b)| code(*at, b));
            // the car's object: push rsi; sub rsp,20h; call (a ret); add rsp,20h; pop rsi; mov rax,…; ret
            code(BYTES[0].0 + 6, &[&2u32.to_le_bytes()[..], &[0xEB, 0x01, 0xC3, 0x48, 0x83, 0xC4, 0x20, 0x5E], &give(data + 0x1000)].concat());
            // the parts: the first bytes jump 3Ah ahead for an id like this one
            for (i, v) in [(1, 0), (2, data + 0x2000), (3, data + 0x3000), (4, data + 0x4000)] {
                code(BYTES[i].0 + 13, &[0x3A]);
                code(BYTES[i].0 + 14 + 0x3A, &give(v));
            }
            // the pedal: add rsp,38h; mov rax,pedals; test rdx,rdx; js gas; mov [rax+8],r10; ret; gas: mov [rax],r10; ret
            let mut p = vec![0x48, 0x83, 0xC4, 0x38, 0x48, 0xB8];
            p.extend((w.pedals as u64).to_le_bytes());
            p.extend([0x48, 0x85, 0xD2, 0x78, 0x05, 0x4C, 0x89, 0x50, 0x08, 0xC3, 0x4C, 0x89, 0x10, 0xC3]);
            code(BYTES[5].0 + 16, &p);
            w.set(data + 0x1000 + 0x9C, 0x0002_0007u32);
            let b = w.gearbox();
            for (at, v) in [(0xD4, 9i32), (0xE8, 1), (0xE4, 0), (0xC4, 1), (0xCC, 1), (0xDC, 0), (0xD8, 8)] {
                w.set(b + at, v);
            }
            w.set(b + 0x28, (data + 0x5000) as u64);
            [-3.2f32, 4.1, 2.4, 1.7, 1.3, 1.0, 0.85, 0.7, 0.6].iter().enumerate().for_each(|(i, r)| w.set(data + 0x5000 + 4 * i, *r));
            [(0x78, 3.5f32), (0x84, 4.1 * 3.5), (0x58, 1.0), (0x60, 1.0)].iter().for_each(|(at, v)| w.set(b + at, *v));
            w.set(data + 0x3000 + 0xF0, (data + 0x6000) as u64);
            [(0x34, IDLE), (0x70, RED), (0x74, IDLE)].iter().for_each(|(at, v)| w.set(data + 0x6000 + at, v / RPM));
            // another car's engine
            [(0x34, 3000.0), (0x70, 7000.0), (0x74, 800.0)].iter().for_each(|(at, v)| w.set(data + 0x7600 + at, v / RPM));
            w.quiet();
            w
        }
    }
    pub fn gearbox(&self) -> usize {
        self.data + 0x2010
    }
    pub fn set<T: Copy>(&self, at: usize, v: T) {
        unsafe { (at as *mut T).write_unaligned(v) }
    }
    pub fn get<T: Copy>(&self, at: usize) -> T {
        unsafe { (at as *const T).read_unaligned() }
    }
    fn quiet(&self) {
        [0, 8].iter().for_each(|o| self.set(self.pedals + o, f32::NAN));
    }
    pub fn rpm(&self) -> f32 {
        self.get::<f32>(self.data + 0x6034) * RPM
    }
    pub fn spin(&self, rpm: f32) {
        self.set(self.data + 0x6034, rpm / RPM);
    }
    /// All of the clutch's three places agree.
    pub fn clutch(&self) -> bool {
        let b = self.gearbox();
        let v = (self.get::<f32>(b + 0x58), self.get::<f32>(b + 0x60), self.get::<u8>(b + 0x6C));
        assert!(v == (1.0, 1.0, 0) || v == (0.0, 0.0, 1), "a half clutch: {v:?}");
        v.2 == 0
    }
    pub fn gear(&self) -> i32 {
        self.get(self.gearbox() + 0xC4)
    }
    pub fn to_gear(&self, n: i32) {
        self.set(self.gearbox() + 0xC4, n);
        self.set(self.gearbox() + 0xCC, n);
    }
    /// The gas that is asked of the engine now, if not the driver's.
    pub fn told_gas(&self) -> Option<f32> {
        (self.left[0] > 0.0).then_some(self.now[0])
    }
    pub fn read(&self, at: usize, out: &mut [u8]) -> bool {
        let inside = |from: usize, n: usize| at >= from && at + out.len() <= from + n;
        if !inside(self.base, IMAGE as usize) && !inside(self.data, 0x10000) {
            return false;
        }
        unsafe { std::ptr::copy_nonoverlapping(at as *const u8, out.as_mut_ptr(), out.len()) };
        true
    }
    pub fn write(&self, at: usize, what: &[u8]) -> bool {
        assert!(at >= self.data && at + what.len() <= self.data + 0x7000, "a write outside the car");
        self.writes.fetch_add(1, SeqCst);
        unsafe { std::ptr::copy_nonoverlapping(what.as_ptr(), at as *mut u8, what.len()) };
        true
    }
    pub fn call(&self, at: usize, a: &[u64]) -> u64 {
        assert!(BYTES[..6].iter().any(|b| self.base + b.0 == at));
        let f: extern "win64" fn(u64, u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(at) };
        let n = |i: usize| a.get(i).copied().unwrap_or(0);
        f(n(0), n(1), n(2), n(3), n(4))
    }
    /// The game's own part of a round. It frees the engine itself while the handbrake holds the car.
    pub fn drive(&mut self, dt: f32, f: Feet) {
        self.drive_hooked(dt, f, &mut |_, _, _, _| None);
    }
    /// The same, with a hook on the gearbox update: it gets the gearbox, the engine and the gas, and may change the gas.
    /// Another car's update runs as well.
    pub fn drive_hooked(&mut self, dt: f32, f: Feet, hook: &mut dyn FnMut(&World, usize, usize, f32) -> Option<f32>) {
        for i in 0..2 {
            let told: f32 = self.get(self.pedals + 8 * i);
            self.left[i] = if told.is_nan() { self.left[i] - dt } else { 0.055 };
            if !told.is_nan() && self.left[i] > 0.0 {
                self.now[i] = told;
            }
        }
        self.quiet();
        let gas = if self.left[0] > 0.0 { self.now[0] } else { f.gas };
        assert!(hook(self, self.data + 0x7110, self.data + 0x7600, 0.35).is_none(), "the other car is left alone");
        let gas = hook(self, self.gearbox(), self.data + 0x6000, gas).unwrap_or(gas);
        let brake = if self.left[1] > 0.0 { self.now[1] } else { f.brake };
        if self.speed < 0.3 && brake > 0.5 && gas < 0.1 {
            self.to_gear(0); // the brake at a stop asks for reverse
        } else if self.gear() == 0 && gas > 0.1 {
            self.to_gear(1);
        }
        let free = !self.clutch() || f.handbrake;
        let k = K * if self.gear() > 1 { 0.6 } else { 1.0 };
        let mut rpm = self.rpm();
        if free {
            rpm += if gas > 0.1 { 9000.0 * gas } else { -5000.0 } * dt;
            self.speed = (self.speed - 9.0 * dt).max(0.0);
        } else {
            let over = rpm - self.speed * k;
            self.speed = (self.speed + (gas * 5.0 + (over * 0.004).clamp(-2.0, 5.0) - brake * 9.0) * dt).max(0.0);
            rpm += (gas - 0.55) * 5000.0 * dt - over * 4.0 * dt;
            if rpm > 7500.0 && self.gear() == 1 && self.speed > 14.0 {
                self.to_gear(2);
                rpm *= 0.6;
            }
        }
        self.spin(rpm.clamp(IDLE, RED));
    }
}
