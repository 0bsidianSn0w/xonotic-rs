// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from the vector maths of engine/mathlib.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! One vector of four floats: SSE2 on x86-64, a plain array elsewhere, with the same results.

pub use imp::V;

impl V {
    /// CrossProduct
    #[inline(always)]
    pub fn cross(self, o: V) -> V {
        self.yzx() * o.zxy() - self.zxy() * o.yzx()
    }

    /// VectorNormalize: the inverse length is computed in double, a zero vector stays zero
    #[inline(always)]
    pub fn normalize(self) -> V {
        self * V::splat(inv_length((self * self).sum3()))
    }
}

/// `if (l2) l2 = 1.0f / sqrt(l2)` as VectorNormalize has it
#[inline(always)]
pub fn inv_length(l2: f32) -> f32 {
    if l2 != 0.0 {
        (1.0 / (l2 as f64).sqrt()) as f32
    } else {
        l2
    }
}

/// Copies `count` indices plus `adjust` to `out3i`, and the low 16 bits to `out3s` unless it is null.
///
/// # Safety
/// `from` and the outputs have `count` elements and don't overlap.
#[inline]
pub unsafe fn copy_indices(from: *const i32, count: usize, adjust: i32, out3i: *mut i32, out3s: *mut u16) {
    let mut i = 0;
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::*;
        let add = _mm_set1_epi32(adjust);
        while i + 4 <= count {
            let e = _mm_add_epi32(_mm_loadu_si128(from.add(i) as *const __m128i), add);
            _mm_storeu_si128(out3i.add(i) as *mut __m128i, e);
            if !out3s.is_null() {
                // sign extended 16 bits, so that packing doesn't change them
                let low = _mm_srai_epi32::<16>(_mm_slli_epi32::<16>(e));
                _mm_storel_epi64(out3s.add(i) as *mut __m128i, _mm_packs_epi32(low, low));
            }
            i += 4;
        }
    }
    while i < count {
        let e = (*from.add(i)).wrapping_add(adjust);
        *out3i.add(i) = e;
        if !out3s.is_null() {
            *out3s.add(i) = e as u16;
        }
        i += 1;
    }
}

#[inline(always)]
pub fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline(always)]
pub fn sub(a: &[f32; 3], b: &[f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline(always)]
pub fn cross(a: &[f32; 3], b: &[f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[inline(always)]
pub fn normalize(a: &[f32; 3]) -> [f32; 3] {
    let l = inv_length(dot(a, a));
    [a[0] * l, a[1] * l, a[2] * l]
}

#[cfg(target_arch = "x86_64")]
mod imp {
    use core::arch::x86_64::*;
    use core::ops::{Add, Mul, Sub};

    #[derive(Clone, Copy)]
    pub struct V(__m128);

    // SSE2 is part of x86-64, so the arithmetic is always safe to run
    impl V {
        #[inline(always)]
        pub fn splat(v: f32) -> V {
            unsafe { V(_mm_set1_ps(v)) }
        }
        #[inline(always)]
        pub unsafe fn load(p: *const f32) -> V {
            V(_mm_loadu_ps(p))
        }
        /// 3 floats, the fourth is 0
        #[inline(always)]
        pub unsafe fn load3(p: *const f32) -> V {
            V(_mm_movelh_ps(_mm_castpd_ps(_mm_set_sd((p as *const f64).read_unaligned())), _mm_load_ss(p.add(2))))
        }
        #[inline(always)]
        pub unsafe fn store(self, p: *mut f32) {
            _mm_storeu_ps(p, self.0)
        }
        #[inline(always)]
        pub unsafe fn store3(self, p: *mut f32) {
            (p as *mut f64).write_unaligned(_mm_cvtsd_f64(_mm_castps_pd(self.0)));
            _mm_store_ss(p.add(2), _mm_movehl_ps(self.0, self.0));
        }
        #[inline(always)]
        pub fn yzx(self) -> V {
            unsafe { V(_mm_shuffle_ps::<0b11_00_10_01>(self.0, self.0)) }
        }
        #[inline(always)]
        pub fn zxy(self) -> V {
            unsafe { V(_mm_shuffle_ps::<0b11_01_00_10>(self.0, self.0)) }
        }
        /// lane I in all lanes
        #[inline(always)]
        pub fn lane<const I: usize>(self) -> V {
            unsafe {
                V(match I {
                    0 => _mm_shuffle_ps::<0b00_00_00_00>(self.0, self.0),
                    1 => _mm_shuffle_ps::<0b01_01_01_01>(self.0, self.0),
                    2 => _mm_shuffle_ps::<0b10_10_10_10>(self.0, self.0),
                    _ => _mm_shuffle_ps::<0b11_11_11_11>(self.0, self.0),
                })
            }
        }
        /// (x + y) + z
        #[inline(always)]
        pub fn sum3(self) -> f32 {
            unsafe {
                let xy = _mm_add_ss(self.0, _mm_shuffle_ps::<1>(self.0, self.0));
                _mm_cvtss_f32(_mm_add_ss(xy, _mm_movehl_ps(self.0, self.0)))
            }
        }
        /// columns of the 3 rows (the last row counts as zeros)
        #[inline(always)]
        pub fn transpose3(a: V, b: V, c: V) -> [V; 4] {
            unsafe {
                let z = _mm_setzero_ps();
                let (ab0, ab1) = (_mm_unpacklo_ps(a.0, b.0), _mm_unpackhi_ps(a.0, b.0));
                let (cz0, cz1) = (_mm_unpacklo_ps(c.0, z), _mm_unpackhi_ps(c.0, z));
                [V(_mm_movelh_ps(ab0, cz0)), V(_mm_movehl_ps(cz0, ab0)), V(_mm_movelh_ps(ab1, cz1)), V(_mm_movehl_ps(cz1, ab1))]
            }
        }
    }

    impl Add for V {
        type Output = V;
        #[inline(always)]
        fn add(self, o: V) -> V {
            unsafe { V(_mm_add_ps(self.0, o.0)) }
        }
    }
    impl Sub for V {
        type Output = V;
        #[inline(always)]
        fn sub(self, o: V) -> V {
            unsafe { V(_mm_sub_ps(self.0, o.0)) }
        }
    }
    impl Mul for V {
        type Output = V;
        #[inline(always)]
        fn mul(self, o: V) -> V {
            unsafe { V(_mm_mul_ps(self.0, o.0)) }
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
mod imp {
    use core::array::from_fn;
    use core::ops::{Add, Mul, Sub};

    #[derive(Clone, Copy)]
    pub struct V([f32; 4]);

    impl V {
        #[inline(always)]
        pub fn splat(v: f32) -> V {
            V([v; 4])
        }
        #[inline(always)]
        pub unsafe fn load(p: *const f32) -> V {
            V((p as *const [f32; 4]).read())
        }
        #[inline(always)]
        pub unsafe fn load3(p: *const f32) -> V {
            V([*p, *p.add(1), *p.add(2), 0.0])
        }
        #[inline(always)]
        pub unsafe fn store(self, p: *mut f32) {
            (p as *mut [f32; 4]).write(self.0)
        }
        #[inline(always)]
        pub unsafe fn store3(self, p: *mut f32) {
            (p as *mut [f32; 3]).write([self.0[0], self.0[1], self.0[2]])
        }
        #[inline(always)]
        pub fn yzx(self) -> V {
            V([self.0[1], self.0[2], self.0[0], self.0[3]])
        }
        #[inline(always)]
        pub fn zxy(self) -> V {
            V([self.0[2], self.0[0], self.0[1], self.0[3]])
        }
        #[inline(always)]
        pub fn lane<const I: usize>(self) -> V {
            V([self.0[I]; 4])
        }
        #[inline(always)]
        pub fn sum3(self) -> f32 {
            self.0[0] + self.0[1] + self.0[2]
        }
        #[inline(always)]
        pub fn transpose3(a: V, b: V, c: V) -> [V; 4] {
            from_fn(|i| V([a.0[i], b.0[i], c.0[i], 0.0]))
        }
    }

    impl Add for V {
        type Output = V;
        #[inline(always)]
        fn add(self, o: V) -> V {
            V(from_fn(|i| self.0[i] + o.0[i]))
        }
    }
    impl Sub for V {
        type Output = V;
        #[inline(always)]
        fn sub(self, o: V) -> V {
            V(from_fn(|i| self.0[i] - o.0[i]))
        }
    }
    impl Mul for V {
        type Output = V;
        #[inline(always)]
        fn mul(self, o: V) -> V {
            V(from_fn(|i| self.0[i] * o.0[i]))
        }
    }
}
