// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Bounds-checked reads from a model file.

use core::ffi::c_char;

/// A file in memory. A 0 byte follows its last byte (FS_LoadFile adds it), so text can't run on past that.
#[derive(Clone, Copy)]
pub struct File<'a>(&'a [u8]);

impl<'a> File<'a> {
    /// None for a file larger than an int can say
    ///
    /// # Safety
    /// `start`..=`end` readable, `*end` 0, and nothing writes there while the file is in use
    pub unsafe fn new(start: *const u8, end: *const u8) -> Option<File<'a>> {
        let len = (end as usize).checked_sub(start as usize)?;
        (len <= i32::MAX as usize).then(|| File(core::slice::from_raw_parts(start, len)))
    }

    pub fn len(self) -> usize {
        self.0.len()
    }

    /// `count` records of `size` bytes at `offset`
    pub fn records(self, offset: impl TryInto<usize>, count: impl TryInto<usize>, size: usize) -> Option<Records<'a>> {
        let (offset, count) = (offset.try_into().ok()?, count.try_into().ok()?);
        let len = count.checked_mul(size)?;
        Some(Records { data: self.0.get(offset..offset.checked_add(len)?)?, size })
    }

    pub fn record(self, offset: impl TryInto<usize>, size: usize) -> Option<Record<'a>> {
        Some(Record(self.records(offset, 1usize, size)?.data))
    }

    /// the text at `offset`, which ends in the file or at its end
    pub fn text(self, offset: impl TryInto<usize>) -> Option<*const c_char> {
        Some(self.0.get(offset.try_into().ok()?..)?.as_ptr() as *const c_char)
    }
}

/// an array of records of the same size
#[derive(Clone, Copy)]
pub struct Records<'a> {
    data: &'a [u8],
    size: usize,
}

impl<'a> Records<'a> {
    pub fn bytes(self) -> &'a [u8] {
        self.data
    }
    pub fn iter(self) -> impl ExactSizeIterator<Item = Record<'a>> {
        self.data.chunks_exact(self.size).map(Record)
    }
    /// record `i`, which must exist
    #[inline(always)]
    pub fn at(self, i: usize) -> Record<'a> {
        Record(&self.data[i * self.size..][..self.size])
    }
    /// everything as 4-byte words
    #[inline(always)]
    pub fn words(self) -> impl ExactSizeIterator<Item = [u8; 4]> + 'a {
        self.data.chunks_exact(4).map(|w| [w[0], w[1], w[2], w[3]])
    }
}

/// One struct of a file: fields by their offset, which must be inside. le is little endian, be big endian, ne a
/// header that is already swapped.
#[derive(Clone, Copy)]
pub struct Record<'a>(pub &'a [u8]);

impl Record<'_> {
    #[inline(always)]
    pub fn word(self, offset: usize) -> [u8; 4] {
        let w = &self.0[offset..offset + 4];
        [w[0], w[1], w[2], w[3]]
    }
    #[inline(always)]
    pub fn le(self, offset: usize) -> i32 {
        i32::from_le_bytes(self.word(offset))
    }
    #[inline(always)]
    pub fn be(self, offset: usize) -> i32 {
        i32::from_be_bytes(self.word(offset))
    }
    #[inline(always)]
    pub fn ne(self, offset: usize) -> i32 {
        i32::from_ne_bytes(self.word(offset))
    }
    #[inline(always)]
    pub fn le_u32(self, offset: usize) -> u32 {
        self.le(offset) as u32
    }
    #[inline(always)]
    pub fn ne_u32(self, offset: usize) -> u32 {
        self.ne(offset) as u32
    }
    /// N floats, little endian
    #[inline(always)]
    pub fn le_floats<const N: usize>(self, offset: usize) -> [f32; N] {
        core::array::from_fn(|i| f32::from_le_bytes(self.word(offset + 4 * i)))
    }
    /// N floats, big endian
    #[inline(always)]
    pub fn be_floats<const N: usize>(self, offset: usize) -> [f32; N] {
        core::array::from_fn(|i| f32::from_be_bytes(self.word(offset + 4 * i)))
    }
    #[inline(always)]
    pub fn le_short(self, offset: usize) -> i16 {
        i16::from_le_bytes([self.0[offset], self.0[offset + 1]])
    }
    pub fn ptr(self, offset: usize) -> *const c_char {
        self.0[offset..].as_ptr() as *const c_char
    }
}

/// Copies little endian floats. `out` has as many as `words`.
pub fn copy_floats(words: Records, out: &mut [f32]) {
    for (o, w) in out.iter_mut().zip(words.words()) {
        *o = f32::from_le_bytes(w);
    }
}

/// Byteswaps the big endian words of a header in place, as the C does: a lump that overlaps the header (in a broken
/// file) sees the swapped words.
///
/// # Safety
/// `bytes` writable at `p`
pub unsafe fn swap_header(p: *mut u8, bytes: core::ops::Range<usize>) {
    for w in core::slice::from_raw_parts_mut(p, bytes.end)[bytes].chunks_exact_mut(4) {
        let v = u32::from_be_bytes([w[0], w[1], w[2], w[3]]);
        w.copy_from_slice(&v.to_ne_bytes());
    }
}
