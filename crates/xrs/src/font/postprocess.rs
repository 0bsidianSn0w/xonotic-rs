// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Rudolf Polzer (divVerent), Wolfgang Bumiller (Blub\0) and Ashley Rose Hale (LadyHavoc)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/ft2.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Font sizes: which loaded size a text gets, and setting the size of a FreeType face.
//! Font_Postprocess: draws the outline, shadow and blur of a glyph below it.
//!
//! The outline is the glyph's alpha grown by a disk (for each pixel the highest alpha around it, weighted by the disk);
//! it is blurred in both directions and then put behind the glyph. The C goes over the whole kernel for each pixel, here
//! each kernel entry goes over a whole row. All sums and maxima fit 16 bits (see `add_scaled`), so the compiler makes
//! that eight pixels at a time.

use super::types::{c_int64, BYTES_PER_PIXEL};
use crate::sys::ft2_settings_t;

/// POSTPROCESS_MAXRADIUS
const R: usize = 8;
const KERNEL: usize = 2 * R + 1;

/// how many pixels are added on each side of a glyph
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Padding {
    pub l: usize,
    pub r: usize,
    pub t: usize,
    pub b: usize,
}

/// font_postprocess_t: the kernels for the settings used last, and the working memory
pub struct Postprocess {
    /// false until the first use
    ready: bool,
    blur: f32,
    outline: f32,
    shadowx: f32,
    shadowy: f32,
    shadowz: f32,
    pub padding: Padding,
    outline_padding: Padding,
    /// of the blur, on the left and top
    blur_lt: usize,
    /// of the blur, on the right and bottom
    blur_rb: usize,
    circle: [[u8; KERNEL]; KERNEL],
    gauss: [u8; KERNEL],
    /// The C's two buffers in one: the outline from 0, the horizontally blurred outline from `second`.
    buf: Vec<u8>,
    second: usize,
    /// alpha of the glyph
    alpha: Vec<u8>,
    /// a row of sums or maxima
    row: Vec<u16>,
}

impl Default for Postprocess {
    fn default() -> Self {
        Self::new()
    }
}

/// `bound(0, ceil(f), 8)`
fn radius(f: f32) -> usize {
    // NaN gives 0
    (f as f64).ceil().clamp(0.0, R as f64) as usize
}

impl Postprocess {
    pub const fn new() -> Self {
        Postprocess {
            ready: false,
            blur: 0.0,
            outline: 0.0,
            shadowx: 0.0,
            shadowy: 0.0,
            shadowz: 0.0,
            padding: Padding { l: 0, r: 0, t: 0, b: 0 },
            outline_padding: Padding { l: 0, r: 0, t: 0, b: 0 },
            blur_lt: 0,
            blur_rb: 0,
            circle: [[0; KERNEL]; KERNEL],
            gauss: [0; KERNEL],
            buf: Vec::new(),
            second: 0,
            alpha: Vec::new(),
            row: Vec::new(),
        }
    }

    /// Font_Postprocess_Update: the kernels for these settings, and buffers for a glyph of `w` * `h`
    pub fn update(&mut self, s: &ft2_settings_t, w: usize, h: usize) {
        let need_gauss = !self.ready || self.blur != s.blur || self.shadowz != s.shadowz;
        let need_circle = !self.ready || self.outline != s.outline || self.shadowx != s.shadowx || self.shadowy != s.shadowy;
        if need_gauss || need_circle {
            (self.blur, self.outline, self.shadowx, self.shadowy, self.shadowz) = (s.blur, s.outline, s.shadowx, s.shadowy, s.shadowz);
            let o = Padding { l: radius(s.outline - s.shadowx), r: radius(s.outline + s.shadowx), t: radius(s.outline - s.shadowy), b: radius(s.outline + s.shadowy) };
            self.outline_padding = o;
            self.blur_lt = radius(s.blur - s.shadowz);
            self.blur_rb = radius(s.blur + s.shadowz);
            self.padding = Padding { l: self.blur_lt + o.l, r: self.blur_rb + o.r, t: self.blur_lt + o.t, b: self.blur_rb + o.b };
        }
        if need_gauss {
            self.gauss = self.gauss_table();
        }
        if need_circle {
            self.circle = self.circle_table();
        }

        let needed = (w + self.padding.l + self.padding.r) * (h + self.padding.t + self.padding.b);
        if !self.ready || self.buf.len() < needed * 2 {
            // Like the C, only a new buffer gets a new `second`: see `process`.
            self.buf.clear();
            self.buf.resize(needed * 4, 0);
            self.second = needed;
        }
        self.ready |= needed > 0;
    }

    fn gauss_table(&self) -> [u8; KERNEL] {
        let at = |i: usize| i as i32 - R as i32;
        let table: [f32; KERNEL] = core::array::from_fn(|i| {
            let x = at(i) as f32 + self.shadowz;
            if self.blur > 0.0 {
                (-(x as f64 * x as f64) / (self.blur * self.blur * 2.0) as f64).exp() as f32
            } else {
                ((x as f64 + 0.5).floor() == 0.0) as i32 as f32
            }
        });
        let mut sum = 0.0f32;
        for v in &table[R - self.blur_rb..=R + self.blur_lt] {
            sum += v;
        }
        table.map(|v| c_int64(((v / sum * 255.0) as f64 + 0.5).floor()) as u8)
    }

    fn circle_table(&self) -> [[u8; KERNEL]; KERNEL] {
        let square = |i: usize, shadow: f32| {
            let d = ((i as i32 - R as i32) as f32 + shadow) as f64;
            d * d
        };
        core::array::from_fn(|y| {
            core::array::from_fn(|x| {
                let d = ((self.outline + 1.0) as f64 - (square(x, self.shadowx) + square(y, self.shadowy)).sqrt()) as f32;
                if d >= 1.0 {
                    255
                } else if d <= 0.0 {
                    0
                } else {
                    c_int64(((d * 255.0) as f64 + 0.5).floor()) as u8
                }
            })
        })
    }

    /// Font_Postprocess with an image: `image` is RGBA, a row is `pitch` bytes, and the glyph's first pixel is at byte
    /// `base`. The padding around the glyph is drawn on too. What would be outside the image is skipped: glyphs bigger
    /// than their cell, from broken fonts, where the C writes past the end.
    pub fn process(&mut self, s: &ft2_settings_t, image: &mut [u8], base: usize, pitch: usize, w: usize, h: usize) {
        self.update(s, w, h);
        let any = self.outline > 0.0 || self.blur > 0.0 || self.shadowx != 0.0 || self.shadowy != 0.0 || self.shadowz != 0.0;
        if !any || w == 0 || h == 0 {
            return;
        }
        self.read_alpha(image, base, pitch, w, h);
        if self.alpha.iter().all(|&a| a == 0) {
            // an empty glyph stays empty
            return;
        }

        let width = w + self.padding.l + self.padding.r;
        let size = width * (h + self.padding.t + self.padding.b);
        self.grow(w, h, width);
        if self.blur > 0.0 || self.shadowz != 0.0 {
            if self.second >= size {
                self.blur(width, size);
            } else {
                self.blur_overlapping(width, size);
            }
        }

        for (y, outline) in self.buf[..size].chunks_exact(width).enumerate() {
            let start = (base + y * pitch).checked_sub(self.padding.t * pitch + self.padding.l * BYTES_PER_PIXEL);
            if let Some(row) = start.and_then(|i| image.get_mut(i..)) {
                paste_below(row, outline);
            }
        }
    }

    /// The alpha has to be read from the image and not from the glyph's bitmap: the bitmap can be cut off, and a glyph
    /// bigger than its cell overlaps others.
    fn read_alpha(&mut self, image: &[u8], base: usize, pitch: usize, w: usize, h: usize) {
        self.alpha.clear();
        self.alpha.resize(w * h, 0);
        for (y, row) in self.alpha.chunks_exact_mut(w).enumerate() {
            for (a, p) in row.iter_mut().zip(image.get(base + y * pitch..).unwrap_or(&[]).chunks_exact(BYTES_PER_PIXEL)) {
                *a = p[3];
            }
        }
    }

    /// the outline from the glyph's alpha
    fn grow(&mut self, w: usize, h: usize, width: usize) {
        let o = self.outline_padding;
        self.row.clear();
        self.row.resize(width, 0);
        for (by, out) in self.buf.chunks_exact_mut(width).take(h + self.padding.t + self.padding.b).enumerate() {
            self.row.fill(0);
            // kernel row R + my sees glyph row y + my, where y = by - padding.t
            for ky in R - o.b..=R + o.t {
                let Some(y) = (by + ky).checked_sub(self.padding.t + R).filter(|&y| y < h) else { continue };
                let alpha = &self.alpha[y * w..][..w];
                for kx in R - o.r..=R + o.l {
                    let weight = self.circle[ky][kx] as u16;
                    if weight != 0 {
                        // glyph column x is seen from output column x - mx
                        for (m, &a) in self.row[self.padding.l + R - kx..][..w].iter_mut().zip(alpha) {
                            *m = (*m).max(weight * a as u16);
                        }
                    }
                }
            }
            for (b, &m) in out.iter_mut().zip(&self.row) {
                *b = ((m + 128) / 255) as u8;
            }
        }
    }

    /// blurs the outline horizontally into the second buffer and vertically back
    fn blur(&mut self, width: usize, size: usize) {
        let (first, second) = self.buf.split_at_mut(self.second);
        let (first, second) = (&mut first[..size], &mut second[..size]);
        let taps = R - self.blur_rb..=R + self.blur_lt;
        for (src, dst) in first.chunks_exact(width).zip(second.chunks_exact_mut(width)) {
            self.row.fill(0);
            for k in taps.clone() {
                // output column x sees column x + k - R
                let (to, from) = (R.saturating_sub(k), k.saturating_sub(R));
                if to.max(from) < width {
                    add_scaled(&mut self.row[to..], &src[from..], self.gauss[k]);
                }
            }
            store(dst, &self.row);
        }
        let rows = size / width;
        for (y, dst) in first.chunks_exact_mut(width).enumerate() {
            self.row.fill(0);
            for k in taps.clone() {
                if let Some(from) = (y + k).checked_sub(R).filter(|&y| y < rows) {
                    add_scaled(&mut self.row, &second[from * width..][..width], self.gauss[k]);
                }
            }
            store(dst, &self.row);
        }
    }

    /// The blur when the two buffers overlap. The C places the second buffer when it allocates them, for the glyph size
    /// of that moment, and keeps them for glyphs of up to twice as many pixels; the outline of a larger glyph then
    /// reaches into the second buffer and is damaged by the horizontal blur. Everybody sees such glyphs that way, so this
    /// does what the C does, pixel by pixel.
    #[cold]
    fn blur_overlapping(&mut self, width: usize, size: usize) {
        let (lt, rb, second) = (self.blur_lt, self.blur_rb, self.second);
        let height = size / width;
        let buf = &mut self.buf;
        let gauss = &self.gauss;
        // the C's sums are of ints; they are at most 17 * 255 * 255
        let mut pass = |from: usize, to: usize, vertical: bool| {
            for y in 0..height {
                for x in 0..width {
                    let (at, len, step) = if vertical { (y, height, width) } else { (x, width, 1) };
                    let start = from + y * width + x - at * step;
                    let sum: u32 = (at.saturating_sub(rb)..=(at + lt).min(len - 1))
                        .map(|i| gauss[R + i - at] as u32 * buf[start + i * step] as u32)
                        .sum();
                    buf[to + y * width + x] = (sum.min(65025) / 255) as u8;
                }
            }
        };
        pass(0, second, false);
        pass(second, 0, true);
    }
}

/// `sum += weight * src`. Saturating at 65535 is exact enough: `store` cuts at 65025, as the C does with its wider sums.
#[inline]
fn add_scaled(sum: &mut [u16], src: &[u8], weight: u8) {
    for (s, &v) in sum.iter_mut().zip(src) {
        *s = s.saturating_add(weight as u16 * v as u16);
    }
}

/// the sums / 255, at most 255
#[inline]
fn store(dst: &mut [u8], sum: &[u16]) {
    for (d, &s) in dst.iter_mut().zip(sum) {
        *d = (s.min(65025) / 255) as u8;
    }
}

/// puts a row of the outline behind a row of RGBA pixels
fn paste_below(row: &mut [u8], outline: &[u8]) {
    for (p, &o) in row.chunks_exact_mut(BYTES_PER_PIXEL).zip(outline) {
        let old = p[3] as u32;
        // an opaque pixel hides the outline and stays as it is
        if o == 0 || old == 255 {
            continue;
        }
        if old == 0 {
            p.copy_from_slice(&[0, 0, 0, o]);
            continue;
        }
        // a' = 1 - (1 - a1) (1 - a2), at least the old alpha
        let new = 255 - (255 - o as u32) * (255 - old) / 255;
        // c' = a2 c2 / a': the outline is black
        let factor = 255 * old / new;
        for c in &mut p[..3] {
            *c = (*c as u32 * factor / 255) as u8;
        }
        p[3] = new as u8;
    }
}
