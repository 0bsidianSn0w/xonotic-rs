// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from the vector code of engine/mod_skeletal_animatevertices_sse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Four f32 lanes with the few operations animation needs. Each lane rounds as scalar f32 code does.

use core::ops::{Add, Mul, Sub};

#[cfg(target_arch = "x86_64")]
mod imp {
    use core::arch::x86_64::*;

    /// SSE2 is part of the x86-64 baseline, so the intrinsics below are always available
    #[derive(Clone, Copy)]
    pub struct V4(__m128);

    impl V4 {
        #[inline(always)]
        pub fn new(v: [f32; 4]) -> V4 {
            unsafe { V4(_mm_loadu_ps(v.as_ptr())) }
        }
        #[inline(always)]
        pub fn splat(v: f32) -> V4 {
            unsafe { V4(_mm_set1_ps(v)) }
        }
        #[inline(always)]
        pub fn array(self) -> [f32; 4] {
            let mut a = [0.0; 4];
            unsafe { _mm_storeu_ps(a.as_mut_ptr(), self.0) };
            a
        }
        /// # Safety
        /// `p` readable for 4 floats
        #[inline(always)]
        pub unsafe fn load(p: *const f32) -> V4 {
            V4(_mm_loadu_ps(p))
        }
        /// # Safety
        /// `p` writable for 4 floats
        #[inline(always)]
        pub unsafe fn store(self, p: *mut f32) {
            _mm_storeu_ps(p, self.0)
        }
        /// # Safety
        /// `p` writable for 3 floats
        #[inline(always)]
        pub unsafe fn store3(self, p: *mut f32) {
            _mm_storel_epi64(p as *mut __m128i, _mm_castps_si128(self.0));
            _mm_store_ss(p.add(2), _mm_movehl_ps(self.0, self.0));
        }
        /// # Safety
        /// `p` readable for 4 shorts
        #[inline(always)]
        pub unsafe fn load_i16(p: *const i16) -> V4 {
            let v = _mm_loadl_epi64(p as *const __m128i);
            V4(_mm_cvtepi32_ps(_mm_srai_epi32::<16>(_mm_unpacklo_epi16(v, v))))
        }
        /// the bytes of `v` in memory order, unsigned
        #[inline(always)]
        pub fn from_u8(v: [u8; 4]) -> V4 {
            unsafe {
                let (v, z) = (_mm_cvtsi32_si128(i32::from_ne_bytes(v)), _mm_setzero_si128());
                V4(_mm_cvtepi32_ps(_mm_unpacklo_epi16(_mm_unpacklo_epi8(v, z), z)))
            }
        }
        /// the bytes of `v` in memory order, signed
        #[inline(always)]
        pub fn from_i8(v: [i8; 4]) -> V4 {
            unsafe {
                let v = _mm_cvtsi32_si128(i32::from_ne_bytes(v.map(|b| b as u8)));
                let v = _mm_unpacklo_epi8(v, v);
                V4(_mm_cvtepi32_ps(_mm_srai_epi32::<24>(_mm_unpacklo_epi16(v, v))))
            }
        }
        /// all lanes = lane I
        #[inline(always)]
        pub fn lane<const I: usize>(self) -> V4 {
            let v = self.0;
            unsafe {
                V4(match I {
                    0 => _mm_shuffle_ps::<0x00>(v, v),
                    1 => _mm_shuffle_ps::<0x55>(v, v),
                    2 => _mm_shuffle_ps::<0xaa>(v, v),
                    _ => _mm_shuffle_ps::<0xff>(v, v),
                })
            }
        }
        #[inline(always)]
        pub fn neg(self) -> V4 {
            unsafe { V4(_mm_xor_ps(self.0, _mm_set1_ps(-0.0))) }
        }
        /// lanes negated where `c` < 0 (not where it is NaN)
        #[inline(always)]
        pub fn neg_where_negative(self, c: V4) -> V4 {
            unsafe { V4(_mm_xor_ps(self.0, _mm_and_ps(_mm_cmplt_ps(c.0, _mm_setzero_ps()), _mm_set1_ps(-0.0)))) }
        }
        #[inline(always)]
        pub fn recip(self) -> V4 {
            unsafe { V4(_mm_div_ps(_mm_set1_ps(1.0), self.0)) }
        }
        /// [-0, -0, -0, w]: adding it changes only lane 3 (x + -0 is x for every x, x + 0 is not for x = -0)
        #[inline(always)]
        pub fn only_w(self) -> V4 {
            unsafe {
                let mask = _mm_castsi128_ps(_mm_set_epi32(-1, 0, 0, 0));
                V4(_mm_or_ps(_mm_and_ps(self.0, mask), _mm_set_ps(0.0, -0.0, -0.0, -0.0)))
            }
        }
        #[inline(always)]
        pub fn transpose(a: V4, b: V4, c: V4, d: V4) -> [V4; 4] {
            unsafe {
                let (ab0, ab1) = (_mm_unpacklo_ps(a.0, b.0), _mm_unpackhi_ps(a.0, b.0));
                let (cd0, cd1) = (_mm_unpacklo_ps(c.0, d.0), _mm_unpackhi_ps(c.0, d.0));
                [V4(_mm_movelh_ps(ab0, cd0)), V4(_mm_movehl_ps(cd0, ab0)), V4(_mm_movelh_ps(ab1, cd1)), V4(_mm_movehl_ps(cd1, ab1))]
            }
        }
        #[inline(always)]
        pub fn add(self, o: V4) -> V4 {
            unsafe { V4(_mm_add_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn sub(self, o: V4) -> V4 {
            unsafe { V4(_mm_sub_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn mul(self, o: V4) -> V4 {
            unsafe { V4(_mm_mul_ps(self.0, o.0)) }
        }
    }
}

/// Same operations without intrinsics
#[cfg(not(target_arch = "x86_64"))]
mod imp {
    #[derive(Clone, Copy)]
    pub struct V4([f32; 4]);

    impl V4 {
        #[inline(always)]
        pub fn new(v: [f32; 4]) -> V4 {
            V4(v)
        }
        #[inline(always)]
        pub fn splat(v: f32) -> V4 {
            V4([v; 4])
        }
        #[inline(always)]
        pub fn array(self) -> [f32; 4] {
            self.0
        }
        /// # Safety
        /// `p` readable for 4 floats
        #[inline(always)]
        pub unsafe fn load(p: *const f32) -> V4 {
            V4((p as *const [f32; 4]).read())
        }
        /// # Safety
        /// `p` writable for 4 floats
        #[inline(always)]
        pub unsafe fn store(self, p: *mut f32) {
            (p as *mut [f32; 4]).write(self.0)
        }
        /// # Safety
        /// `p` writable for 3 floats
        #[inline(always)]
        pub unsafe fn store3(self, p: *mut f32) {
            let [x, y, z, _] = self.0;
            (p as *mut [f32; 3]).write([x, y, z])
        }
        /// # Safety
        /// `p` readable for 4 shorts
        #[inline(always)]
        pub unsafe fn load_i16(p: *const i16) -> V4 {
            V4((p as *const [i16; 4]).read().map(|v| v as f32))
        }
        /// the bytes of `v` in memory order, unsigned
        #[inline(always)]
        pub fn from_u8(v: [u8; 4]) -> V4 {
            V4(v.map(|b| b as f32))
        }
        /// the bytes of `v` in memory order, signed
        #[inline(always)]
        pub fn from_i8(v: [i8; 4]) -> V4 {
            V4(v.map(|b| b as f32))
        }
        /// all lanes = lane I
        #[inline(always)]
        pub fn lane<const I: usize>(self) -> V4 {
            V4([self.0[I]; 4])
        }
        #[inline(always)]
        pub fn neg(self) -> V4 {
            V4(self.0.map(|v| -v))
        }
        /// lanes negated where `c` < 0 (not where it is NaN)
        #[inline(always)]
        pub fn neg_where_negative(self, c: V4) -> V4 {
            V4(core::array::from_fn(|i| if c.0[i] < 0.0 { -self.0[i] } else { self.0[i] }))
        }
        #[inline(always)]
        pub fn recip(self) -> V4 {
            V4(self.0.map(|v| 1.0 / v))
        }
        /// [-0, -0, -0, w]: adding it changes only lane 3 (x + -0 is x for every x, x + 0 is not for x = -0)
        #[inline(always)]
        pub fn only_w(self) -> V4 {
            V4([-0.0, -0.0, -0.0, self.0[3]])
        }
        #[inline(always)]
        pub fn transpose(a: V4, b: V4, c: V4, d: V4) -> [V4; 4] {
            core::array::from_fn(|i| V4([a.0[i], b.0[i], c.0[i], d.0[i]]))
        }
        #[inline(always)]
        pub fn add(self, o: V4) -> V4 {
            V4(core::array::from_fn(|i| self.0[i] + o.0[i]))
        }
        #[inline(always)]
        pub fn sub(self, o: V4) -> V4 {
            V4(core::array::from_fn(|i| self.0[i] - o.0[i]))
        }
        #[inline(always)]
        pub fn mul(self, o: V4) -> V4 {
            V4(core::array::from_fn(|i| self.0[i] * o.0[i]))
        }
    }
}

pub use imp::V4;

impl Add for V4 {
    type Output = V4;
    #[inline(always)]
    fn add(self, o: V4) -> V4 {
        V4::add(self, o)
    }
}
impl Sub for V4 {
    type Output = V4;
    #[inline(always)]
    fn sub(self, o: V4) -> V4 {
        V4::sub(self, o)
    }
}
impl Mul for V4 {
    type Output = V4;
    #[inline(always)]
    fn mul(self, o: V4) -> V4 {
        V4::mul(self, o)
    }
}
