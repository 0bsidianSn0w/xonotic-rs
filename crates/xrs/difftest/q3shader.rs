// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/q3shader_diff.rs: the functions of model_shared.c that src/q3shader/ replaces, compiled
// twice. With the prefix C_q3_ it is the original code, with R_q3_ and XRS_RUST the engine's side that calls the
// Rust, so that is tested too. Both run on the same fakes (q3shader_fakes.h): files, cvars, textures, allocations.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let model = read("model_shared.c");
    let common = read("common.c");
    let zone = read("zone.c");
    let matrix = read("matrixlib.c");
    let math = read("mathlib.c");
    read("model_shared.h");
    read("r_qshader.h");
    println!("cargo:rerun-if-changed=difftest/q3shader_fakes.h");
    println!("cargo:rustc-link-lib=z");
    let fakes = include_str!("q3shader_fakes.h");

    // `a` up to but not including `b`
    let part = |a: &str, b: &str| span(&model, a, b).strip_suffix(b).unwrap().to_string();
    let mut body = part("static mempool_t* q3shaders_mem;", "static void mod_start(void)");
    body += &part("typedef void (*mod_framegroupify_parsegroups_t)", "#ifndef XRS_RUST\nstatic void Mod_FindPotentialDeforms(");
    body += &part("#ifndef XRS_RUST\nstatic int Mod_LoadQ3Shaders_EnumerateWaveFunc(", "void Mod_LoadCustomMaterial(");
    body += &part("skinfile_t *Mod_LoadSkinFiles(void)", "void Mod_FreeSkinFiles(");
    body += &part("static void Mod_Decompile_OBJ(", "/*\n================\nMod_Decompile_f\n");

    let mut shared = format!("static {}", function(&common, "size_t dp__strlcpy(char *dst"));
    for f in ["void Mem_ExpandableArray_NewArray(", "void *Mem_ExpandableArray_AllocRecord("] {
        shared += &format!("static {}", function(&zone, f));
    }
    for f in ["void Matrix4x4_ToArray12FloatGL(", "void Matrix4x4_FromOriginQuat(", "void Matrix4x4_FromBonePose7s("] {
        shared += &format!("static {}", function(&matrix, f));
    }
    shared += &format!("static {}", span(&math, "void AnglesFromVectors (", "#endif\n}\n"));

    let code = |side: &str, define: &str, body: &str| {
        format!("#define {define}\n#include \"quakedef.h\"\n#include \"image.h\"\n#include \"r_shadow.h\"\n#define SIDE(name) {side}_q3_##name\n{fakes}\n{shared}\n{body}\nQ3T_EXPORTS\n")
    };
    // parameters are read before they were set: that is stack garbage in the C
    let start = "\tMod_FreeQ3Shaders();\n\n\tq3shaders_mem = Mem_AllocPool";
    // the last one: the first is the side that calls the Rust
    let i = body.rfind(start).unwrap();
    let original = format!("{}\tmemset(parameter, 0, sizeof(parameter));\n{}", &body[..i], &body[i..]);
    compile_engine_c(engine, out, "xrs_c_q3shader", &code("C", "Q3T_ORIGINAL", &original));
    compile_engine_c(engine, out, "xrs_c_q3shader_rust", &code("R", "XRS_RUST", &body));
}
