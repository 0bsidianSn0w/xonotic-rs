// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/bspload_diff.rs: all of model_brush.c, in the surroundings that bspload.c gives it (no shaders,
// files or renderer). Compiled twice: C_ is the original C, R_ has the engine's side of the port, which calls the Rust.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    for f in ["bspfile.h", "mathlib.h", "model_brush.h", "model_shared.h", "model_q1bsp.h", "model_q2bsp.h", "model_q3bsp.h", "collision.h", "bih.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
    }
    let harness_file = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/bspload.c");
    println!("cargo:rerun-if-changed={}", harness_file.display());
    let harness = std::fs::read_to_string(harness_file).unwrap();
    let (mb, ms, msg, common, mathlib) = (read("model_brush.c"), read("model_shared.c"), read("com_msg.c"), read("common.c"), read("mathlib.c"));

    // functions that the loaders call: always the C, with names of their own
    let mut helpers = String::new();
    let mut add = |src: &str, signature: &str, name: &str| {
        helpers += &format!("#undef {name}\n#define {name} X(bspl_{name})\n");
        helpers += &function(src, signature);
    };
    add(&msg, "short BuffLittleShort (", "BuffLittleShort");
    add(&msg, "int BuffLittleLong (", "BuffLittleLong");
    add(&msg, "float BuffLittleFloat (", "BuffLittleFloat");
    add(&common, "qbool COM_ParseToken_Simple(", "COM_ParseToken_Simple");
    add(&msg, "void MSG_BeginReading(", "MSG_BeginReading");
    add(&msg, "void MSG_InitReadBuffer (", "MSG_InitReadBuffer");
    add(&msg, "int MSG_ReadLittleShort(", "MSG_ReadLittleShort");
    add(&msg, "int MSG_ReadLittleLong (", "MSG_ReadLittleLong");
    add(&msg, "float MSG_ReadLittleFloat (", "MSG_ReadLittleFloat");
    add(&msg, "size_t MSG_ReadBytes (", "MSG_ReadBytes");
    add(&mathlib, "unsigned int CeilPowerOf2(", "CeilPowerOf2");
    add(&mathlib, "void PlaneClassify(", "PlaneClassify");
    add(&mathlib, "int BoxOnPlaneSide(", "BoxOnPlaneSide");
    add(&mathlib, "void BoxFromPoints(", "BoxFromPoints");
    add(&ms, "void Mod_AllocSurfMesh(", "Mod_AllocSurfMesh");
    add(&ms, "void Mod_BuildNormals(", "Mod_BuildNormals");
    add(&ms, "void Mod_BuildTextureVectorsFromNormals(", "Mod_BuildTextureVectorsFromNormals");
    add(&ms, "qbool Mod_ValidateElements(", "Mod_ValidateElements");
    add(&ms, "texture_shaderpass_t *Mod_CreateShaderPass(", "Mod_CreateShaderPass");
    add(&ms, "void Mod_AllocLightmap_Reset(", "Mod_AllocLightmap_Reset");
    add(&ms, "void Mod_AllocLightmap_Init(", "Mod_AllocLightmap_Init");
    add(&ms, "qbool Mod_AllocLightmap_Block(", "Mod_AllocLightmap_Block");

    // a face can be as high as the lightmap or higher, for which the C has no row and uses the memory behind them
    helpers += "static qbool bspl_allocblock(mod_alloclightmap_state_t *s, int w, int h, int *x, int *y)
{
	if (h < s->height)
		return Mod_AllocLightmap_Block(s, w, h, x, y);
	if (s->currentY + h > s->height)
		return false;
	*x = 0;
	*y = s->currentY;
	s->currentY += h;
	return true;
}
#undef Mod_AllocLightmap_Block
#define Mod_AllocLightmap_Block bspl_allocblock
";

    // the global names of the file itself: its functions and cvars
    let mut names = Vec::new();
    for line in mb.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let name = match words[..] {
            ["cvar_t", name, "=", ..] => name,
            [kind, rest, ..] if ["void", "int", "bih_t", "qbool"].contains(&kind) && line.contains('(') && !line.ends_with(';') => rest.trim_start_matches('*').split('(').next().unwrap(),
            _ => continue,
        };
        if !line.starts_with([' ', '\t']) && !names.contains(&name) {
            names.push(name);
        }
    }
    assert!(names.contains(&"Mod_Q1BSP_Load") && names.contains(&"r_novis"));
    // (from the start, so that the headers declare them)
    let own: String = names.iter().map(|name| format!("#define {name} X(bspl_{name})\n")).collect();

    for (prefix, define, name) in [("C_", "", "xrs_c_bspload"), ("R_", "#define XRS_RUST\n", "xrs_r_bspload")] {
        let c = format!("#define X(name) X1({prefix}, name)\n#define X1(a, b) X2(a, b)\n#define X2(a, b) a##b\n{own}{}", harness.replace("@ENGINE@", &format!("{helpers}\n{define}{mb}\n")));
        compile_engine_c(engine, out, name, &c);
    }
}
