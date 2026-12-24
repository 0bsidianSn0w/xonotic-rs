// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_demo.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Demo files: a line with the CD track, then for every message its length, the view angles and the bytes. Lengths with
//! the high bit are messages of the client to the server, which some engines record. Also the statistics of timedemo.
//!
//! Demos are shared between players, so a file is no more trusted than a server.

use super::engine::*;
use super::env::SIGNONS;
use crate::sys::{client_state_t, sizebuf_t};
use core::ffi::{c_int, c_void};

/// DEMOMSG_CLIENT_TO_SERVER
const CLIENT_TO_SERVER: u32 = 0x80000000;
const SEEK_CUR: c_int = 1;

/// The part of client_static_t that timedemo counts in (td_starttime and on; cl_demo.c asserts the layout)
#[repr(C)]
pub struct TimeDemo {
    pub starttime: f64,
    pub frames: c_int,
    pub nexttime: f64,
    pub onesecondframes: f64,
    pub realtime: f64,
    pub minfps: f64,
    pub maxfps: f64,
    pub avgfps: f64,
    pub avgcount: c_int,
}

/// xrs_cldemo_t of cl_demo.c
#[repr(C)]
pub struct Env {
    cl: *mut client_state_t,
    message: *mut sizebuf_t,
    realtime: *const f64,
    file: *const *mut c_void,
    playback: *const bool,
    paused: *const bool,
    timedemo: *const bool,
    signon: *const c_int,
    td: *mut TimeDemo,
}

/// CL_WriteDemoMessage
///
/// # Safety
/// `file` is open for writing; `message` holds cursize bytes; `angles` points to 3 floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_demo_write(file: *mut c_void, message: *const sizebuf_t, angles: *const [f32; 3]) {
    let size = (*message).cursize;
    let mut head = [0; 16];
    head[..4].copy_from_slice(&size.to_le_bytes());
    for (to, angle) in head[4..].chunks_exact_mut(4).zip(*angles) {
        to.copy_from_slice(&angle.to_le_bytes());
    }
    FS_Write(file, head.as_ptr() as *const c_void, head.len());
    FS_Write(file, (*message).data as *const c_void, size as usize);
}

impl TimeDemo {
    /// a frame begins
    fn frame(&mut self, time: f64, realtime: f64) {
        self.frames = self.frames.wrapping_add(1);
        self.onesecondframes += 1.0;
        // The first official frame: from here on it counts. The time of the one before has all the loading in it.
        if self.frames == 0 {
            self.starttime = realtime;
            self.nexttime = time + 1.0;
            self.realtime = realtime;
            self.onesecondframes = 0.0;
            self.minfps = 0.0;
            self.maxfps = 0.0;
            self.avgfps = 0.0;
            self.avgcount = 0;
        }
        if time >= self.nexttime {
            let fps = self.onesecondframes / (realtime - self.realtime);
            if self.avgcount == 0 {
                self.minfps = fps;
                self.maxfps = fps;
            }
            self.realtime = realtime;
            // (min and max of mathlib.h)
            self.minfps = if self.minfps < fps { self.minfps } else { fps };
            self.maxfps = if self.maxfps > fps { self.maxfps } else { fps };
            self.avgfps += fps;
            self.avgcount += 1;
            self.onesecondframes = 0.0;
            self.nexttime += 1.0;
        }
    }
}

/// CL_ReadDemoMessage: reads and parses messages until cl.time is reached (one per frame in a timedemo)
///
/// # Safety
/// `d` is cl_demo.c's table, all of it valid; the file is open during playback.
#[no_mangle]
pub unsafe extern "C" fn xrs_demo_read(d: *const Env) {
    let d = &*d;
    let (cl, message) = (d.cl, d.message);
    if !*d.playback || *d.paused {
        return;
    }
    loop {
        // always read on until fully connected
        if *d.signon == SIGNONS {
            if *d.timedemo {
                (*d.td).frame((*cl).time, *d.realtime);
            } else if (*cl).time < (*cl).mtime[0] {
                return; // don't need another message yet
            }
        }
        // At signon 1 cl_begindownloads starts the world and the CSQC, which may be needed to parse the next message.
        // That is delayed if curl must load the map first.
        if *d.signon == 1 && (*cl).loadcsqc {
            return;
        }

        let mut head = [0u8; 16];
        let got = FS_Read(*d.file, head.as_mut_ptr() as *mut c_void, head.len());
        let word = |i: usize| [head[4 * i], head[4 * i + 1], head[4 * i + 2], head[4 * i + 3]];
        let size = u32::from_le_bytes(word(0));
        if got >= 4 && size & CLIENT_TO_SERVER != 0 {
            // From the client to the server: skip it. If the file is shorter, that fails and reading goes on here.
            if FS_Seek(*d.file, 12 + (size & !CLIENT_TO_SERVER) as i64 - (got - 4), SEEK_CUR) != 0 {
                FS_Seek(*d.file, 4 - got, SEEK_CUR);
            }
            continue;
        }
        if got >= 4 && size as i64 > (*message).maxsize as i64 {
            (*message).cursize = size as c_int;
            CL_DisconnectEx(false, c"Demo message (%i) > cl_message.maxsize (%i)".as_ptr(), size as c_int, (*message).maxsize);
            (*message).cursize = 0;
            return;
        }
        (*cl).mviewangles[1] = (*cl).mviewangles[0];
        if got >= 4 {
            (*message).cursize = size as c_int;
        }
        // The end. The C went on with the size of the last message, and never stopped if that was 0 or had been from
        // the client to the server.
        if got < 16 {
            return CL_Disconnect();
        }
        (*cl).mviewangles[0] = [1, 2, 3].map(|i| f32::from_le_bytes(word(i)));
        if FS_Read(*d.file, (*message).data as *mut c_void, size as usize) != size as i64 {
            return CL_Disconnect();
        }
        (*message).readcount = 0;
        (*message).badread = false;
        CL_ParseServerMessage();
        if *d.signon != SIGNONS {
            // at once, if there is svc_stufftext in the demo before the connection stands
            xrs_clcb_execute();
        }
        // it may have had an svc_disconnect
        if !*d.playback || *d.timedemo {
            return;
        }
    }
}

/// The CD track at the start of a demo: digits, and a - anywhere among them. Anything else counts as a strange digit, as
/// in the C (which looked for the line's end for ever in a file without one).
///
/// # Safety
/// `file` is open for reading.
#[no_mangle]
pub unsafe extern "C" fn xrs_demo_track(file: *mut c_void) -> c_int {
    let mut track: c_int = 0;
    let mut negative = false;
    loop {
        match FS_Getc(file) {
            -1 | 0x0a => break,
            0x2d => negative = true,
            c => track = track.wrapping_mul(10).wrapping_add(c - 0x30),
        }
    }
    if negative { track.wrapping_neg() } else { track }
}

/// CL_PasteDemo: where the messages start in a demo in memory, behind the line with the CD track
///
/// # Safety
/// `data` holds `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_demo_messages(data: *const u8, size: i64) -> i64 {
    let data = core::slice::from_raw_parts(data, size.max(0) as usize);
    data.iter().position(|&c| c == b'\n').map_or(size, |i| i as i64 + 1)
}

/// benchmarkhistory_t: the result of one run
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Run {
    pub frames: c_int,
    pub time: f64,
    pub totalfpsavg: f64,
    pub fpsmin: f64,
    pub fpsavg: f64,
    pub fpsmax: f64,
}

/// the numbers of a run besides the frames, in the order of the struct
const FIELDS: [fn(&mut Run) -> &mut f64; 5] = [|r| &mut r.time, |r| &mut r.totalfpsavg, |r| &mut r.fpsmin, |r| &mut r.fpsavg, |r| &mut r.fpsmax];

/// The worst, the median and the best of each number, on its own. Changes the order of the runs. `runs` isn't empty.
pub fn summary(runs: &mut [Run]) -> [Run; 3] {
    let n = runs.len();
    let (low, high) = ((n - 1) / 2, n / 2);
    let [mut worst, mut median, mut best] = [runs[0]; 3];
    for r in runs.iter() {
        worst.frames = worst.frames.min(r.frames);
        best.frames = best.frames.max(r.frames);
    }
    // (negative ones, of a demo that didn't start, came last in the C)
    runs.sort_unstable_by_key(|r| r.frames as u32);
    median.frames = if n % 2 == 1 { runs[low].frames } else { runs[low].frames.wrapping_add(runs[high].frames) / 2 };
    for (i, field) in FIELDS.into_iter().enumerate() {
        runs.sort_unstable_by(|a, b| field(&mut { *a }).total_cmp(field(&mut { *b })));
        let mut at = |i: usize| *field(&mut runs[i]);
        let (first, last) = (at(0), at(n - 1));
        *field(&mut median) = if n % 2 == 1 { at(low) } else { (at(low) + at(high)) / 2.0 };
        // a long time is bad, the others are frames per second
        let (bad, good) = if i == 0 { (last, first) } else { (first, last) };
        *field(&mut worst) = bad;
        *field(&mut best) = good;
    }
    [worst, median, best]
}

/// `summary` for CL_FinishTimeDemo
///
/// # Safety
/// `runs` points to `count` (at least 1) runs, `out` to 3.
#[no_mangle]
pub unsafe extern "C" fn xrs_demo_summary(runs: *mut Run, count: c_int, out: *mut [Run; 3]) {
    out.write(summary(core::slice::from_raw_parts_mut(runs, count as usize)));
}
