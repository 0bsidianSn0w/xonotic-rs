// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_screen.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! net_graph: the bytes and times of the last 256 packets.

use super::bound;
use crate::sys::dp_font_t;
use crate::v4::c_int as to_int;
use core::f64::consts::PI;
use core::ffi::{c_char, c_int};
use std::io::Write;

const PACKETS: usize = 256;
const LOST: c_int = -1;
const CHOKED: c_int = -2;

/// `netgraphitem_t`
#[repr(C)]
pub struct Item {
    time: f64,
    reliable: c_int,
    unreliable: c_int,
    ack: c_int,
    cleartime: f64,
}
const _: () = assert!(size_of::<Item>() == 32);

type Line = unsafe extern "C" fn(width: f32, x1: f32, y1: f32, x2: f32, y2: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int);
type Text = unsafe extern "C" fn(x: f32, y: f32, text: *const c_char, len: usize, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int, color: *mut c_int, ignorecodes: bool, font: *const dp_font_t) -> f32;

/// `xrs_netgraph_t`: where and how to draw it
#[repr(C)]
pub struct Graph {
    line: Line,
    text: Text,
    font: *const dp_font_t,
    label: *const c_char,
    now: f64,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    /// height of a byte
    scale: f32,
    /// bytes per second (rate)
    limit: c_int,
    textsize: f32,
}

/// One packet's heights in the graph: lost, over the rate, the unreliable, reliable and ack bytes under each other,
/// and the time until more may be sent
fn heights(items: &[Item; PACKETS], i: usize, scale: f32, limit: c_int) -> [f32; 6] {
    let (p, before) = (&items[i], &items[(i + PACKETS - 1) % PACKETS]);
    let mut h = [1.0f32; 6];
    match p.unreliable {
        LOST => h[0] = 0.0,
        CHOKED => h[1] = 0.9,
        _ => {
            if p.time >= before.time && bytes(p) as f64 >= limit as f64 * (p.time - before.time) {
                h[1] = 0.98;
            }
            h[2] = 1.0 - p.unreliable as f32 * scale;
            h[3] = h[2] - p.reliable as f32 * scale;
            h[4] = h[3] - p.ack as f32 * scale;
        }
    }
    if p.cleartime >= 0.0 {
        h[5] = (0.5 + 0.5 * (2.0 / PI) * ((PI / 2.0) * (p.cleartime - p.time)).atan()) as f32;
    }
    h.map(|v| bound(0.0, v, 1.0))
}

fn bytes(p: &Item) -> c_int {
    p.unreliable.wrapping_add(p.reliable).wrapping_add(p.ack)
}

/// SCR_DrawNetGraph_DrawGraph, after its background. The C works out all packets' heights; only those of the last 4
/// seconds are on the graph.
///
/// # Safety
/// `g` filled in, `items` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_screen_netgraph(g: *const Graph, items: *const [Item; PACKETS]) {
    /// which height, and its color; in the order they are drawn
    const LINES: [(usize, [f32; 3]); 6] = [(1, [1.0, 1.0, 1.0]), (0, [1.0, 0.0, 0.0]), (4, [0.0, 1.0, 0.0]), (3, [1.0, 1.0, 1.0]), (2, [1.0, 0.5, 0.0]), (5, [0.0, 0.0, 1.0])];
    let (g, items) = (&*g, &*items);
    let mut total: c_int = 0;
    for p in items {
        if p.unreliable != LOST && p.unreliable != CHOKED && g.now - p.time < 1.0 {
            total = total.wrapping_add(bytes(p));
        }
    }
    let (gx, gy, gw, gh) = (g.x as f32, g.y as f32, g.width as f32, g.height as f32);
    let at = |i: usize| (1.0 - 0.25 * (g.now - items[i].time)) as f32;
    // the packet whose heights are in `a`
    let (mut known, mut a) = (PACKETS, [0.0; 6]);
    for i in 0..PACKETS {
        let next = (i + 1) % PACKETS;
        let (from, to) = (at(i), at(next));
        if from < 0.0 || to > 1.0 || to < from {
            continue;
        }
        if known != i {
            a = heights(items, i, g.scale, g.limit);
        }
        let b = heights(items, next, g.scale, g.limit);
        for (h, [red, green, blue]) in LINES {
            (g.line)(1.0, gx + gw * from, gy + gh * a[h], gx + gw * to, gy + gh * b[h], red, green, blue, 1.0, 0);
        }
        (known, a) = (next, b);
    }
    let mut number = [0u8; 16];
    let _ = write!(&mut number[..15], "{total}");
    let mut y = g.y.wrapping_add(g.height);
    for text in [g.label, number.as_ptr().cast()] {
        (g.text)(gx, y as f32, text, 0, g.textsize, g.textsize, 1.0, 1.0, 1.0, 1.0, 0, core::ptr::null_mut(), false, g.font);
        y = to_int(y as f32 + g.textsize);
    }
}
