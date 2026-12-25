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
pub mod clents;
pub mod clparse;
pub mod bspload;
pub mod cmdcvar;
pub mod clvm;
pub mod keys;
pub mod font;
pub mod world;
pub mod svphys;
pub mod clmain;
pub mod clinput;
pub mod console;
pub mod draw2d;
pub mod glstate;
pub mod sndmain;
pub mod fsys;
pub mod image;
pub mod light;
pub mod lightgen;
pub mod material;
pub mod rmain;
pub mod meshbuild;
pub mod modload;
pub mod models;
pub mod msg;
pub mod netchan;
pub mod particles;
pub mod particles_spawn;
pub mod progs;
pub mod q3load;
pub mod q3shader;
pub mod rsurf;
pub mod screen;
pub mod shadow;
pub mod surf;
pub mod sndmix;
pub mod vmcmds;
pub mod svsend;
pub mod vmstr;

pub fn build_all(engine: &Path, out: &Path) {
    anim::build(engine, out);
    clents::build(engine, out);
    clparse::build(engine, out);
    bspload::build(engine, out);
    cmdcvar::build(engine, out);
    clvm::build(engine, out);
    keys::build(engine, out);
    font::build(engine, out);
    world::build(engine, out);
    svphys::build(engine, out);
    clmain::build(engine, out);
    clinput::build(engine, out);
    console::build(engine, out);
    draw2d::build(engine, out);
    glstate::build(engine, out);
    sndmain::build(engine, out);
    fsys::build(engine, out);
    image::build(engine, out);
    light::build(engine, out);
    material::build(engine, out);
    rmain::build(engine, out);
    meshbuild::build(engine, out);
    modload::build(engine, out);
    models::build(engine, out);
    lightgen::build(engine, out);
    msg::build(engine, out);
    netchan::build(engine, out);
    particles::build(engine, out);
    particles_spawn::build(engine, out);
    progs::build(engine, out);
    q3load::build(engine, out);
    q3shader::build(engine, out);
    rsurf::build(engine, out);
    screen::build(engine, out);
    shadow::build(engine, out);
    surf::build(engine, out);
    sndmix::build(engine, out);
    vmcmds::build(engine, out);
    svsend::build(engine, out);
    vmstr::build(engine, out);
}
