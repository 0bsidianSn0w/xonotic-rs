// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/surf_diff.rs: the parts of gl_rsurf.c that src/surf/ replaces. As in rmain.rs the same slices
// are compiled twice, as the original C (C_surf_*) and as the engine's side of the port (R_surf_*), with surf_scene.c
// around them.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// from `a` up to (not including) `b`
fn until(src: &str, a: &str, b: &str) -> String {
    let s = span(src, a, b);
    s[..s.len() - b.len()].to_string()
}

const RENAMED: &[&str] = &[
    // state
    "rsurface", "r_refdef", "r_fb", "host", "vid", "cl", "cls", "r_svbsp", "r_main_mempool", "r_texture_blanknormalmap", "r_shadow_compilingrtlight", "r_shadow_usingdeferredprepass", "xrs_surf_env",
    // cvars
    "r_ambient", "r_lockpvs", "r_lockvisibility", "r_useportalculling", "r_usesurfaceculling", "r_vis_trace", "r_vis_trace_samples", "r_vis_trace_delay", "r_vis_trace_eyejitter", "r_vis_trace_enlarge",
    "r_vis_trace_expand", "r_vis_trace_pad", "r_vis_trace_surfaces", "r_q3bsp_renderskydepth", "r_trippy", "r_novis", "r_nearclip", "r_shadow_sortsurfaces", "r_shadow_frontsidecasting",
    "r_shadow_realtime_world_compileportalculling", "r_shadow_realtime_dlight_portalculling", "r_shadow_realtime_world_compilesvbsp", "r_shadow_realtime_dlight_svbspculling", "r_shadow_usebihculling",
    "developer_extra", "r_transparent_sortsurfacesbynearest", "vid_sRGB", "vid_sRGB_fallback", "r_q1bsp_lightmap_updates_combine",
    // functions
    "R_CanSeeBox", "R_GetCurrentTexture", "RSurf_ActiveModelEntity", "R_Water_AddWaterPlane", "R_FrameData_Alloc", "R_FrameData_SetMark", "R_FrameData_ReturnToMark", "SVBSP_Init", "SVBSP_AddPolygon",
    "Portal_Visibility", "Con_DPrintf", "GL_CullFace", "RSurf_PrepareVerticesForBatch", "R_Mesh_PrepareVertices_Vertex3f", "RSurf_DrawBatch", "R_Shadow_RenderLighting", "R_MeshQueue_AddTransparent",
    "R_CullBox", "R_CullFrustum", "BoxOnPlaneSide", "PlaneClassify", "PolygonF_Divide", "R_UpdateTexture", "Image_MakesRGBColorsFromLinear_Lightmap", "Matrix4x4_Transform",
    "R_BuildLightMap", "R_Stain", "R_View_WorldVisibility", "R_View_WorldVisibility_CullSurfacesFrustum", "R_View_WorldVisibility_MakeClusterLeafs", "R_View_WorldVisibility_PVSLeafs",
    "R_Mod_DrawAddWaterPlanes", "R_Mod_GetLightInfo", "R_Mod_DrawShadowMap", "R_Mod_DrawLight",
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    for h in ["render.h", "r_stats.h", "r_shadow.h", "svbsp.h", "portals.h", "bih.h", "model_shared.h", "model_brush.h", "mathlib.h", "xrs_surf.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(h).display());
    }
    println!("cargo:rerun-if-changed=difftest/surf_scene.c");
    let (rsurf, rmain, svbsp) = (read("gl_rsurf.c"), read("gl_rmain.c"), read("svbsp.c"));
    let (mathlib, matrixlib, polygon) = (read("mathlib.c"), read("matrixlib.c"), read("polygon.c"));
    let scene = include_str!("surf_scene.c");

    // the engine functions they call, original
    let mut shared = function(&mathlib, "void PlaneClassify(");
    shared += &function(&mathlib, "int BoxOnPlaneSide(");
    shared += &function(&matrixlib, "void Matrix4x4_Transform (");
    shared += &function(&polygon, "void PolygonF_Divide(");
    shared += &until(&rmain, "static void R_GetCornerOfBox(", "static qbool _R_CullBox(");
    shared += &function(&rmain, "static qbool _R_CullBox(");
    shared += &function(&rmain, "qbool R_CullFrustum(");
    shared += &function(&rmain, "qbool R_CullBox(");
    shared += &svbsp[svbsp.find("#define MAX_SVBSP_POLYGONPOINTS").expect("svbsp.c")..];

    let mut code = until(&rsurf, "/*\n===============\nR_BuildLightMap", "/*\n=============================================================\n\n\tBRUSH MODELS");
    code += &until(&rsurf, "#ifndef XRS_RUST\n#ifdef __SSE__", "void R_Mod_DrawSky(");
    code += &until(&rsurf, "void R_Mod_DrawAddWaterPlanes(", "void R_Mod_Draw(");
    code += &until(&rsurf, "#ifndef XRS_RUST\ntypedef struct r_q1bsp_getlightinfo_s", "void R_Mod_CompileShadowMap(");
    code += &until(&rsurf, "#ifndef XRS_RUST\n#define RSURF_MAX_BATCHSURFACES", "#define BATCHSIZE 1024");
    code += &until(&rsurf, "extern qbool r_shadow_usingdeferredprepass;", "//Made by [515]");

    for (p, define) in [("C_surf_", ""), ("R_surf_", "#define XRS_RUST 1\n")] {
        // renamed before the engine's headers declare them
        let mut c = String::from(define);
        for n in RENAMED {
            c += &format!("#define {n} {p}{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"r_shadow.h\"\n#include \"portals.h\"\n#include \"image.h\"\n#include \"svbsp.h\"\n#include \"polygon.h\"\n#ifdef XRS_RUST\n#include \"xrs_surf.h\"\nextern const xrs_surf_env_t xrs_surf_env;\n#endif\n#include <stdlib.h>\n#include <stddef.h>\n";
        c += &format!("#define TEST_NAME(name) {p}##name\n");
        c += &until(&rsurf, "cvar_t r_ambient = ", "/*\n===============\nR_BuildLightMap");
        let (stubs, tests) = scene.split_once("// THE SLICES\n").expect("marker");
        for part in [stubs, &shared, &code, tests] {
            c += part;
        }
        compile_engine_c(engine, out, if define.is_empty() { "xrs_c_surf" } else { "xrs_c_surf_glue" }, &c);
    }
}
