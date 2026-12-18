// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Dynamic meshes: the Rust vertex welding and triangle adding against the engine's C, on the same stream of
//! calls into two meshes (text-like quads on a grid with many repeats, random vertices, huge, negative and NaN
//! coordinates that hit the float to unsigned conversion's edges, several surfaces, growth past each power of two).
//! Compared after every call: the returned index, then at the end every array and counter of both meshes.
#![cfg(feature = "difftest")]

use xrs::mesh::*;
use xrs::sys::{model_t, msurface_t};

extern "C" {
    fn C_Mod_Mesh_IndexForVertex(m: *mut model_t, s: *mut msurface_t, x: f32, y: f32, z: f32, nx: f32, ny: f32, nz: f32, s_: f32, t: f32, u: f32, v: f32, r: f32, g: f32, b: f32, a: f32) -> i32;
    fn C_Mod_Mesh_AddTriangle(m: *mut model_t, s: *mut msurface_t, e0: i32, e1: i32, e2: i32);
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        self.u() % n
    }
}

unsafe fn arr<T: Copy>(p: *const T, n: usize) -> Vec<T> {
    if p.is_null() { vec![] } else { std::slice::from_raw_parts(p, n).to_vec() }
}

#[test]
fn meshes_match() {
    let mut rng = Rng(5);
    unsafe {
        let mut mc: Box<model_t> = Box::new(std::mem::zeroed());
        let mut mr: Box<model_t> = Box::new(std::mem::zeroed());
        let mut sc: Vec<msurface_t> = (0..64).map(|_| std::mem::zeroed()).collect();
        let mut sr: Vec<msurface_t> = (0..64).map(|_| std::mem::zeroed()).collect();
        let mut si = 0usize;
        let (mut found, mut added) = (0, 0);
        for call in 0..400_000 {
            if call % 7000 == 0 && si < 63 {
                // a new surface starts where the mesh is now
                si += 1;
                sc[si].num_firstvertex = mc.surfmesh.num_vertices;
                sr[si].num_firstvertex = mr.surfmesh.num_vertices;
            }
            let (pc, pr): (*mut msurface_t, *mut msurface_t) = (&mut sc[si], &mut sr[si]);
            if rng.n(4) == 0 {
                let n = mc.surfmesh.num_vertices.max(1) as u32;
                let e = [rng.n(n) as i32, rng.n(n) as i32, rng.n(70000) as i32];
                C_Mod_Mesh_AddTriangle(&mut *mc, pc, e[0], e[1], e[2]);
                xrs_mesh_add_triangle(&mut *mr, pr, e[0], e[1], e[2]);
                continue;
            }
            let k = rng.n(10);
            let p: [f32; 16] = match k {
                // glyph quads on a grid: many repeats
                0..=5 => {
                    let gx = rng.n(40) as f32 * 8.0;
                    let gy = rng.n(30) as f32 * 12.0;
                    [gx, gy, 0.0, 0.0, 0.0, 1.0, gx / 320.0, gy / 360.0, 0.0, 0.0, 1.0, 1.0, 1.0, [1.0, 0.5][rng.n(2) as usize], 0.0, 0.0]
                }
                6 | 7 => {
                    let mut v = [0f32; 16];
                    for x in v.iter_mut() {
                        *x = (rng.u() as f32 / u32::MAX as f32 - 0.5) * 4096.0;
                    }
                    v
                }
                // the conversion's edges
                8 => {
                    let e = [1e19f32, -1e19, f32::NAN, 9223372036854775808.0, -9223372036854775808.0, 4.3e9, -4.3e9, f32::INFINITY, -0.0];
                    let mut v = [0f32; 16];
                    v[0] = e[rng.n(9) as usize];
                    v[1] = e[rng.n(9) as usize] / 4001.0;
                    v
                }
                _ => {
                    let mut v = [0f32; 16];
                    v[0] = -(rng.n(100000) as f32) * 0.37;
                    v[3] = 1.0;
                    v
                }
            };
            let a = C_Mod_Mesh_IndexForVertex(&mut *mc, pc, p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7], p[8], p[9], p[10], p[11], p[12], p[13]);
            let b = xrs_mesh_index_for_vertex(&mut *mr, pr, p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7], p[8], p[9], p[10], p[11], p[12], p[13]);
            assert_eq!(a, b, "index differs, call {call}");
            if a + 1 == mc.surfmesh.num_vertices { added += 1 } else { found += 1 }
        }
        let (c, r) = (&mc.surfmesh, &mr.surfmesh);
        assert_eq!((c.num_vertices, c.max_vertices, c.num_vertexhashsize, c.num_triangles, c.max_triangles), (r.num_vertices, r.max_vertices, r.num_vertexhashsize, r.num_triangles, r.max_triangles));
        let nv = c.max_vertices as usize;
        let bits = |v: Vec<f32>| v.into_iter().map(f32::to_bits).collect::<Vec<_>>();
        assert_eq!(bits(arr(c.data_vertex3f, nv * 3)), bits(arr(r.data_vertex3f, nv * 3)));
        assert_eq!(bits(arr(c.data_normal3f, nv * 3)), bits(arr(r.data_normal3f, nv * 3)));
        assert_eq!(bits(arr(c.data_svector3f, nv * 3)), bits(arr(r.data_svector3f, nv * 3)));
        assert_eq!(bits(arr(c.data_texcoordtexture2f, nv * 2)), bits(arr(r.data_texcoordtexture2f, nv * 2)));
        assert_eq!(bits(arr(c.data_texcoordlightmap2f, nv * 2)), bits(arr(r.data_texcoordlightmap2f, nv * 2)));
        assert_eq!(bits(arr(c.data_lightmapcolor4f, nv * 4)), bits(arr(r.data_lightmapcolor4f, nv * 4)));
        assert_eq!(arr(c.data_vertexhash, c.num_vertexhashsize as usize), arr(r.data_vertexhash, r.num_vertexhashsize as usize));
        assert_eq!(arr(c.data_vertexhashslot, nv), arr(r.data_vertexhashslot, nv));
        let nt = c.max_triangles as usize * 3;
        assert_eq!(arr(c.data_element3s, nt), arr(r.data_element3s, nt));
        assert_eq!(arr(c.data_element3i, nt), arr(r.data_element3i, nt));
        for i in 0..64 {
            let (a, b) = (&sc[i], &sr[i]);
            assert_eq!((a.num_vertices, a.num_triangles, a.mins.map(f32::to_bits), a.maxs.map(f32::to_bits)), (b.num_vertices, b.num_triangles, b.mins.map(f32::to_bits), b.maxs.map(f32::to_bits)), "surface {i}");
        }
        assert!(found > 80_000 && added > 50_000, "found {found}, added {added}");
    }
}
