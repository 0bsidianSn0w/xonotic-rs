// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from the vector macros of engine/mathlib.h and the loops of engine/r_shadow.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Four floats at once, and the few operations on them that shadow/ needs. SSE2 on x86-64, plain Rust elsewhere,
//! with the same results: min/max return the second operand if either is NaN, as the C's macros.

pub use imp::*;

#[cfg(target_arch = "x86_64")]
mod imp {
    use core::arch::x86_64::*;

    #[derive(Clone, Copy)]
    pub struct V4(__m128);
    /// a true or false per lane
    #[derive(Clone, Copy)]
    pub struct M4(__m128);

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
        #[inline(always)]
        pub fn array(self) -> [f32; 4] {
            let mut v = [0.0; 4];
            unsafe { _mm_storeu_ps(v.as_mut_ptr(), self.0) }
            v
        }
        /// # Safety
        /// 4 readable floats
        #[inline(always)]
        pub unsafe fn load(p: *const f32) -> V4 {
            V4(_mm_loadu_ps(p))
        }
        /// # Safety
        /// 4 writable floats
        #[inline(always)]
        pub unsafe fn store(self, p: *mut f32) {
            _mm_storeu_ps(p, self.0)
        }
        /// 3 floats and a 0
        /// # Safety
        /// 3 readable floats
        #[inline(always)]
        pub unsafe fn load3(p: *const f32) -> V4 {
            V4(_mm_movelh_ps(_mm_castsi128_ps(_mm_loadl_epi64(p as *const __m128i)), _mm_load_ss(p.add(2))))
        }
        /// (y, z, x, w)
        #[inline(always)]
        pub fn yzx(self) -> V4 {
            unsafe { V4(_mm_shuffle_ps::<0b11_00_10_01>(self.0, self.0)) }
        }
        /// (z, x, y, w)
        #[inline(always)]
        pub fn zxy(self) -> V4 {
            unsafe { V4(_mm_shuffle_ps::<0b11_01_00_10>(self.0, self.0)) }
        }
        #[inline(always)]
        pub fn abs(self) -> V4 {
            unsafe { V4(_mm_andnot_ps(_mm_set1_ps(-0.0), self.0)) }
        }
        #[inline(always)]
        pub fn min(self, b: V4) -> V4 {
            unsafe { V4(_mm_min_ps(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn max(self, b: V4) -> V4 {
            unsafe { V4(_mm_max_ps(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn lt(self, b: V4) -> M4 {
            unsafe { M4(_mm_cmplt_ps(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn le(self, b: V4) -> M4 {
            unsafe { M4(_mm_cmple_ps(self.0, b.0)) }
        }
        /// (float)(v * (1 / 3.0)) in double
        #[inline(always)]
        pub fn third(self) -> V4 {
            unsafe {
                let t = _mm_set1_pd(1.0 / 3.0);
                let lo = _mm_cvtpd_ps(_mm_mul_pd(_mm_cvtps_pd(self.0), t));
                let hi = _mm_cvtpd_ps(_mm_mul_pd(_mm_cvtps_pd(_mm_movehl_ps(self.0, self.0)), t));
                V4(_mm_movelh_ps(lo, hi))
            }
        }
        /// (float)(1 - sqrt(v)) in double
        #[inline(always)]
        pub fn one_minus_sqrt(self) -> V4 {
            unsafe {
                let one = _mm_set1_pd(1.0);
                let lo = _mm_cvtpd_ps(_mm_sub_pd(one, _mm_sqrt_pd(_mm_cvtps_pd(self.0))));
                let hi = _mm_cvtpd_ps(_mm_sub_pd(one, _mm_sqrt_pd(_mm_cvtps_pd(_mm_movehl_ps(self.0, self.0)))));
                V4(_mm_movelh_ps(lo, hi))
            }
        }
        /// x y z w as the bytes `bound(0, (int)(v * 256), 255)`, stored z y x w
        #[inline(always)]
        pub fn bgra(self) -> [u8; 4] {
            unsafe {
                let i = _mm_shuffle_epi32::<0b11_00_01_10>(_mm_cvttps_epi32(_mm_mul_ps(self.0, _mm_set1_ps(256.0))));
                let w = _mm_packs_epi32(i, i);
                _mm_cvtsi128_si32(_mm_packus_epi16(w, w)).to_ne_bytes()
            }
        }
        /// each float as a 16 bit float, 0 if it is negative or too small, wrapped if it is too large
        #[inline(always)]
        pub fn half(self) -> [u16; 4] {
            unsafe {
                let bias = _mm_set1_epi32(0x38000000);
                let i = _mm_castps_si128(self.0);
                let h = _mm_andnot_si128(_mm_cmplt_epi32(i, bias), _mm_srai_epi32::<13>(_mm_sub_epi32(i, bias)));
                // sign extend the low halves so that packing doesn't saturate
                let h = _mm_srai_epi32::<16>(_mm_slli_epi32::<16>(h));
                core::mem::transmute(_mm_cvtsi128_si64(_mm_packs_epi32(h, h)))
            }
        }
    }

    #[allow(unused_unsafe)]
    impl M4 {
        /// bit per lane
        #[inline(always)]
        pub fn bits(self) -> u32 {
            unsafe { _mm_movemask_ps(self.0) as u32 }
        }
        #[inline(always)]
        pub fn and(self, b: M4) -> M4 {
            unsafe { M4(_mm_and_ps(self.0, b.0)) }
        }
        /// `a` where true, `b` elsewhere
        #[inline(always)]
        pub fn select(self, a: V4, b: V4) -> V4 {
            unsafe { V4(_mm_or_ps(_mm_and_ps(self.0, a.0), _mm_andnot_ps(self.0, b.0))) }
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

    /// C's (int) of a float on x86: i32::MIN when out of range
    #[inline(always)]
    pub fn c_int(f: f32) -> i32 {
        unsafe { _mm_cvttss_si32(_mm_set_ss(f)) }
    }
    /// C's (int) of a double on x86
    #[inline(always)]
    pub fn c_int64(f: f64) -> i32 {
        unsafe { _mm_cvttsd_si32(_mm_set_sd(f)) }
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
    /// a true or false per lane
    #[derive(Clone, Copy)]
    pub struct M4([bool; 4]);

    impl V4 {
        #[inline(always)]
        fn zip(self, b: V4, f: impl Fn(f32, f32) -> f32) -> V4 {
            V4(core::array::from_fn(|i| f(self.0[i], b.0[i])))
        }
        #[inline(always)]
        pub fn splat(a: f32) -> V4 {
            V4([a; 4])
        }
        #[inline(always)]
        pub fn new(v: [f32; 4]) -> V4 {
            V4(v)
        }
        #[inline(always)]
        pub fn array(self) -> [f32; 4] {
            self.0
        }
        /// # Safety
        /// 4 readable floats
        #[inline(always)]
        pub unsafe fn load(p: *const f32) -> V4 {
            V4(*(p as *const [f32; 4]))
        }
        /// # Safety
        /// 4 writable floats
        #[inline(always)]
        pub unsafe fn store(self, p: *mut f32) {
            *(p as *mut [f32; 4]) = self.0
        }
        /// 3 floats and a 0
        /// # Safety
        /// 3 readable floats
        #[inline(always)]
        pub unsafe fn load3(p: *const f32) -> V4 {
            V4([*p, *p.add(1), *p.add(2), 0.0])
        }
        /// (y, z, x, w)
        #[inline(always)]
        pub fn yzx(self) -> V4 {
            let v = self.0;
            V4([v[1], v[2], v[0], v[3]])
        }
        /// (z, x, y, w)
        #[inline(always)]
        pub fn zxy(self) -> V4 {
            let v = self.0;
            V4([v[2], v[0], v[1], v[3]])
        }
        #[inline(always)]
        pub fn abs(self) -> V4 {
            V4(self.0.map(f32::abs))
        }
        #[inline(always)]
        pub fn min(self, b: V4) -> V4 {
            self.zip(b, |a, b| if a < b { a } else { b })
        }
        #[inline(always)]
        pub fn max(self, b: V4) -> V4 {
            self.zip(b, |a, b| if a > b { a } else { b })
        }
        #[inline(always)]
        pub fn lt(self, b: V4) -> M4 {
            M4(core::array::from_fn(|i| self.0[i] < b.0[i]))
        }
        #[inline(always)]
        pub fn le(self, b: V4) -> M4 {
            M4(core::array::from_fn(|i| self.0[i] <= b.0[i]))
        }
        /// (float)(v * (1 / 3.0)) in double
        #[inline(always)]
        pub fn third(self) -> V4 {
            V4(self.0.map(|v| (v as f64 * (1.0 / 3.0)) as f32))
        }
        /// (float)(1 - sqrt(v)) in double
        #[inline(always)]
        pub fn one_minus_sqrt(self) -> V4 {
            V4(self.0.map(|v| (1.0 - (v as f64).sqrt()) as f32))
        }
        /// x y z w as the bytes `bound(0, (int)(v * 256), 255)`, stored z y x w
        #[inline(always)]
        pub fn bgra(self) -> [u8; 4] {
            let b = self.0.map(|v| ((v * 256.0) as i32).clamp(0, 255) as u8);
            [b[2], b[1], b[0], b[3]]
        }
        /// each float as a 16 bit float, 0 if it is negative or too small, wrapped if it is too large
        #[inline(always)]
        pub fn half(self) -> [u16; 4] {
            self.0.map(|v| {
                let i = v.to_bits() as i32;
                if i < 0x38000000 {
                    0
                } else {
                    ((i - 0x38000000) >> 13) as u16
                }
            })
        }
    }

    impl M4 {
        /// bit per lane
        #[inline(always)]
        pub fn bits(self) -> u32 {
            (0..4).fold(0, |m, i| m | (self.0[i] as u32) << i)
        }
        #[inline(always)]
        pub fn and(self, b: M4) -> M4 {
            M4(core::array::from_fn(|i| self.0[i] && b.0[i]))
        }
        /// `a` where true, `b` elsewhere
        #[inline(always)]
        pub fn select(self, a: V4, b: V4) -> V4 {
            V4(core::array::from_fn(|i| if self.0[i] { a.0[i] } else { b.0[i] }))
        }
    }

    macro_rules! op {
        ($t:ident, $f:ident, $o:tt) => {
            impl core::ops::$t for V4 {
                type Output = V4;
                #[inline(always)]
                fn $f(self, b: V4) -> V4 {
                    self.zip(b, |a, b| a $o b)
                }
            }
        };
    }
    op!(Add, add, +);
    op!(Sub, sub, -);
    op!(Mul, mul, *);

    /// C's (int) of a float (arm64 saturates, as Rust does)
    #[inline(always)]
    pub fn c_int(f: f32) -> i32 {
        f as i32
    }
    /// C's (int) of a double
    #[inline(always)]
    pub fn c_int64(f: f64) -> i32 {
        f as i32
    }

    /// # Safety
    /// none
    #[inline(always)]
    pub unsafe fn prefetch<T>(_p: *const T) {}
}

/// `(int)floor(f)`. gcc compiles that, without SSE4.1, to a truncation and a correction, which this follows (it
/// only matters below i32::MIN, where the correction wraps).
#[inline(always)]
pub fn c_floor(f: f32) -> i32 {
    let i = c_int(f);
    i.wrapping_sub((i as f32 > f) as i32)
}

/// `CrossProduct`; the last lane is w * w' - w * w', so 0 for finite w
#[inline(always)]
pub fn cross(a: V4, b: V4) -> V4 {
    a.yzx() * b.zxy() - a.zxy() * b.yzx()
}

/// `DotProduct`
#[inline(always)]
pub fn dot(a: V4, b: V4) -> f32 {
    let m = (a * b).array();
    m[0] + m[1] + m[2]
}
