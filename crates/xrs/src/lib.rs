// Copyright (C) 2026 xonotic-rs contributors
//
// The ported modules of this crate carry the copyright notices of the DarkPlaces and Quake code they
// translate; see each file.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! xonotic-rs: Rust replacements for subsystems of the DarkPlaces engine, linked into the engine as one static
//! library (two Rust static libraries can't be linked into one binary: each carries its own std).
//!
//! Each module replaces one C subsystem and exports the same C functions under the same names, with
//! `#[repr(C)]` mirrors of the C structs it touches (layouts checked by static asserts on both sides).
//! Every port is exact: same results bit for bit, same order of floating point operations (SSE, no FMA), checked
//! by differential tests against the original C (tests/) and by the engine gates (tools/).

pub mod anim;
pub mod bih;
pub mod bihtrace;
pub mod brushbuild;
pub mod clents;
pub mod clip;
pub mod cltrace;
pub mod collision;
pub mod fsys;
pub mod image;
pub mod light;
pub mod matrix;
pub mod mesh;
pub mod meshbuild;
pub mod q3shader;
pub mod progs;
pub mod console;
pub mod clparse;
pub mod bspload;
pub mod cmdcvar;
pub mod clvm;
pub mod keys;
pub mod font;
pub mod world;
pub mod svphys;
pub mod svsend;
pub mod clmain;
pub mod clinput;
pub mod material;
pub mod rmain;
pub mod draw2d;
pub mod glstate;
pub mod skins;
pub mod sndmain;
pub mod modload;
pub mod lightgen;
pub mod models;
pub mod msg;
pub mod netchan;
pub mod particles;
pub mod q3load;
pub(crate) mod qcvm;
pub mod rsurf;
pub mod screen;
pub mod shadow;
pub mod skelbuild;
pub mod sndmix;
pub mod svvm;
/// C types and functions of the engine (tools/bindgen.sh)
pub mod surf;
pub mod sys;
pub mod text;
pub mod tracecache;
pub mod utf8;
pub(crate) mod v4;
pub mod vis;
pub mod vmcmds;
pub mod vmstr;

// native QuakeC (its extern "C" API is part of this library)
pub use qcjit;
