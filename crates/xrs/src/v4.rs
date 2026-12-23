// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul, David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/mathlib.h and engine/mod_skeletal_animatevertices_sse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Four floats, or a 3D vector whose fourth lane is ignored: SSE2 on x86-64, plain arrays elsewhere. Every
//! operation rounds each lane as the scalar C does (mathlib.h's macros), so results are the same on both.

pub use imp::*;

#[cfg(target_arch = "x86_64")]
mod imp {
    use core::arch::x86_64::*;

    #[derive(Clone, Copy)]
    pub struct V4(__m128);

    // SSE2 is part of every x86-64 target, so the intrinsics are always available
    #[allow(unused_unsafe)]
    impl V4 {
        #[inline(always)]
        pub fn splat(a: f32) -> V4 {
            unsafe { V4(_mm_set1_ps(a)) }
        }
        #[inline(always)]
        pub fn new(v: [f32; 4]) -> V4 {
            unsafe { V4(_mm_loadu_ps(v.as_ptr())) }
        }
        /// # Safety
        /// 4 readable floats
        #[inline(always)]
        pub unsafe fn load(p: *const f32) -> V4 {
            V4(_mm_loadu_ps(p))
        }
        /// Reads only 3 floats (0 in the last lane); also avoids the stall of a 16-byte load over a fresh
        /// 4-byte store next to the vector.
        /// # Safety
        /// 3 readable floats
        #[inline(always)]
        pub unsafe fn load3(p: *const f32) -> V4 {
            V4(_mm_movelh_ps(_mm_castsi128_ps(_mm_loadl_epi64(p as *const __m128i)), _mm_load_ss(p.add(2))))
        }
        /// 4 bytes in memory order as floats
        #[inline(always)]
        pub fn from_u8(b: [u8; 4]) -> V4 {
            unsafe {
                let z = _mm_setzero_si128();
                let v = _mm_cvtsi32_si128(i32::from_ne_bytes(b));
                V4(_mm_cvtepi32_ps(_mm_unpacklo_epi16(_mm_unpacklo_epi8(v, z), z)))
            }
        }
        /// # Safety
        /// 4 writable floats
        #[inline(always)]
        pub unsafe fn store(self, p: *mut f32) {
            _mm_storeu_ps(p, self.0)
        }
        /// # Safety
        /// 3 writable floats
        #[inline(always)]
        pub unsafe fn store3(self, p: *mut f32) {
            _mm_storel_epi64(p as *mut __m128i, _mm_castps_si128(self.0));
            _mm_store_ss(p.add(2), _mm_movehl_ps(self.0, self.0));
        }
        #[inline(always)]
        pub fn x(self) -> f32 {
            unsafe { _mm_cvtss_f32(self.0) }
        }
        /// (self[A], self[B], self[C], self[D]) for M = A | B << 2 | C << 4 | D << 6
        #[inline(always)]
        pub fn shuffle<const M: i32>(self) -> V4 {
            unsafe { V4(_mm_shuffle_ps::<M>(self.0, self.0)) }
        }
        /// the last lane replaced by d
        #[inline(always)]
        pub fn with_w(self, d: f32) -> V4 {
            unsafe {
                let zd = _mm_shuffle_ps::<0b00_00_10_10>(self.0, _mm_set_ss(d)); // z z d d
                V4(_mm_shuffle_ps::<0b10_00_01_00>(self.0, zd))
            }
        }
        #[inline(always)]
        pub fn array(self) -> [f32; 4] {
            let mut a = [0.0; 4];
            unsafe { _mm_storeu_ps(a.as_mut_ptr(), self.0) };
            a
        }
        /// # Safety
        /// `p` readable for 4 shorts
        #[inline(always)]
        pub unsafe fn load_i16(p: *const i16) -> V4 {
            let v = _mm_loadl_epi64(p as *const __m128i);
            V4(_mm_cvtepi32_ps(_mm_srai_epi32::<16>(_mm_unpacklo_epi16(v, v))))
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
        /// the C's min(self, b): (self < b ? self : b) on each lane
        #[inline(always)]
        pub fn min(self, b: V4) -> V4 {
            unsafe { V4(_mm_min_ps(self.0, b.0)) }
        }
        /// the C's max(self, b): (self > b ? self : b) on each lane
        #[inline(always)]
        pub fn max(self, b: V4) -> V4 {
            unsafe { V4(_mm_max_ps(self.0, b.0)) }
        }
        /// self <= b on x, y and z
        #[inline(always)]
        pub fn le3(self, b: V4) -> bool {
            unsafe { _mm_movemask_ps(_mm_cmple_ps(self.0, b.0)) & 7 == 7 }
        }
        /// self < b on x, y and z
        #[inline(always)]
        pub fn lt3(self, b: V4) -> bool {
            unsafe { _mm_movemask_ps(_mm_cmplt_ps(self.0, b.0)) & 7 == 7 }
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
    }

    macro_rules! op {
        ($t:ident, $f:ident, $i:ident) => {
            impl core::ops::$t for V4 {
                type Output = V4;
                #[inline(always)]
                fn $f(self, b: V4) -> V4 {
                    unsafe { V4($i(self.0, b.0)) }
                }
            }
        };
    }
    op!(Add, add, _mm_add_ps);
    op!(Sub, sub, _mm_sub_ps);
    op!(Mul, mul, _mm_mul_ps);

    /// VectorNormalize's ilength of two vectors at once, from their squared lengths: `(float)(1.0f / sqrt(d))`
    /// in double, or 0 for 0
    #[inline(always)]
    pub fn ilength2(a: f32, b: f32) -> (f32, f32) {
        unsafe {
            let d = _mm_unpacklo_ps(_mm_set_ss(a), _mm_set_ss(b));
            let r = _mm_cvtpd_ps(_mm_div_pd(_mm_set1_pd(1.0), _mm_sqrt_pd(_mm_cvtps_pd(d))));
            let r = _mm_and_ps(r, _mm_cmpneq_ps(d, _mm_setzero_ps()));
            (_mm_cvtss_f32(r), _mm_cvtss_f32(_mm_shuffle_ps::<1>(r, r)))
        }
    }

    /// C's (int) of a float on x86: i32::MIN when out of range
    #[inline(always)]
    pub fn c_int(f: f32) -> i32 {
        unsafe { _mm_cvttss_si32(_mm_set_ss(f)) }
    }

    /// # Safety
    /// any address (prefetching never faults)
    #[inline(always)]
    pub unsafe fn prefetch<T>(p: *const T) {
        _mm_prefetch::<_MM_HINT_T0>(p as *const i8)
    }
}

#[cfg(not(target_arch = "x86_64"))]
mod imp {
    #[derive(Clone, Copy)]
    pub struct V4([f32; 4]);

    impl V4 {
        #[inline(always)]
        pub fn splat(a: f32) -> V4 {
            V4([a; 4])
        }
        #[inline(always)]
        pub fn new(v: [f32; 4]) -> V4 {
            V4(v)
        }
        /// # Safety
        /// 4 readable floats
        #[inline(always)]
        pub unsafe fn load(p: *const f32) -> V4 {
            V4(*(p as *const [f32; 4]))
        }
        /// # Safety
        /// 3 readable floats
        #[inline(always)]
        pub unsafe fn load3(p: *const f32) -> V4 {
            V4([*p, *p.add(1), *p.add(2), 0.0])
        }
        /// 4 bytes in memory order as floats
        #[inline(always)]
        pub fn from_u8(b: [u8; 4]) -> V4 {
            V4(b.map(|b| b as f32))
        }
        /// # Safety
        /// 4 writable floats
        #[inline(always)]
        pub unsafe fn store(self, p: *mut f32) {
            *(p as *mut [f32; 4]) = self.0
        }
        /// # Safety
        /// 3 writable floats
        #[inline(always)]
        pub unsafe fn store3(self, p: *mut f32) {
            *(p as *mut [f32; 3]) = [self.0[0], self.0[1], self.0[2]]
        }
        #[inline(always)]
        pub fn x(self) -> f32 {
            self.0[0]
        }
        /// (self[A], self[B], self[C], self[D]) for M = A | B << 2 | C << 4 | D << 6
        #[inline(always)]
        pub fn shuffle<const M: i32>(self) -> V4 {
            let m = M as usize;
            V4([self.0[m & 3], self.0[m >> 2 & 3], self.0[m >> 4 & 3], self.0[m >> 6 & 3]])
        }
        /// the last lane replaced by d
        #[inline(always)]
        pub fn with_w(self, d: f32) -> V4 {
            V4([self.0[0], self.0[1], self.0[2], d])
        }
        #[inline(always)]
        pub fn array(self) -> [f32; 4] {
            self.0
        }
        /// # Safety
        /// `p` readable for 4 shorts
        #[inline(always)]
        pub unsafe fn load_i16(p: *const i16) -> V4 {
            V4((p as *const [i16; 4]).read().map(|v| v as f32))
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
        /// the C's min(self, b): (self < b ? self : b) on each lane
        #[inline(always)]
        pub fn min(self, b: V4) -> V4 {
            V4(core::array::from_fn(|i| if self.0[i] < b.0[i] { self.0[i] } else { b.0[i] }))
        }
        /// the C's max(self, b): (self > b ? self : b) on each lane
        #[inline(always)]
        pub fn max(self, b: V4) -> V4 {
            V4(core::array::from_fn(|i| if self.0[i] > b.0[i] { self.0[i] } else { b.0[i] }))
        }
        /// self <= b on x, y and z
        #[inline(always)]
        pub fn le3(self, b: V4) -> bool {
            (0..3).all(|i| self.0[i] <= b.0[i])
        }
        /// self < b on x, y and z
        #[inline(always)]
        pub fn lt3(self, b: V4) -> bool {
            (0..3).all(|i| self.0[i] < b.0[i])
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
    }

    macro_rules! op {
        ($t:ident, $f:ident, $o:tt) => {
            impl core::ops::$t for V4 {
                type Output = V4;
                #[inline(always)]
                fn $f(self, b: V4) -> V4 {
                    let (a, b) = (self.0, b.0);
                    V4([a[0] $o b[0], a[1] $o b[1], a[2] $o b[2], a[3] $o b[3]])
                }
            }
        };
    }
    op!(Add, add, +);
    op!(Sub, sub, -);
    op!(Mul, mul, *);

    /// VectorNormalize's ilength of two vectors, from their squared lengths: `(float)(1.0f / sqrt(d))` in double,
    /// or 0 for 0
    #[inline(always)]
    pub fn ilength2(a: f32, b: f32) -> (f32, f32) {
        let f = |d: f32| if d != 0.0 { (1.0 / (d as f64).sqrt()) as f32 } else { d };
        (f(a), f(b))
    }

    /// C's (int) of a float (arm64 saturates, as Rust does)
    #[inline(always)]
    pub fn c_int(f: f32) -> i32 {
        f as i32
    }

    /// # Safety
    /// none
    #[inline(always)]
    pub unsafe fn prefetch<T>(_p: *const T) {}
}

impl V4 {
    /// (y, z, x, w)
    #[inline(always)]
    pub fn yzx(self) -> V4 {
        self.shuffle::<0b11_00_10_01>()
    }
    /// (z, x, y, w)
    #[inline(always)]
    pub fn zxy(self) -> V4 {
        self.shuffle::<0b11_01_00_10>()
    }
    #[inline(always)]
    pub fn xyz(self) -> [f32; 3] {
        [self.x(), self.shuffle::<0b01_01_01_01>().x(), self.shuffle::<0b10_10_10_10>().x()]
    }
    /// DotProduct: (x*x + y*y) + z*z
    #[inline(always)]
    pub fn dot(self, b: V4) -> f32 {
        let m = (self * b).xyz();
        m[0] + m[1] + m[2]
    }
    #[inline(always)]
    pub fn cross(self, b: V4) -> V4 {
        self.yzx() * b.zxy() - self.zxy() * b.yzx()
    }
    #[inline(always)]
    pub fn scale(self, s: f32) -> V4 {
        self * V4::splat(s)
    }
}

/// VectorNormalize
#[inline(always)]
pub fn normalize(v: V4) -> V4 {
    let d = v.dot(v);
    v.scale(if d != 0.0 { (1.0 / (d as f64).sqrt()) as f32 } else { d })
}
