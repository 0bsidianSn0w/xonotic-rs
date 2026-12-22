// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Sound mixing: snd_mix.c as it is without XRS_RUST (C_*) against its XRS_RUST side calling sndmix.rs (R_*).
//! Whole S_MixToBuffer calls with random channels: every output byte, the paint buffer before conversion, the
//! channels afterwards, the filter state, and the calls made to the sound decoders and S_StopChannel must match.
//! The limiter and the conversion also run alone on extreme values. difftest/sndmix.rs has the C around it.
#![cfg(feature = "difftest")]

use std::ffi::{c_int, c_uint, c_void};
use std::sync::Mutex;
// links the library the C calls into
use xrs::sndmix::Frame;

extern "C" {
    fn sndtest_log_take(out: *mut c_int) -> usize;
    fn sndtest_paint_take(out: *mut f32) -> usize;
    fn sndtest_set_sfx(i: c_int, speed: c_uint, nch: c_int, flags: c_uint, loopstart: c_uint, length: c_uint, data: *const f32);
    fn sndtest_set_channel(i: c_int, sfx: c_int, flags: c_uint, prologic: c_int, mixspeed: f32, vol: *const f32, position: f64);
    fn sndtest_set_output(speed: c_uint, width: c_int, nch: c_int, speakers: c_int, softclip: c_int, nchannels: c_int);
    fn sndtest_set_water(under: c_int, fx: f32, frametime: f64);
    fn sndtest_channels(out: *mut u8) -> usize;
    fn sndtest_channels_restore(p: *const u8);
}
macro_rules! variants {
    ($($c:ident $r:ident ($($a:ident: $t:ty),*);)*) => { extern "C" { $(fn $c($($a: $t),*); fn $r($($a: $t),*);)* } };
}
variants! {
    C_S_MixToBuffer R_S_MixToBuffer (out: *mut c_void, frames: c_uint);
    C_S_SetUnderwaterIntensity R_S_SetUnderwaterIntensity ();
    C_sndtest_state R_sndtest_state (s: *mut f32);
    C_sndtest_set_state R_sndtest_set_state (s: *const f32);
    C_sndtest_softclip R_sndtest_softclip (p: *mut Frame, n: c_int, w: c_int, ch: c_int);
    C_sndtest_convert R_sndtest_convert (p: *mut Frame, o: *mut u8, n: c_int, w: c_int, ch: c_int);
    C_sndtest_filter R_sndtest_filter (n: c_int);
}

/// the C side is all globals
static LOCK: Mutex<()> = Mutex::new(());

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        self.u() % n
    }
    fn f(&mut self) -> f32 {
        self.u() as f32 / (1u32 << 31) as f32
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.n(v.len() as u32) as usize]
    }
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}
fn state(rust: bool) -> Vec<u32> {
    let mut s = [0f32; 11];
    unsafe { if rust { R_sndtest_state(s.as_mut_ptr()) } else { C_sndtest_state(s.as_mut_ptr()) } };
    bits(&s)
}
fn reset_state() {
    let s: [f32; 11] = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    unsafe {
        C_sndtest_set_state(s.as_ptr());
        R_sndtest_set_state(s.as_ptr());
    }
}

/// everything one S_MixToBuffer call does
#[derive(PartialEq)]
struct Run {
    out: Vec<u8>,
    paint: Vec<u32>,
    calls: Vec<c_int>,
    channels: Vec<u8>,
    state: Vec<u32>,
}
fn mix(rust: bool, frames: usize, bytes: usize, misalign: usize) -> Run {
    let mut out = vec![0xA5u8; bytes + 32 + misalign];
    let mut paint = vec![0f32; 1 << 17];
    let mut calls = vec![0; 1 << 16];
    let mut channels = vec![0u8; 1 << 16];
    unsafe {
        let p = out.as_mut_ptr().add(misalign) as *mut c_void;
        if rust { R_S_MixToBuffer(p, frames as c_uint) } else { C_S_MixToBuffer(p, frames as c_uint) };
        let n = sndtest_paint_take(paint.as_mut_ptr());
        paint.truncate(n);
        let n = sndtest_log_take(calls.as_mut_ptr());
        calls.truncate(n);
        let n = sndtest_channels(channels.as_mut_ptr());
        channels.truncate(n);
    }
    assert!(out[bytes + misalign..].iter().all(|&b| b == 0xA5), "wrote past the output");
    Run { out, paint: bits(&paint), calls, channels, state: state(rust) }
}

#[test]
fn mix_matches() {
    let _l = LOCK.lock().unwrap();
    reset_state();
    let mut r = Rng(5);
    let (mut clipped, mut wet, mut stops, mut nonzero) = (0, 0, 0, 0);
    for round in 0..6000 {
        let mut data: Vec<Vec<f32>> = vec![];
        for i in 0..8 {
            let nch = 1 + r.n(2) as usize; // the loaders take no others
            let len = match r.n(4) { 0 => r.n(6), 1 => 1 + r.n(300), _ => 1 + r.n(9000) } as usize;
            let kind = r.n(20);
            data.push((0..len * nch).map(|_| match kind {
                0 => r.pick(&[1e30, -3e38, f32::INFINITY, 0.0, -0.0, 1e-42, 0.5]),
                1 => 0.0,
                2 => (r.f() - 0.5) * 100.0,
                _ => (r.n(65536) as i32 - 32768) as f32 / 32768.0,
            }).collect());
            let loopstart = if r.n(2) == 0 { len as u32 } else { r.n(len as u32 + 2) };
            unsafe { sndtest_set_sfx(i, r.pick(&[48000, 44100, 22050, 11025, 96000]), nch as c_int, (r.n(30) == 0) as c_uint, loopstart, len as u32, data[i as usize].as_ptr()) };
        }
        let n = r.n(12) as c_int;
        let speed = r.pick(&[48000, 44100, 22050, 8000]);
        let width = r.pick(&[1, 2, 2, 4, 4]);
        // odd counts convert nothing
        let nch = r.pick(&[1, 2, 2, 4, 6, 8, 3]);
        let speakers = if r.n(8) == 0 { r.n(9) as c_int } else { nch };
        unsafe { sndtest_set_output(speed, width, nch, speakers, r.pick(&[0, 1, 2]), n) };
        for i in 0..n {
            let gain = r.pick(&[1.0, 0.3, 3.0, 1e-5, 1e-14, 0.0]);
            let vol: [f32; 8] = std::array::from_fn(|_| if r.n(6) == 0 { 0.0 } else { r.f() * gain });
            let position = match r.n(8) { 0 => 0.0, 1 => -(r.f() as f64) * 3000.0, 2 => r.n(5000) as f64, _ => r.f() as f64 * 6000.0 + r.f() as f64 / 1e6 };
            let ms = match r.n(4) { 0 | 1 => 1.0, 2 => 0.25 + r.f() * 2.0, _ => r.pick(&[0.001, 8.0, 40.0, 0.5]) };
            // positions past the end only for sounds that would have stopped: the C handles them as finished
            unsafe { sndtest_set_channel(i, r.n(9) as c_int - 1, r.pick(&[0, 0, 0, 2, 2, 8]), r.pick(&[0, 0, 1, -1]), ms, vol.as_ptr(), position) };
        }
        let mut before = vec![0u8; 1 << 16];
        unsafe { sndtest_channels(before.as_mut_ptr()) };
        if r.n(20) == 0 {
            reset_state();
        }
        let mut frametime = r.f() as f64 * 0.05;
        if r.n(50) == 0 {
            frametime = 3.0;
        }
        for call in 0..2 {
            unsafe {
                sndtest_set_water((r.n(3) != 0) as c_int, r.pick(&[1.0, 0.3, 5.0, -1.0, f32::NAN]), frametime);
                C_S_SetUnderwaterIntensity();
                R_S_SetUnderwaterIntensity();
            }
            assert_eq!(state(false), state(true), "underwater state, round {round}");
            let frames = match r.n(4) { 0 => 1 + r.n(9), 1 => 1 + r.n(5000), _ => 1 + r.n(1100) } as usize;
            let bytes = frames * (width * nch) as usize;
            let a = mix(false, frames, bytes, 0);
            let after = a.channels.clone();
            unsafe { sndtest_channels_restore(before.as_ptr()) };
            let b = mix(true, frames, bytes, 0);
            let what = format!("round {round} call {call}: {frames} frames, width {width}, {nch} channels, {speakers} speakers");
            assert!(a.calls == b.calls, "calls, {what}");
            assert!(a.channels == b.channels, "channels, {what}");
            if let Some(i) = a.paint.iter().zip(&b.paint).position(|(x, y)| x != y) {
                panic!("paint buffer at frame {} speaker {}: {:x} {:x}, {what}", i / 8, i % 8, a.paint[i], b.paint[i]);
            }
            assert!(a.out == b.out, "output, {what}");
            assert!(a.state == b.state, "state {:x?} {:x?}, {what}", a.state, b.state);
            clipped += (f32::from_bits(a.state[0]) > 1.0) as u32;
            wet += (a.state[1] != 0) as u32;
            stops += a.calls.contains(&-1) as u32;
            nonzero += a.paint.iter().any(|&x| x != 0) as u32;
            before = after;
        }
        // positions may be anywhere now, so the state of both sides is the same but the limiter may hold infinity
        if state(false)[..].iter().any(|&b| !f32::from_bits(b).is_finite()) {
            reset_state();
        }
    }
    assert!(clipped > 1000 && wet > 1000 && stops > 500 && nonzero > 6000, "clipped {clipped} wet {wet} stops {stops} nonzero {nonzero}");
}

/// The limiter, filter and conversion alone, on values up to infinity and NaN and around every limit
#[test]
fn output_extremes_match() {
    let _l = LOCK.lock().unwrap();
    let mut r = Rng(77);
    for round in 0..20000 {
        let n = r.n(40) as usize;
        let kind = r.n(4);
        let paint: Vec<Frame> = (0..n).map(|_| std::array::from_fn(|_| match kind {
            0 => (r.f() - 0.5) * 2.2,
            1 => f32::from_bits(r.u() << 1 | r.n(2)),
            // around the clipping points and the int limits after scaling
            2 => {
                let x = r.pick(&[1.0f32, 32767.0 / 32768.0, 127.0 / 128.0, 65536.0, 16777216.0, 131072.0, 33554432.0, 0.0]);
                let x = f32::from_bits((x.to_bits() as i32 + r.n(5) as i32 - 2).max(0) as u32);
                if r.n(2) == 0 { -x } else { x }
            }
            _ => r.pick(&[0.0, -0.0, 0.1, -0.7, 1.5, -2.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY]),
        })).collect();
        let width = r.pick(&[1, 2, 4]);
        let nch = r.n(9) as c_int;
        let speed = r.pick(&[48000, 8000, 100, 1]);
        unsafe { sndtest_set_output(speed, width, nch, nch, 2, 0) };
        let mut s: [f32; 11] = std::array::from_fn(|_| r.f() * 2.0);
        s[0] = r.pick(&[0.0, 1.0, 1.7, 100.0, f32::INFINITY]);
        let (mut a, mut b) = (paint.clone(), paint.clone());
        // off by one byte: the C's loads and stores don't care on x86, the Rust must not either
        let (mut oa, mut ob) = (vec![7u8; n * 32 + 16], vec![7u8; n * 32 + 16]);
        let off = r.n(2) as usize;
        unsafe {
            C_sndtest_set_state(s.as_ptr());
            R_sndtest_set_state(s.as_ptr());
            // the conversion of the raw values, then of the limited ones
            C_sndtest_convert(a.as_mut_ptr(), oa.as_mut_ptr(), n as c_int, width, nch);
            R_sndtest_convert(b.as_mut_ptr(), ob.as_mut_ptr().add(off), n as c_int, width, nch);
            assert!(oa[..n * 32] == ob[off..off + n * 32], "convert, round {round}: {n} frames, width {width}, {nch} channels");
            C_sndtest_softclip(a.as_mut_ptr(), n as c_int, width, nch);
            R_sndtest_softclip(b.as_mut_ptr(), n as c_int, width, nch);
        }
        assert_eq!(bits(a.as_flattened()), bits(b.as_flattened()), "softclip, round {round}: {nch} channels");
        assert_eq!(state(false), state(true), "softclip level, round {round}");
    }
}

/// inputs the mixer never passes: nothing may be read or written outside the buffers
#[test]
fn malformed_is_ignored() {
    let vol = [1.0f32; 8];
    let fetch = [1.0f32; 16];
    let mut paint = [[0.0f32; 8]; 8];
    let mut go = |count, frames, ch, frac, step| unsafe { xrs::sndmix::xrs_snd_mix(paint.as_mut_ptr(), count, fetch.as_ptr(), frames, ch, &vol, true, frac, step) };
    go(8, 8, 1, 0, 0x10000); // the last frame would need a ninth
    go(8, 8, 2, 0, 0x10000);
    go(8, 8, 1, 0, -1);
    go(8, 8, 1, 0, c_int::MAX);
    go(8, 8, 1, 0x10000, 0);
    go(8, 0, 1, 0, 0);
    go(-1, 8, 1, 0, 0);
    go(0, 8, 1, 0, 0);
    go(8, 5, 3, 0, 0);
    assert!(paint.as_flattened().iter().all(|&x| x == 0.0));
    unsafe { xrs::sndmix::xrs_snd_mix(paint.as_mut_ptr(), 7, fetch.as_ptr(), 8, 1, &vol, true, 0, 0x10000) };
    assert!(paint[6][7] == 1.0 && paint[7][0] == 0.0);
}

/// cargo test ... -- --ignored --nocapture --test-threads 1
#[test]
#[ignore]
fn bench() {
    let _l = LOCK.lock().unwrap();
    let mut r = Rng(9);
    let frames = 1024usize;
    let best = |f: &mut dyn FnMut()| {
        let mut best = f64::MAX;
        for _ in 0..300 {
            let t = std::time::Instant::now();
            for _ in 0..10 {
                f();
            }
            best = best.min(t.elapsed().as_nanos() as f64 / 10.0);
        }
        best
    };
    let show = |what: &str, c: f64, rust: f64| println!("{what:44} C {c:8.0} ns  Rust {rust:8.0} ns  {:.2}x", c / rust);
    let mut out = vec![0u8; frames * 32];
    let o = out.as_mut_ptr() as *mut c_void;
    let data: Vec<f32> = (0..200_000).map(|_| (r.f() - 0.5) * 0.2).collect();
    let vol: [f32; 8] = std::array::from_fn(|_| 0.1 + r.f() * 0.1);
    for (speakers, name) in [(2, "stereo out"), (8, "7.1 out")] {
        for nch in [1, 2] {
            for (rate, rname) in [(48000, "same rate"), (44100, "resampled")] {
                unsafe {
                    sndtest_set_sfx(0, rate, nch, 0, 0, 100_000, data.as_ptr());
                    sndtest_set_output(48000, 2, speakers, speakers, 0, 16);
                    for i in 0..16 {
                        sndtest_set_channel(i, 0, 2, 0, 1.0, vol.as_ptr(), i as f64 * 100.3);
                    }
                }
                let mut drain = vec![0f32; 1 << 17];
                let mut log = vec![0; 1 << 16];
                let mut go = |rust: bool| best(&mut || unsafe {
                    if rust { R_S_MixToBuffer(o, frames as c_uint) } else { C_S_MixToBuffer(o, frames as c_uint) };
                    sndtest_log_take(log.as_mut_ptr());
                    sndtest_paint_take(drain.as_mut_ptr());
                });
                let (c, rust) = (go(false), go(true));
                show(&format!("S_MixToBuffer 16 {} sounds, {rname}, {name}", if nch == 1 { "mono" } else { "stereo" }), c, rust);
            }
        }
    }
    let mut paint: Vec<Frame> = (0..frames).map(|_| std::array::from_fn(|_| (r.f() - 0.5) * 1.5)).collect();
    let p = paint.as_mut_ptr();
    for nch in [1, 2, 4, 6, 8] {
        for width in [1, 2, 4] {
            let c = best(&mut || unsafe { C_sndtest_convert(p, o as *mut u8, frames as c_int, width, nch) });
            let rust = best(&mut || unsafe { R_sndtest_convert(p, o as *mut u8, frames as c_int, width, nch) });
            show(&format!("convert to width {width}, {nch} channels"), c, rust);
        }
        unsafe { sndtest_set_output(48000, 2, nch, nch, 1, 0) };
        let c = best(&mut || unsafe { C_sndtest_softclip(p, frames as c_int, 2, nch) });
        let rust = best(&mut || unsafe { R_sndtest_softclip(p, frames as c_int, 2, nch) });
        show(&format!("limiter, {nch} channels"), c, rust);
    }
    let s = [1.0f32, 1.0, 0.08, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1];
    unsafe {
        C_sndtest_set_state(s.as_ptr());
        R_sndtest_set_state(s.as_ptr());
    }
    let c = best(&mut || unsafe { C_sndtest_filter(frames as c_int) });
    let rust = best(&mut || unsafe { R_sndtest_filter(frames as c_int) });
    show("underwater filter", c, rust);
    reset_state();
}
