// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The modeldecompile command: writes a model as OBJ, and a skeletal model also as SMD files with the scripts of the
//! model compilers. [`crate::q3shader`] writes the geometry.

use super::env::{copy_text, same, Env, MAX_QPATH};
use crate::sys::{animscene_t, model_t};
use core::ffi::{c_char, c_int, c_void};

type Name = [c_char; MAX_QPATH];

/// A text that is made piece by piece, 16 KB at most
struct Script {
    text: [c_char; 16384],
    len: usize,
}

impl Script {
    /// room for one more line with a full name
    fn room(&self) -> bool {
        self.len < self.text.len() - 100
    }
    fn rest(&mut self) -> (*mut c_char, usize) {
        (self.text[self.len..].as_mut_ptr(), self.text.len() - self.len)
    }
    /// what dpsnprintf returned: the length of the text, or -1 if it was too long
    fn added(&mut self, len: c_int) {
        self.len += len.max(0) as usize;
    }
    unsafe fn write(&self, env: &Env, format: *const c_char, basename: &Name) {
        if self.len > 0 {
            let mut path = [0 as c_char; 1024];
            (env.snprintf)(path.as_mut_ptr(), path.len(), format, basename.as_ptr());
            (env.writefile)(path.as_ptr(), self.text.as_ptr() as *const c_void, self.len as i64);
        }
    }
}

/// The name of a frame, which has 32 characters. What `name` had behind its end stays: the C looks there, see
/// the comment about the wrong name.
unsafe fn set_name(name: &mut Name, scene: &animscene_t) {
    copy_text(name.as_mut_ptr(), scene.name.as_ptr(), name.len());
}

/// The length of a name without its digits at the end. A name of digits only stays whole.
fn without_digits(name: &Name) -> usize {
    let len = name.iter().position(|&c| c == 0).unwrap_or(0);
    let digits = name[..len].iter().rev().take_while(|&&c| (c as u8).is_ascii_digit()).count();
    if digits == len { len } else { len - digits }
}

/// `Mod_Decompile_f` with the model it has loaded
///
/// # Safety
/// `env` as the engine sets it up, a model of the cache, a C string of less than MAX_QPATH characters.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_decompile(env: *const Env, model: *mut model_t, inname: *const c_char) {
    let env = &*env;
    let m = &*model;
    let (mut basename, mut outname, mut mtlname): (Name, Name, Name) = ([0; MAX_QPATH], [0; MAX_QPATH], [0; MAX_QPATH]);
    (env.stripextension)(inname, basename.as_mut_ptr(), MAX_QPATH);
    if m.brush.submodel != 0 {
        // if we're decompiling a submodel, be sure to give it a proper name based on its parent
        (env.stripextension)(env.mapname, outname.as_mut_ptr(), MAX_QPATH);
        (env.snprintf)(basename.as_mut_ptr(), MAX_QPATH, c"%s/%s".as_ptr(), outname.as_ptr(), m.name.as_ptr());
    }
    if m.surfmesh.num_triangles == 0 {
        (env.print)(c"Empty model (or sprite)\n".as_ptr());
        return;
    }
    let base = basename.as_ptr();

    // export OBJ if possible (not on sprites)
    (env.snprintf)(outname.as_mut_ptr(), MAX_QPATH, c"%s_decompiled.obj".as_ptr(), base);
    (env.snprintf)(mtlname.as_mut_ptr(), MAX_QPATH, c"%s_decompiled.mtl".as_ptr(), base);
    (env.decompile_obj)(model, outname.as_ptr(), mtlname.as_ptr(), inname);

    // export SMD if possible (only for skeletal models)
    if m.num_bones == 0 {
        return;
    }
    (env.snprintf)(outname.as_mut_ptr(), MAX_QPATH, c"%s_decompiled/ref1.smd".as_ptr(), base);
    (env.decompile_smd)(model, outname.as_ptr(), 0, 1, true);
    let [mut zym, mut dpm, mut groups] = [0; 3].map(|_| Script { text: [0; 16384], len: 0 });
    let (out, size) = zym.rest();
    zym.added((env.snprintf)(out, size, c"output out.zym\nscale 1\norigin 0 0 0\nmesh ref1.smd\n".as_ptr()));
    let (out, size) = dpm.rest();
    dpm.added((env.snprintf)(out, size, c"outputdir .\nmodel out\nscale 1\norigin 0 0 0\nscene ref1.smd\n".as_ptr()));

    let scenes = if m.numframes > 0 { core::slice::from_raw_parts(m.animscenes, m.numframes as usize) } else { &[] };
    let (mut name, mut other): (Name, Name) = ([0; MAX_QPATH], [0; MAX_QPATH]);
    let mut i = 0;
    while i < scenes.len() {
        let scene = &scenes[i];
        let first = scene.firstframe;
        let mut next = i + 1;
        let mut count = scene.framecount;
        set_name(&mut name, scene);
        if count <= 1 {
            // individual frame, check for additional frames with same name
            let mut k = without_digits(&name);
            if k > 0 && name[k - 1] == b'_' as c_char {
                k -= 1;
            }
            name[k] = 0;
            count = m.num_poses.wrapping_sub(first);
            while next < scenes.len() {
                set_name(&mut other, &scenes[next]);
                let mut k = without_digits(&other);
                // the C looks for the _ in the wrong name, even behind its end
                if k > 0 && name[k - 1] == b'_' as c_char {
                    k -= 1;
                }
                other[k] = 0;
                if !same(other.as_ptr(), name.as_ptr()) || scenes[next].framecount > 1 {
                    count = scenes[next].firstframe.wrapping_sub(first);
                    break;
                }
                next += 1;
            }
            // if it's only one frame, use the original frame name
            if next == i + 1 {
                set_name(&mut name, scene);
            }
        }
        i = next;
        (env.snprintf)(outname.as_mut_ptr(), MAX_QPATH, c"%s_decompiled/%s.smd".as_ptr(), base, name.as_ptr());
        (env.decompile_smd)(model, outname.as_ptr(), first, count, false);
        let (rate, looping) = (scene.framerate as f64, scene.loop_);
        for script in [&mut zym, &mut dpm] {
            if script.room() {
                let (out, size) = script.rest();
                let end = if looping != 0 { c"" } else { c" noloop" };
                script.added((env.snprintf)(out, size, c"scene %s.smd fps %g %s\n".as_ptr(), name.as_ptr(), rate, end.as_ptr()));
            }
        }
        if groups.room() {
            let (out, size) = groups.rest();
            groups.added((env.snprintf)(out, size, c"%d %d %f %d // %s\n".as_ptr(), first, count, rate, looping, name.as_ptr()));
        }
    }
    zym.write(env, c"%s_decompiled/out_zym.txt".as_ptr(), &basename);
    dpm.write(env, c"%s_decompiled/out_dpm.txt".as_ptr(), &basename);
    groups.write(env, c"%s_decompiled.framegroups".as_ptr(), &basename);
}
