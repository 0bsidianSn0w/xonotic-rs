// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from the vector math of engine/mathlib.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Four floats at a time: SSE2 on x86-64, plain arrays elsewhere, with the same results. Vertices are always read
//! and written as exactly their 2 or 3 floats, never past them. That keeps the last vertex in bounds, and it
//! avoids wide stores that overlap the next vertex, which the CPU can't forward to the following loads.
//! Arrays are written out here and in the loops using this: `array::map` with closures often isn't inlined.

pub use imp::F4;

/// x, y, z of four vectors
pub type V3 = [F4; 3];

#[inline(always)]
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0].sub(b[0]), a[1].sub(b[1]), a[2].sub(b[2])]
}

/// DotProduct: left to right, as the C
#[inline(always)]
pub fn dot(a: V3, b: V3) -> F4 {
    a[0].mul(b[0]).add(a[1].mul(b[1])).add(a[2].mul(b[2]))
}

/// CrossProduct
#[inline(always)]
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1].mul(b[2]).sub(a[2].mul(b[1])),
        a[2].mul(b[0]).sub(a[0].mul(b[2])),
        a[0].mul(b[1]).sub(a[1].mul(b[0])),
    ]
}

#[inline(always)]
pub fn scale(a: V3, s: F4) -> V3 {
    [a[0].mul(s), a[1].mul(s), a[2].mul(s)]
}

/// VectorNormalize: the inverse length is computed in double and rounded to float, a zero vector stays zero
#[inline(always)]
pub fn normalize(a: V3) -> V3 {
    scale(a, dot(a, a).inv_sqrt())
}

#[cfg(target_arch = "x86_64")]
mod imp {
    use core::arch::x86_64::*;

    #[derive(Clone, Copy)]
    pub struct F4(__m128);

    /// 2 floats into the lower lanes, zeros above
    #[inline(always)]
    unsafe fn load2(p: *const f32) -> __m128 {
        _mm_castpd_ps(_mm_set_sd((p as *const f64).read_unaligned()))
    }
    /// the 2 lower lanes
    #[inline(always)]
    unsafe fn store2(p: *mut f32, v: __m128) {
        (p as *mut f64).write_unaligned(_mm_cvtsd_f64(_mm_castps_pd(v)));
    }

    // SSE2 is part of x86-64, so the arithmetic is always safe to run
    impl F4 {
        #[inline(always)]
        pub fn add(self, o: F4) -> F4 {
            unsafe { F4(_mm_add_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn sub(self, o: F4) -> F4 {
            unsafe { F4(_mm_sub_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub fn mul(self, o: F4) -> F4 {
            unsafe { F4(_mm_mul_ps(self.0, o.0)) }
        }
        /// `if (t < 0) x = -x` in each lane
        #[inline(always)]
        pub fn negate_where_negative(self, t: F4) -> F4 {
            unsafe { F4(_mm_xor_ps(self.0, _mm_and_ps(_mm_cmplt_ps(t.0, _mm_setzero_ps()), _mm_set1_ps(-0.0)))) }
        }
        /// `if (x) x = 1.0f / sqrt(x)`, the C's double square root and division
        #[inline(always)]
        pub fn inv_sqrt(self) -> F4 {
            unsafe {
                let one = _mm_set1_pd(1.0);
                let lo = _mm_div_pd(one, _mm_sqrt_pd(_mm_cvtps_pd(self.0)));
                let hi = _mm_div_pd(one, _mm_sqrt_pd(_mm_cvtps_pd(_mm_movehl_ps(self.0, self.0))));
                let r = _mm_movelh_ps(_mm_cvtpd_ps(lo), _mm_cvtpd_ps(hi));
                F4(_mm_and_ps(r, _mm_cmpneq_ps(self.0, _mm_setzero_ps())))
            }
        }
        /// `if (self > o) self = o` in each lane: a NaN in `o` is ignored, equal values stay
        #[inline(always)]
        pub fn lower_to(self, o: F4) -> F4 {
            unsafe { F4(_mm_min_ps(o.0, self.0)) }
        }
        /// `if (self < o) self = o` in each lane
        #[inline(always)]
        pub fn raise_to(self, o: F4) -> F4 {
            unsafe { F4(_mm_max_ps(o.0, self.0)) }
        }
        #[inline(always)]
        pub fn splat(v: f32) -> F4 {
            unsafe { F4(_mm_set1_ps(v)) }
        }
        /// the smallest lane (no lane may be NaN, or all)
        #[inline(always)]
        pub fn lowest(self) -> f32 {
            unsafe {
                let m = _mm_min_ps(self.0, _mm_movehl_ps(self.0, self.0));
                _mm_cvtss_f32(_mm_min_ss(m, _mm_shuffle_ps::<1>(m, m)))
            }
        }
        /// the largest lane (no lane may be NaN, or all)
        #[inline(always)]
        pub fn highest(self) -> f32 {
            unsafe {
                let m = _mm_max_ps(self.0, _mm_movehl_ps(self.0, self.0));
                _mm_cvtss_f32(_mm_max_ss(m, _mm_shuffle_ps::<1>(m, m)))
            }
        }
        /// bit i set where lane i < v (not for NaN)
        #[inline(always)]
        pub fn less_mask(self, v: f32) -> u32 {
            unsafe { _mm_movemask_ps(_mm_cmplt_ps(self.0, _mm_set1_ps(v))) as u32 }
        }

        /// the 2 floats at each of the four pointers, by component
        #[inline(always)]
        pub unsafe fn gather2(p: [*const f32; 4]) -> [F4; 2] {
            let ab = _mm_movelh_ps(load2(p[0]), load2(p[1]));
            let cd = _mm_movelh_ps(load2(p[2]), load2(p[3]));
            [F4(_mm_shuffle_ps::<0b10_00_10_00>(ab, cd)), F4(_mm_shuffle_ps::<0b11_01_11_01>(ab, cd))]
        }
        /// the 3 floats at each of the four pointers, by component
        #[inline(always)]
        pub unsafe fn gather3(p: [*const f32; 4]) -> [F4; 3] {
            let [x, y] = F4::gather2(p);
            let ab = _mm_unpacklo_ps(_mm_load_ss(p[0].add(2)), _mm_load_ss(p[1].add(2)));
            let cd = _mm_unpacklo_ps(_mm_load_ss(p[2].add(2)), _mm_load_ss(p[3].add(2)));
            [x, y, F4(_mm_movelh_ps(ab, cd))]
        }
        /// four consecutive vertices (12 floats)
        #[inline(always)]
        pub unsafe fn load3(p: *const f32) -> [F4; 3] {
            // x0 y0 z0 x1 | y1 z1 x2 y2 | z2 x3 y3 z3
            let (a, b, c) = (_mm_loadu_ps(p), _mm_loadu_ps(p.add(4)), _mm_loadu_ps(p.add(8)));
            let bc = _mm_shuffle_ps::<0b10_01_11_10>(b, c); // x2 y2 x3 y3
            let ab = _mm_shuffle_ps::<0b01_00_10_01>(a, b); // y0 z0 y1 z1
            [
                F4(_mm_shuffle_ps::<0b10_00_11_00>(a, bc)),
                F4(_mm_shuffle_ps::<0b11_01_10_00>(ab, bc)),
                F4(_mm_shuffle_ps::<0b11_00_11_01>(ab, c)),
            ]
        }
        /// the inverse of load3
        #[inline(always)]
        pub unsafe fn store3(v: [F4; 3], p: *mut f32) {
            let xy = _mm_shuffle_ps::<0b10_00_10_00>(v[0].0, v[1].0); // x0 x2 y0 y2
            let yz = _mm_shuffle_ps::<0b11_01_11_01>(v[1].0, v[2].0); // y1 y3 z1 z3
            let zx = _mm_shuffle_ps::<0b11_01_10_00>(v[2].0, v[0].0); // z0 z2 x1 x3
            _mm_storeu_ps(p, _mm_shuffle_ps::<0b10_00_10_00>(xy, zx));
            _mm_storeu_ps(p.add(4), _mm_shuffle_ps::<0b11_01_10_00>(yz, xy));
            _mm_storeu_ps(p.add(8), _mm_shuffle_ps::<0b11_01_11_01>(zx, yz));
        }
        /// for the first `n` lanes in order: adds that lane's vector to each of the three vertices of `e`'s triangle
        #[inline(always)]
        pub unsafe fn accumulate(v: [F4; 3], n: usize, e: *const i32, out: *mut f32) {
            let (lo, hi) = (_mm_unpacklo_ps(v[0].0, v[1].0), _mm_unpackhi_ps(v[0].0, v[1].0));
            let z = v[2].0;
            let xyz = [
                _mm_movelh_ps(lo, z),
                _mm_shuffle_ps::<0b01_01_11_10>(lo, z),
                _mm_shuffle_ps::<0b10_10_01_00>(hi, z),
                _mm_shuffle_ps::<0b11_11_11_10>(hi, z),
            ];
            for (i, &d) in xyz.iter().enumerate().take(n) {
                for j in 0..3 {
                    let p = out.offset(*e.add(i * 3 + j) as isize * 3);
                    let old = _mm_movelh_ps(load2(p), _mm_load_ss(p.add(2)));
                    let r = _mm_add_ps(old, d);
                    store2(p, r);
                    _mm_store_ss(p.add(2), _mm_movehl_ps(r, r));
                }
            }
        }
        /// accumulate for two sets of vectors at once
        #[inline(always)]
        pub unsafe fn accumulate2(s: [F4; 3], t: [F4; 3], n: usize, e: *const i32, sout: *mut f32, tout: *mut f32) {
            let (slo, shi) = (_mm_unpacklo_ps(s[0].0, s[1].0), _mm_unpackhi_ps(s[0].0, s[1].0));
            let (tlo, thi) = (_mm_unpacklo_ps(t[0].0, t[1].0), _mm_unpackhi_ps(t[0].0, t[1].0));
            let (zlo, zhi) = (_mm_unpacklo_ps(s[2].0, t[2].0), _mm_unpackhi_ps(s[2].0, t[2].0));
            // sx sy tx ty | sz tz
            let xy = [_mm_movelh_ps(slo, tlo), _mm_movehl_ps(tlo, slo), _mm_movelh_ps(shi, thi), _mm_movehl_ps(thi, shi)];
            let z = [zlo, _mm_movehl_ps(zlo, zlo), zhi, _mm_movehl_ps(zhi, zhi)];
            for i in 0..n {
                let (dxy, dsz) = (xy[i], z[i]);
                let dtz = _mm_shuffle_ps::<0b01_01_01_01>(dsz, dsz);
                for j in 0..3 {
                    let o = *e.add(i * 3 + j) as isize * 3;
                    let (ps, pt) = (sout.offset(o), tout.offset(o));
                    let old = _mm_movelh_ps(load2(ps), load2(pt));
                    let r = _mm_add_ps(old, dxy);
                    store2(ps, r);
                    store2(pt, _mm_movehl_ps(r, r));
                    _mm_store_ss(ps.add(2), _mm_add_ss(_mm_load_ss(ps.add(2)), dsz));
                    _mm_store_ss(pt.add(2), _mm_add_ss(_mm_load_ss(pt.add(2)), dtz));
                }
            }
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
mod imp {
    use core::array::from_fn;

    #[derive(Clone, Copy)]
    pub struct F4([f32; 4]);

    // same functions as the SSE2 version above
    impl F4 {
        #[inline(always)]
        pub fn add(self, o: F4) -> F4 {
            F4(from_fn(|i| self.0[i] + o.0[i]))
        }
        #[inline(always)]
        pub fn sub(self, o: F4) -> F4 {
            F4(from_fn(|i| self.0[i] - o.0[i]))
        }
        #[inline(always)]
        pub fn mul(self, o: F4) -> F4 {
            F4(from_fn(|i| self.0[i] * o.0[i]))
        }
        #[inline(always)]
        pub fn negate_where_negative(self, t: F4) -> F4 {
            F4(from_fn(|i| if t.0[i] < 0.0 { -self.0[i] } else { self.0[i] }))
        }
        #[inline(always)]
        pub fn inv_sqrt(self) -> F4 {
            F4(self.0.map(|x| if x != 0.0 { (1.0 / (x as f64).sqrt()) as f32 } else { 0.0 }))
        }
        #[inline(always)]
        pub fn lower_to(self, o: F4) -> F4 {
            F4(from_fn(|i| if self.0[i] > o.0[i] { o.0[i] } else { self.0[i] }))
        }
        #[inline(always)]
        pub fn raise_to(self, o: F4) -> F4 {
            F4(from_fn(|i| if self.0[i] < o.0[i] { o.0[i] } else { self.0[i] }))
        }
        #[inline(always)]
        pub fn splat(v: f32) -> F4 {
            F4([v; 4])
        }
        #[inline(always)]
        pub fn lowest(self) -> f32 {
            self.0.into_iter().fold(self.0[0], |m, x| if x < m { x } else { m })
        }
        #[inline(always)]
        pub fn highest(self) -> f32 {
            self.0.into_iter().fold(self.0[0], |m, x| if x > m { x } else { m })
        }
        #[inline(always)]
        pub fn less_mask(self, v: f32) -> u32 {
            (0..4).fold(0, |m, i| m | ((self.0[i] < v) as u32) << i)
        }
        #[inline(always)]
        pub unsafe fn gather2(p: [*const f32; 4]) -> [F4; 2] {
            from_fn(|c| F4(p.map(|q| *q.add(c))))
        }
        #[inline(always)]
        pub unsafe fn gather3(p: [*const f32; 4]) -> [F4; 3] {
            from_fn(|c| F4(p.map(|q| *q.add(c))))
        }
        #[inline(always)]
        pub unsafe fn load3(p: *const f32) -> [F4; 3] {
            from_fn(|c| F4(from_fn(|i| *p.add(i * 3 + c))))
        }
        #[inline(always)]
        pub unsafe fn store3(v: [F4; 3], p: *mut f32) {
            for i in 0..4 {
                for c in 0..3 {
                    *p.add(i * 3 + c) = v[c].0[i];
                }
            }
        }
        #[inline(always)]
        pub unsafe fn accumulate(v: [F4; 3], n: usize, e: *const i32, out: *mut f32) {
            for i in 0..n {
                for j in 0..3 {
                    let p = out.offset(*e.add(i * 3 + j) as isize * 3);
                    for c in 0..3 {
                        *p.add(c) += v[c].0[i];
                    }
                }
            }
        }
        #[inline(always)]
        pub unsafe fn accumulate2(s: [F4; 3], t: [F4; 3], n: usize, e: *const i32, sout: *mut f32, tout: *mut f32) {
            F4::accumulate(s, n, e, sout);
            F4::accumulate(t, n, e, tout);
        }
    }
}

/// true if any of the 12 integers at `e` is negative
#[inline(always)]
pub unsafe fn any_negative(e: *const i32) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::*;
        let load = |i: usize| _mm_loadu_si128(e.add(i) as *const __m128i);
        _mm_movemask_ps(_mm_castsi128_ps(_mm_or_si128(_mm_or_si128(load(0), load(4)), load(8)))) != 0
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        (0..12).fold(0, |m, i| m | *e.add(i)) < 0
    }
}

/// `row[i][j] = cell[j] + i * step`, wrapping
#[inline(always)]
pub fn fill_counting(row: &mut [[i32; 6]], cell: [i32; 6], step: i32) {
    let [a, b, c, d, e, f] = cell;
    let next = |x: i32| x.wrapping_add(step);
    // two rows are three vectors
    let two = [[a, b, c, d], [e, f, next(a), next(b)], [next(c), next(d), next(e), next(f)]];
    let pairs = row.len() / 2;
    let step = step.wrapping_mul(2);
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is part of x86-64; `pairs` * 12 integers are within the slice
    unsafe {
        use core::arch::x86_64::*;
        let load = |v: &[i32; 4]| _mm_loadu_si128(v.as_ptr() as *const __m128i);
        let (mut x, mut y, mut z, step) = (load(&two[0]), load(&two[1]), load(&two[2]), _mm_set1_epi32(step));
        let mut p = row.as_mut_ptr() as *mut __m128i;
        for _ in 0..pairs {
            _mm_storeu_si128(p, x);
            _mm_storeu_si128(p.add(1), y);
            _mm_storeu_si128(p.add(2), z);
            x = _mm_add_epi32(x, step);
            y = _mm_add_epi32(y, step);
            z = _mm_add_epi32(z, step);
            p = p.add(3);
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    for (i, p) in row.chunks_exact_mut(2).enumerate() {
        for (out, v) in p.as_flattened_mut().iter_mut().zip(two.as_flattened()) {
            *out = v.wrapping_add(step.wrapping_mul(i as i32));
        }
    }
    if row.len() % 2 == 1 {
        row[pairs * 2] = cell.map(|v| v.wrapping_add(step.wrapping_mul(pairs as i32)));
    }
}
