// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/light_diff.rs: the light sampling of model_brush.c and r_shadow.c, and the bone loop of
// skel_build (clvm_cmds.c; svvm_cmds.c must have the same one). Engine globals and functions the slices use are
// renamed too, and set or answered by the test.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// the original loop, on the !XRS_RUST side
fn skel_loop(src: &str) -> String {
    let f = &src[src.find("_skel_build(prvm_prog_t *prog)\n{").expect("skel_build")..];
    span(f, "\tfor (bonenum = firstbone;bonenum <= lastbone;bonenum++)\n", "\n\t}\n")
}

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    for h in ["client.h", "render.h", "r_shadow.h", "model_brush.h", "model_shared.h", "model_q3bsp.h", "mathlib.h", "zone.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(h).display());
    }
    let (brush, shadow, matrix, zone) = (read("model_brush.c"), read("r_shadow.c"), read("matrixlib.c"), read("zone.c"));
    let (client, server) = (skel_loop(&read("clvm_cmds.c")), skel_loop(&read("svvm_cmds.c")));
    assert_eq!(client, server, "the client's and the server's skel_build loops must be the same: they share xrs_skel_build");

    let mut c = String::from("#include \"quakedef.h\"\n#include \"r_shadow.h\"\n#include \"cl_collision.h\"\n");
    // after the headers, so only the slices below see the new names
    for n in [
        "Matrix4x4_Transform", "Matrix4x4_FromOriginQuat", "Matrix4x4_FromBonePose7s", "Matrix4x4_Accumulate", "Matrix4x4_Normalize3", "Matrix4x4_Interpolate",
        "Mem_ExpandableArray_IndexRange", "Mem_ExpandableArray_RecordAtIndex", "R_CompleteLightPoint", "CL_TraceLine", "r_refdef", "mod_md3_sin",
        "r_shadow_worldlightsarray", "r_shadow_lightattenuationlinearscale", "r_shadow_lightattenuationdividebias", "r_shadow_lightintensityscale", "collision_extendmovelength",
    ] {
        c += &format!("#define {n} C_light_{n}\n");
    }
    c += "r_refdef_t r_refdef;\nfloat mod_md3_sin[320];\nstatic memexpandablearray_t r_shadow_worldlightsarray;\n\
          static cvar_t r_shadow_lightattenuationlinearscale, r_shadow_lightattenuationdividebias, r_shadow_lightintensityscale, collision_extendmovelength;\n\
          static qbool (*light_blocked)(const float *p, const float *o);\n\
          static trace_t CL_TraceLine(const vec3_t start, const vec3_t end, int type, prvm_edict_t *passedict, int a, int b, int c, float extend, qbool d, qbool e, int *f, qbool g, qbool h)\n\
          { trace_t t; memset(&t, 0, sizeof(t)); t.fraction = light_blocked(start, end) ? 0.5f : 1.0f; return t; }\n";
    for f in ["void Matrix4x4_Transform (const matrix4x4_t *in, const float v[3], float out[3])\n", "void Matrix4x4_FromOriginQuat(", "void Matrix4x4_FromBonePose7s(", "void Matrix4x4_Accumulate (", "void Matrix4x4_Normalize3 (", "void Matrix4x4_Interpolate ("] {
        c += &function(&matrix, f);
    }
    c += &function(&zone, "size_t Mem_ExpandableArray_IndexRange(");
    c += &function(&zone, "void *Mem_ExpandableArray_RecordAtIndex(");
    c += &function(&brush, "static int Mod_BSP_LightPoint_RecursiveBSPNode(");
    // the first match is the original, on the !XRS_RUST side
    c += &function(&brush, "static void Mod_BSP_LightPoint(").replace("static void Mod_BSP_LightPoint(", "void C_Mod_BSP_LightPoint(");
    c += &function(&brush, "static void Mod_Q3BSP_LightPoint(").replace("static void Mod_Q3BSP_LightPoint(", "void C_Mod_Q3BSP_LightPoint(");
    c += &function(&shadow, "void R_CompleteLightPoint(");
    c += &format!(
        "void C_skel_build(const model_t *model, skeleton_t *skeleton, int firstbone, int lastbone, const frameblend_t *frameblend, int numblends, float retainfrac)\n\
         {{\n\tint bonenum, blendindex;\n\tmatrix4x4_t bonematrix, matrix;\n{client}}}\n"
    );
    c += "void C_light_setup(const float *sintable, const float *styles, model_t *world, const memexpandablearray_t *worldlights, rtlight_t **lights, int numlights, qbool rtworld, float linear, float bias, float scale, qbool (*blocked)(const float *, const float *))\n\
          {\n\tmemcpy(mod_md3_sin, sintable, sizeof(mod_md3_sin));\n\tmemcpy(r_refdef.scene.rtlightstylevalue, styles, sizeof(r_refdef.scene.rtlightstylevalue));\n\
          \tr_refdef.scene.worldmodel = world;\n\tif (worldlights) r_shadow_worldlightsarray = *worldlights;\n\
          \tmemcpy(r_refdef.scene.lights, lights, numlights * sizeof(*lights));\n\tr_refdef.scene.numlights = numlights;\n\tr_refdef.scene.rtworld = rtworld;\n\
          \tr_shadow_lightattenuationlinearscale.value = linear;\n\tr_shadow_lightattenuationdividebias.value = bias;\n\tr_shadow_lightintensityscale.value = scale;\n\tlight_blocked = blocked;\n}\n";
    compile_engine_c(engine, out, "xrs_c_light", &c);
}
