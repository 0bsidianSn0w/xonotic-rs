// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/anim_diff.rs
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

pub fn build(engine: &Path, out: &Path) {
    let read = |name: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(name).display());
        std::fs::read_to_string(engine.join(name)).unwrap()
    };
    let alias = read("model_alias.c");
    let generic = read("mod_skeletal_animatevertices_generic.c");
    let sse = read("mod_skeletal_animatevertices_sse.c");
    let mathlib = read("mathlib.c");
    let matrixlib = read("matrixlib.c");

    let mut c = String::from("#include \"quakedef.h\"\n#ifdef SSE_POSSIBLE\n#include <xmmintrin.h>\n#endif\n");
    // the variables both sides read, set by the test
    for n in ["bone", "bonecomponent", "bonevalue", "translatex", "translatey", "translatez"] {
        c += &format!("cvar_t r_skeletal_debug{n};\nvoid xrs_test_anim_debug{n}(float v) {{ r_skeletal_debug{n}.value = v; r_skeletal_debug{n}.integer = (int)v; }}\n");
    }
    c += "float mod_md3_sin[320];\nvoid xrs_test_anim_init(void) { int i; for (i = 0;i < 320;i++) mod_md3_sin[i] = sin(i * M_PI * 2.0f / 256.0); }\n";
    c += &span(&mathlib, "float m_bytenormals[NUMVERTEXNORMALS][3] =", "};\n");
    // scratch memory for each side, never the previous call's contents
    // (only the bytes asked for: after one huge model, filling the whole buffer made millions of small calls take minutes)
    for n in ["C_Mod_Skeletal_AnimateVertices_AllocBuffers", "Mod_Skeletal_AnimateVertices_AllocBuffers"] {
        c += &format!("void *{n}(size_t n) {{ static void *p; static size_t size; if (size < n) {{ free(p); p = malloc(n); size = n; }} memset(p, 0xAA, n); return p; }}\n");
    }
    let mut code = String::new();
    code += &format!("static {}", function(&mathlib, "void R_ConcatTransforms ("));
    code += &format!("static {}", function(&matrixlib, "void Matrix4x4_ToArray12FloatD3D("));
    code += &function(&alias, "void Mod_Skeletal_BuildTransforms(");
    code += &function(&alias, "void Mod_MD3_AnimateVertices(");
    code += &function(&alias, "void Mod_MDL_AnimateVertices(");
    code += "#ifdef SSE_POSSIBLE\n";
    code += &function(&sse, "void Mod_Skeletal_AnimateVertices_SSE(");
    code += "#endif\n";
    // last: it leaves its macros defined
    code += &function(&generic, "void Mod_Skeletal_AnimateVertices_Generic(");
    for n in ["Mod_Skeletal_", "Mod_MD3_", "Mod_MDL_", "R_ConcatTransforms", "Matrix4x4_ToArray12FloatD3D"] {
        code = code.replace(n, &format!("C_{n}"));
    }
    c += &code;
    compile_engine_c(engine, out, "xrs_anim_ref", &c);
}
