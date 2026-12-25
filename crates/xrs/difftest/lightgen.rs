// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/lightgen_diff.rs: Mod_GenerateLightmaps of model_shared.c with everything it calls there,
// compiled twice as in models.rs, with lightgen_scene.c around it.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// from `a` up to (not including) `b`
fn until(src: &str, a: &str, b: &str) -> String {
    let s = span(src, a, b);
    s[..s.len() - b.len()].to_string()
}

const RENAMED: &[&str] = &[
    // state
    "loadmodel", "xrs_lightgen_env", "tempmempool", "cl", "vid", "mod_q3bsp_nolightmaps", "r_shadow_lightattenuationdividebias", "r_shadow_lightattenuationlinearscale", "mod_generatelightmaps_lightmaptriangles", "lmaxis",
    "mod_generatelightmaps_unitspersample", "mod_generatelightmaps_borderpixels", "mod_generatelightmaps_texturesize", "mod_generatelightmaps_lightmapsamples", "mod_generatelightmaps_vertexsamples",
    "mod_generatelightmaps_gridsamples", "mod_generatelightmaps_lightmapradius", "mod_generatelightmaps_vertexradius", "mod_generatelightmaps_gridradius",
    // functions
    "_Mem_Alloc", "_Mem_Free", "_Mem_AllocPool", "_Mem_FreePool", "Con_Print", "Con_Printf", "Con_DPrintf", "Host_Error", "Sys_Error", "dpsnprintf", "dp__strlcpy", "va", "xrs_vmstr_truncated", "R_Shadow_GetRTLightInfo", "SVBSP_Init",
    "SVBSP_AddPolygon", "Mod_AllocLightmap_Init", "Mod_AllocLightmap_Free", "Mod_AllocLightmap_Reset", "Mod_AllocLightmap_Block", "R_AllocTexturePool", "R_LoadTexture2D", "R_FreeTexture",
    "R_Mesh_DestroyMeshBuffer", "PolygonF_Divide",
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    println!("cargo:rerun-if-changed={}", engine.join("xrs_lightgen.h").display());
    println!("cargo:rerun-if-changed=difftest/lightgen_scene.c");
    let (shared, svbsp, polygon) = (read("model_shared.c"), read("svbsp.c"), read("polygon.c"));
    let common = include_str!("models_scene.c").split_once("// THE COMMON PART\n").expect("marker").0;
    let scene = include_str!("lightgen_scene.c");

    let mut trees = function(&polygon, "void PolygonF_Divide(");
    trees += "#undef SVBSP_Init\n#undef SVBSP_AddPolygon\n#define SVBSP_Init Original_Init\n#define SVBSP_AddPolygon Original_AddPolygon\n";
    trees += &svbsp[svbsp.find("#define MAX_SVBSP_POLYGONPOINTS").expect("svbsp.c")..];
    trees += "#undef SVBSP_Init\n#undef SVBSP_AddPolygon\n#define SVBSP_Init TEST_NAME(SVBSP_Init)\n#define SVBSP_AddPolygon TEST_NAME(SVBSP_AddPolygon)\n";
    let reference = until(&shared, "typedef struct lightmapsample_s", "extern cvar_t mod_q3bsp_nolightmaps;")
        + &until(&shared, "#else\nstatic void Mod_GenerateLightmaps(model_t *model)\n", "#endif\n\nstatic void Mod_GenerateLightmaps_f").replacen("#else\n", "", 1);
    let port = until(&shared, "// xonotic-rs: crates/xrs/src/lightgen\n", "#else\nstatic void Mod_GenerateLightmaps(model_t *model)");

    for (p, define) in [("C_lightgen_", ""), ("R_lightgen_", "#define XRS_RUST 1\n")] {
        let mut c = String::from(define);
        for n in RENAMED {
            c += &format!("#define {n} {}{n}\n", p);
        }
        c += "#include \"quakedef.h\"\n#include \"r_shadow.h\"\n#include \"image.h\"\n#include \"svbsp.h\"\n#include \"polygon.h\"\n#ifdef XRS_RUST\n#include \"xrs_lightgen.h\"\n#endif\n#include <stdlib.h>\n#include <stddef.h>\n";
        c += &format!("#define TEST_NAME(name) {p}##name\n#define Original_Init {p}Original_Init\n#define Original_AddPolygon {p}Original_AddPolygon\n");
        let (stubs, tests) = scene.split_once("// THE SLICES\n").expect("marker");
        let helpers = if define.is_empty() { "" } else { "static void *xrs_models_alloc(mempool_t *pool, size_t size) { return Mem_Alloc(pool, size); }\nstatic void xrs_models_free(void *data) { Mem_Free(data); }\n" };
        for part in [common, &trees, stubs, if define.is_empty() { &reference } else { &port }, helpers, tests] {
            c += part;
        }
        compile_engine_c(engine, out, if define.is_empty() { "xrs_c_lightgen" } else { "xrs_c_lightgen_glue" }, &c);
    }
}
