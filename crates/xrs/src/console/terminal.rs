// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/console.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! A complete line for the terminal: characters of the graphical font become ASCII, color codes become ANSI or RGB escape
//! sequences or go away.

use super::print::{PrintEnv, LINE};
use super::sanitize::{color_code, QFONT};
use crate::utf8::getchar_macro;
use crate::vmstr::find_either;
use core::ffi::{c_char, c_int};

/// room for the escapes: the worst case is two bytes (^1) that become 21
pub const OUT: usize = LINE * 11;

/// The quake color ('0' to '7') that is closest to an RGB color: by saturation and value black or white, else by hue
pub fn nearest_color(r: u8, g: u8, b: u8) -> u8 {
    // the C's mix of float variables and double constants
    let f = |c: u8| (c as f32 as f64 / 255.0) as f32;
    let (r, g, b) = (f(r), f(g), f(b));
    let (gb_min, gb_max) = (if g < b { g } else { b }, if g > b { g } else { b });
    let (min, max) = (if r < gb_min { r } else { gb_min }, if r > gb_max { r } else { gb_max });
    let s = if max == min { 0.0 } else { (1.0 - (min / max) as f64) as f32 };
    if (s as f64) < 0.2 {
        return if (max as f64) < 0.5 { b'0' } else { b'7' };
    }
    let hue = |d: f32, base: f64| (60.0 * d as f64 / (max - min) as f64 + base) as i32;
    let h = if max == r {
        hue(g - b, 0.0) % 360
    } else if max == g {
        hue(b - r, 120.0)
    } else {
        hue(r - g, 240.0)
    };
    match h {
        ..=35 => b'1',
        36..=79 => b'3',
        80..=149 => b'2',
        150..=199 => b'5',
        200..=269 => b'4',
        270..=329 => b'6',
        _ => b'1',
    }
}

/// an output buffer that drops what doesn't fit (nothing does with buffers of OUT bytes)
struct Escapes<'a> {
    out: &'a mut [u8],
    len: usize,
    /// what the terminal is set to: 0 to 8, or an RGB color with bit 30 set
    last: c_int,
}

impl Escapes<'_> {
    #[inline]
    fn put(&mut self, s: &[u8]) {
        if let Some(to) = self.out.get_mut(self.len..self.len + s.len()) {
            to.copy_from_slice(s);
            self.len += s.len();
        }
    }
    fn change(&mut self, to: c_int, s: &[u8]) {
        if self.last != to {
            self.last = to;
            self.put(s);
        }
    }
    fn rgb(&mut self, mut rgb: [u8; 3], env: &PrintEnv) {
        let color = (rgb[0] as c_int) << 16 | (rgb[1] as c_int) << 8 | rgb[2] as c_int | 0x40000000;
        if self.last == color {
            return;
        }
        self.last = color;
        let brightness = env.brightness * 255.0;
        for c in &mut rgb {
            let v = *c as f32 * env.contrast + brightness;
            // bound(): NaN gives 0
            *c = if v >= 0.0 { if v < 255.0 { v as u8 } else { 255 } } else { 0 };
        }
        self.put(if env.colortranslation == 2 { b"\x1b[1;38;2" } else { b"\x1b[0;38;2" });
        for c in rgb {
            let digits = [b';', b'0' + c / 100, b'0' + c / 10 % 10, b'0' + c % 10];
            self.put(b";");
            self.put(&digits[if c > 99 { 1 } else if c > 9 { 2 } else { 3 }..]);
        }
        self.put(b"m");
    }
}

/// Color codes to escapes: to the nearest ANSI color (1), ANSI and RGB (2) or everything to RGB (3). Returns the length.
pub fn escapes(line: &[u8], env: &PrintEnv, colors: &[[f32; 4]; 10], out: &mut [u8]) -> usize {
    let mode = env.colortranslation;
    let mut o = Escapes { out, len: 0, last: 0 };
    let mut s = line;
    while let Some(k) = find_either(s, b'^', b'\n') {
        o.put(&s[..k]);
        s = &s[k..];
        if s[0] == b'\n' {
            o.change(0, b"\x1b[m");
            o.put(b"\n");
            s = &s[1..];
            continue;
        }
        let n = color_code(s);
        let color = match n {
            5 => {
                let hex = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8 * 17;
                let rgb = [hex(s[2]), hex(s[3]), hex(s[4])];
                if mode > 1 {
                    o.rgb(rgb, env);
                    s = &s[5..];
                    continue;
                }
                nearest_color(rgb[0], rgb[1], rgb[2])
            }
            2 => {
                if mode == 3 {
                    let c = &colors[(s[1] - b'0') as usize];
                    let scale = 255.0 * c[3];
                    o.rgb([(c[0] * scale) as u8, (c[1] * scale) as u8, (c[2] * scale) as u8], env);
                    s = &s[2..];
                    continue;
                }
                s[1]
            }
            _ => {
                o.put(b"^");
                s = &s[if s.get(1) == Some(&b'^') { 2 } else { 1 }..];
                continue;
            }
        };
        s = &s[n..];
        match color {
            b'1' => o.change(1, b"\x1b[1;31m"),
            b'2' => o.change(2, b"\x1b[1;32m"),
            b'3' => o.change(3, b"\x1b[1;33m"),
            b'4' => o.change(4, b"\x1b[1;34m"),
            b'5' => o.change(5, b"\x1b[1;36m"),
            b'6' => o.change(6, b"\x1b[1;35m"),
            b'8' | b'9' => o.change(8, b"\x1b[0;1m"),
            _ => o.change(0, b"\x1b[m"),
        }
    }
    o.put(s);
    o.change(0, b"\x1b[m");
    o.len
}

/// Color codes removed. Returns the length.
pub fn strip(line: &[u8], out: &mut [u8]) -> usize {
    let mut o = Escapes { out, len: 0, last: 0 };
    let mut s = line;
    while let Some(k) = find_either(s, b'^', b'^') {
        o.put(&s[..k]);
        s = &s[k..];
        let n = color_code(s);
        if n == 0 {
            o.put(b"^");
        }
        s = &s[if n != 0 { n } else if s.get(1) == Some(&b'^') { 2 } else { 1 }..];
    }
    o.put(s);
    o.len
}

/// Replaces characters of the graphical font (U+E000 to U+E0FF, or bytes without utf8_enable) by ASCII, in place, and
/// returns the new length. Broken UTF-8 in front of a replaced character goes away with it. The bytes behind the
/// shorter text matter: sys_colortranslation -1 writes them out, so they are moved exactly as the C moves them.
///
/// # Safety
/// `line` is NUL-terminated after `len` bytes and writable.
pub unsafe fn translate(line: *mut u8, mut len: usize) -> usize {
    let utf8 = crate::utf8::enabled();
    let mut i = 0;
    if utf8 {
        // ASCII stands for itself
        i = core::slice::from_raw_parts(line, len).iter().position(|c| *c >= 0x80).unwrap_or(len);
    }
    while i < len {
        let p = line.add(i);
        let mut end = p as *const c_char;
        let ch = getchar_macro(p as *const c_char, &mut end);
        let n = end.offset_from(p as *const c_char) as usize;
        if (0xe000..=0xe0ff).contains(&ch) && QFONT[(ch - 0xe000) as usize] >= 0x20 {
            *p = QFONT[(ch - 0xe000) as usize];
            if n > 1 {
                core::ptr::copy(end as *const u8, p.add(1), len - i - n + 1);
                len -= n - 1;
            }
            i += 1;
        } else {
            i += n.max(1);
        }
    }
    len
}
