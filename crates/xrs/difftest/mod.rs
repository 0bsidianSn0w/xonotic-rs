// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

// Reference C for the differential tests, one module per ported subsystem. Each `build` cuts the functions it
// needs out of the engine sources (difftest::function / span), renames them C_*, and compiles them with
// difftest::compile_engine_c under its own library name. Add a module here and a line to build_all.

use std::path::Path;

pub mod anim;
pub mod image;
pub mod light;
pub mod meshbuild;
pub mod msg;
pub mod particles;
pub mod sndmix;

pub fn build_all(engine: &Path, out: &Path) {
    anim::build(engine, out);
    image::build(engine, out);
    light::build(engine, out);
    meshbuild::build(engine, out);
    msg::build(engine, out);
    particles::build(engine, out);
    sndmix::build(engine, out);
}
