// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/models_diff.rs: the parts of model_shared.c that src/models/ replaces. The same slices are
// compiled twice, as the original C (C_models_*) and as the engine's side of the port (R_models_*), with
// models_scene.c around them.
use crate::difftest::{compile_engine_c, span};
use std::path::Path;

/// from `a` up to (not including) `b`
fn until(src: &str, a: &str, b: &str) -> String {
    let s = span(src, a, b);
    s[..s.len() - b.len()].to_string()
}

const RENAMED: &[&str] = &[
    // state
    "loadmodel", "mod_base", "xrs_models_env", "tempmempool", "cl", "cls", "vid_opened", "cl_stainmaps_clearonload", "developer_loading", "developer_extra", "gl_paranoid", "mod_noshader_default_offsetmapping",
    // the engine around it
    "_Mem_Alloc", "_Mem_Free", "_Mem_AllocPool", "_Mem_FreePool", "Mem_ExpandableArray_NewArray", "Mem_ExpandableArray_FreeArray", "Mem_ExpandableArray_AllocRecord", "Mem_ExpandableArray_FreeRecord",
    "Mem_ExpandableArray_IndexRange", "Mem_ExpandableArray_RecordAtIndex", "Con_Print", "Con_Printf", "Con_DPrintf", "Host_Error", "Sys_Error", "dpsnprintf", "dp__strlcpy", "xrs_vmstr_truncated", "SCR_PushLoadingScreen",
    "SCR_PopLoadingScreen", "CL_KeepaliveMessage", "CL_StartVideo", "FS_LoadFile", "FS_WriteFile", "FS_FileExtension", "FS_StripExtension", "CRC_Block", "R_Mesh_CreateMeshBuffer", "R_Mesh_DestroyMeshBuffer",
    "R_SkinFrame_MarkUsed", "R_SkinFrame_PurgeSkinFrame", "R_AllocTexturePool", "R_FreeTexturePool", "R_Mod_Draw", "R_Mod_DrawSky", "R_Mod_DrawAddWaterPlanes", "R_Mod_DrawDepth", "R_Mod_DrawDebug",
    "R_Mod_DrawPrepass", "R_Mod_GetLightInfo", "R_Mod_DrawShadowMap", "R_Mod_DrawLight", "Mod_LoadQ3Shaders", "Mod_FreeQ3Shaders", "Mod_Skeletal_FreeBuffers", "Mod_CreateShaderPass",
    "Mod_LoadTextureFromQ3Shader", "Mod_ValidateElements", "va",
    // the slices
    "Mod_UnloadModel", "Mod_LoadModel", "Mod_ClearUsed", "Mod_PurgeUnused", "Mod_FindName", "Mod_ForName", "Mod_Reload", "Mod_ShadowMesh_Alloc", "Mod_ShadowMesh_AddVertex", "Mod_ShadowMesh_AddMesh",
    "Mod_ShadowMesh_Begin", "Mod_ShadowMesh_Finish", "Mod_ShadowMesh_CalcBBox", "Mod_ShadowMesh_Free", "Mod_CreateCollisionMesh", "Mod_LoadCustomMaterial", "Mod_UnloadCustomMaterial", "Mod_SnapVertices",
    "Mod_VertexRangeFromElements", "Mod_SetDrawSkyAndWater", "Mod_MakeSortedSurfaces", "Mod_BuildVBOs", "Mod_Mesh_Create", "Mod_Mesh_Destroy", "Mod_Mesh_Reset", "Mod_Mesh_GetTexture", "Mod_Mesh_AddSurface",
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    println!("cargo:rerun-if-changed={}", engine.join("xrs_models.h").display());
    println!("cargo:rerun-if-changed=difftest/models_scene.c");
    let (shared, zone) = (read("model_shared.c"), read("zone.c"));
    let scene = include_str!("models_scene.c");

    let array = until(&zone, "void Mem_ExpandableArray_NewArray(", "\n\n// used for temporary");
    let mut code = until(&shared, "static void mod_start(void)", "/*\n===============\nMod_Init\n");
    code += &until(&shared, "void Mod_UnloadModel (", "\ntypedef void (*mod_framegroupify_parsegroups_t)");
    code += &until(&shared, "#ifndef XRS_RUST\nstatic void Mod_FindPotentialDeforms(", "/*\n================\nMod_Precache\n");
    code += &until(&shared, "shadowmesh_t *Mod_ShadowMesh_Alloc(", "#if 0\nstatic void Mod_GetTerrainVertex3f");
    code += &until(&shared, "void Mod_LoadCustomMaterial(", "skinfile_t *Mod_LoadSkinFiles(");
    code += &until(&shared, "void Mod_SnapVertices(", "int Mod_RemoveDegenerateTriangles(");
    code += &until(&shared, "void Mod_VertexRangeFromElements(", "extern cvar_t mod_obj_orientation;");
    code += &until(&shared, "static void Mod_Decompile_f(cmd_state_t *cmd)\n{", "void Mod_AllocLightmap_Init(");
    code += &until(&shared, "void Mod_Mesh_Create(", "#ifdef XRS_RUST\n// xonotic-rs: vertex welding");
    let env = until(&shared, "static void *xrs_models_alloc(mempool_t *pool, size_t size) {", "\n};\n") + "\n};\n";

    for (p, define) in [("C_models_", ""), ("R_models_", "#define XRS_RUST 1\n")] {
        // renamed before the engine's headers declare them
        let mut c = String::from(define);
        for n in RENAMED {
            c += &format!("#define {n} {p}{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"r_shadow.h\"\n#include \"image.h\"\n#ifdef XRS_RUST\n#include \"xrs_models.h\"\nextern const xrs_models_env_t xrs_models_env;\n#endif\n#include <stdlib.h>\n#include <stddef.h>\n";
        c += &format!("#define TEST_NAME(name) {p}##name\n");
        let scene = scene.replace("// THE COMMON PART\n", "");
        let (stubs, tests) = scene.split_once("// THE SLICES\n").expect("marker");
        let env = if define.is_empty() { "" } else { env.as_str() };
        for part in [stubs, &array, &code, env, tests] {
            c += part;
        }
        compile_engine_c(engine, out, if define.is_empty() { "xrs_c_models" } else { "xrs_c_models_glue" }, &c);
    }
}
