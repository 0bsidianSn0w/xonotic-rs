// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/rmain2_diff.rs: the parts of gl_rmain.c that src/rmain2/ replaces. As in rmain.rs the same
// slices are compiled twice, as the original C (C_rmain2_*) and as the engine's side of the port (R_rmain2_*), with
// rmain2_scene.c around them.
//
// Patches to the reference:
// - R_VisibleSurfacesSorted keeps a buffer from call to call, which has to outlast the memory of a scene: calloc.
// - qsort puts entities with the same model and skin in any order: a stable sort (as glibc's was until 2.37).
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// from `a` up to (not including) `b`
fn until(src: &str, a: &str, b: &str) -> String {
    let s = span(src, a, b);
    s[..s.len() - b.len()].to_string()
}

/// from an `#ifndef XRS_RMAIN2` that is followed by `start` to its `#endif`: both sides
fn both(src: &str, start: &str) -> String {
    let at = src.find(&format!("#ifndef XRS_RMAIN2\n{start}")).unwrap_or_else(|| panic!("{start}"));
    let mut depth = 0;
    let mut out = String::new();
    for l in src[at..].lines() {
        out += l;
        out.push('\n');
        if l.starts_with("#if") {
            depth += 1;
        } else if l.starts_with("#endif") {
            depth -= 1;
            if depth == 0 {
                return out;
            }
        }
    }
    panic!("no #endif: {start}");
}

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    for h in ["render.h", "r_stats.h", "r_textures.h", "r_shadow.h", "gl_backend.h", "model_shared.h", "matrixlib.h", "client.h", "vid.h", "xrs_material.h", "xrs_rmain.h", "xrs_rmain2.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(h).display());
    }
    println!("cargo:rerun-if-changed=difftest/rmain2_scene.c");
    let (rmain, matrixlib, mathlib, zone, polygon) = (read("gl_rmain.c"), read("matrixlib.c"), read("mathlib.c"), read("zone.c"), read("polygon.c"));
    let scene = include_str!("rmain2_scene.c");

    let types = until(&rmain, "typedef struct r_glsl_permutation_s", "#define SHADERPERMUTATION_HASHSIZE") + "#define SHADERPERMUTATION_HASHSIZE 256\n";
    let matrix = &matrixlib[matrixlib.find("const matrix4x4_t identitymatrix").expect("identitymatrix")..];
    let mut shared = String::from(matrix);
    for f in ["void VectorVectors(", "void AngleVectors (", "void AngleVectorsFLU (", "void AngleVectorsDuke3DFLU (", "void PlaneClassify("] {
        if mathlib.contains(&format!("\n{f}")) {
            shared += &function(&mathlib, f);
        }
    }
    shared += &span(&mathlib, "void AnglesFromVectors (", "\n#endif\n}\n");
    shared += &until(&zone, "void Mem_ExpandableArray_NewArray(", "void Mem_ExpandableArray_FreeArray(");
    shared += &until(&zone, "void *Mem_ExpandableArray_AllocRecord(", "// used for temporary memory allocations around the engine");

    let mut code = String::new();
    // program.rs
    code += &until(&rmain, "/// information about each possible shader permutation\nr_glsl", "#ifndef XRS_RMAIN2\nstatic r_glsl_permutation_t *R_GLSL_FindPermutation(");
    code += &both(&rmain, "static r_glsl_permutation_t *R_GLSL_FindPermutation(");
    code += "// COMPILE\n";
    code += &until(&rmain, "#ifdef XRS_RUST\n// xonotic-rs: material/uniforms.rs remembers", "#ifndef XRS_RMAIN2\nstatic void R_SetupShader_SetPermutationGLSL(");
    code += &both(&rmain, "static void R_SetupShader_SetPermutationGLSL(");
    code += &function(&rmain, "void R_GLSL_Restart_f(");
    code += &both(&rmain, "void R_SetupShader_Generic(");
    code += &function(&rmain, "void R_SetupShader_Generic_NoTexture(");
    code += &both(&rmain, "void R_SetupShader_DepthOrShadow(");
    code += "#ifdef XRS_RUST\n";
    code += &function(&rmain, "static void R_BindSkeletalUniformBlock(");
    code += &function(&rmain, "static void *R_Main_Alloc(");
    code += &function(&rmain, "static void R_Main_Free(");
    code += "#endif\n";
    code += &function(&rmain, "void R_SetupShader_DeferredLight(");
    // view.rs
    code += &both(&rmain, "static void R_Main_ResizeViewCache(");
    code += "float viewscalefpsadjusted = 1.0f;\n";
    for f in ["void R_SetupView(", "void R_RenderView_UpdateViewVectors(", "void R_RenderTarget_FreeUnused(", "static void R_CalcTexCoordsForView(", "r_rendertarget_t *R_RenderTarget_Get("] {
        code += &both(&rmain, f);
    }
    // visit.rs
    code += &function(&rmain, "void R_AnimCache_CacheVisibleEntities(");
    for f in ["static int R_DrawBrushModelsSky ", "static void R_DrawModels(", "static void R_DrawModelsDepth(", "static void R_DrawModelsDebug(", "static void R_DrawModelsAddWaterPlanes(", "static float irisvecs", "void R_HDR_UpdateIrisAdaptation(", "static int R_SortEntities_Compare("] {
        code += &both(&rmain, f);
    }
    // surfaces.rs
    code += &until(&rmain, "int r_maxsurfacelist = 0;", "#ifndef XRS_RMAIN2\n/// xonotic-rs: sortedpos");
    code += &both(&rmain, "/// xonotic-rs: sortedpos");
    // post.rs and water.rs
    for f in ["static void R_Water_StartFrame(", "static void R_Water_ProcessPlanes(", "static void R_Bloom_StartFrame(", "static void R_Bloom_MakeTexture(", "static qbool R_BlendView_IsTrivial(", "static void R_MotionBlurView(", "static void R_BlendView("] {
        code += &both(&rmain, f);
    }
    // decals.rs
    code += &format!("#ifndef XRS_RUST\n{}{}#endif\n", function(&rmain, "float RSurf_FogVertex("), function(&polygon, "int PolygonF_Clip("));
    code += &until(&rmain, "void R_DecalSystem_Reset(", "static void R_DrawModelDecals(void)");
    // tables.rs
    code += &function(&rmain, "static void R_BuildNormalizationCube(");
    code += &format!("#ifdef XRS_RMAIN2\n{}#endif\n", function(&rmain, "static void R_TraceFogTexture("));
    code += &function(&rmain, "static void R_BuildFogTexture(");
    code += &function(&rmain, "static void R_BuildFogHeightTexture(");
    code += "static void test_planepvs(r_waterstate_waterplane_t *p, const float *center)\n{\n";
    code += &both(&rmain, "\tif(!(p->materialflags & MATERIALFLAG_CAMERA))");
    code += "}\n";
    code += &until(&rmain, "#ifdef XRS_RMAIN2\n// xonotic-rs: what crates/xrs/src/rmain2 uses", "void R_DrawCustomSurface(");

    let patch = |s: &mut String, a: &str, b: &str| {
        assert!(s.contains(a), "{a}");
        *s = s.replace(a, b);
    };
    patch(&mut code, "Mem_Alloc(r_main_mempool, maxwords * sizeof(uint64_t))", "calloc(maxwords, sizeof(uint64_t))");
    patch(&mut code, "Mem_Free(bits)", "free(bits)");
    patch(&mut code, "qsort(r_refdef.scene.entities,", "stable_sort(r_refdef.scene.entities,");

    // everything with external linkage gets a prefix: what the scene defines, and what is in the slices
    let mut names: Vec<String> = Vec::new();
    let mut add = |n: &str| {
        let n = n.trim_matches(|c: char| !c.is_alphanumeric() && c != '_').to_string();
        if !n.is_empty() && !names.contains(&n) {
            names.push(n);
        }
    };
    for l in shared.lines().chain(code.lines()).chain(scene.lines()) {
        let external = ["void ", "unsigned char ", "char ", "int ", "double ", "float ", "qbool ", "size_t ", "const matrix4x4_t ", "r_rendertarget_t ", "r_glsl_permutation_t ", "memexpandablearray_t ", "const xrs_", "cvar_t ", "rsurfacestate_t ", "r_refdef_t ", "viddef_t ", "client_state_t ", "client_static_t ", "r_decalsystem_splatqueue_t ", "host_static_t ", "r_framebufferstate_t ", "mempool_t ", "rtexturepool_t ", "rtexture_t ", "matrix4x4_t ", "unsigned short ", "const float ", "const msurface_t "];
        if !external.iter().any(|t| l.starts_with(t)) || l.contains(" TEST_NAME") {
            continue;
        }
        let variables = l.split('=').next().unwrap();
        if let Some(paren) = variables.find('(') {
            add(l[..paren].split_whitespace().last().unwrap());
        } else {
            // variables, several in a line
            let list = variables.split(';').next().unwrap();
            for v in list.split(',') {
                add(v.split('[').next().unwrap().split_whitespace().last().unwrap_or(""));
            }
        }
    }
    let (state, tests) = scene.split_once("// THE SLICES\n").expect("marker");
    let (compile, tests) = tests.split_once("// AFTER COMPILING\n").expect("marker");
    for (p, define) in [("C_rmain2_", ""), ("R_rmain2_", "#define XRS_RUST 1\n")] {
        let mut c = String::from(define);
        // renamed before the engine's headers declare them
        for n in &names {
            c += &format!("#define {n} {p}{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"r_shadow.h\"\n#include \"image.h\"\n#include \"csprogs.h\"\n#ifdef XRS_RUST\n#include \"xrs_shadow.h\"\n#include \"xrs_material.h\"\n#include \"xrs_rmain.h\"\n#include \"xrs_rmain2.h\"\nextern const xrs_material_env_t xrs_material_env;\nextern const xrs_frame_env_t xrs_frame_env;\n#endif\n#include <stdlib.h>\n#include <stddef.h>\n";
        c += &types;
        c += &format!("#ifdef XRS_RUST\n{}#endif\n", span(&rmain, "typedef struct xrs_rsurf_env_s", "xrs_rsurf_env_t;\n"));
        c += &format!("#define TEST_NAME(name) {p}##name\n");
        let gl = |s: &str| s.replace("qgl", &format!("{p}qgl"));
        c += &gl(state);
        c += &shared;
        c += &gl(&code.replace("// COMPILE\n", compile));
        c += &gl(tests);
        compile_engine_c(engine, out, if define.is_empty() { "xrs_c_rmain2" } else { "xrs_c_rmain2_glue" }, &c);
    }
}
