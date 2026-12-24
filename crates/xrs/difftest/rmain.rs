// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/rmain_diff.rs: the parts of gl_rmain.c that src/rmain/ replaces. As in material.rs the same
// slices are compiled twice, as the original C (C_rmain_*) and as the engine's side of the port (R_rmain_*), with
// rmain_scene.c around them. R_DrawSurface_TransparentCallback is not here: tests/material_diff.rs draws with it.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// from `a` up to (not including) `b`
fn until(src: &str, a: &str, b: &str) -> String {
    let s = span(src, a, b);
    s[..s.len() - b.len()].to_string()
}

const RENAMED: &[&str] = &[
    // state
    "rsurface", "r_refdef", "r_glsl_permutation", "vid", "cl", "cls", "gl_modelmatrixchanged", "gl_modelmatrix", "gl_viewmatrix", "gl_projectionmatrix",
    "gl_modelviewmatrix", "gl_modelviewprojectionmatrix", "gl_modelview16f", "gl_modelviewprojection16f", "r_main_mempool", "r_uniformbufferalignment",
    "r_skinframe", "r_decalsystem_numqueued", "skyrenderlater", "skyrendermasked", "skyscissor", "xrs_gl_state", "xrs_material_env", "xrs_rmain_env", "identitymatrix",
    // cvars
    "r_framedatasize", "r_buffermegs", "r_bufferdata_persistent", "gl_paranoid", "r_showsurfaces", "r_drawdecals", "r_sky_scissor", "r_q3bsp_renderskydepth", "r_q1bsp_skymasking", "r_trippy",
    // functions
    "Cvar_SetValueQuick", "Sys_Error", "Con_DPrintf", "Con_Printf", "R_FrameData_Reset", "R_FrameData_NewFrame", "R_FrameData_Alloc", "R_FrameData_Store", "R_FrameData_SetMark",
    "R_FrameData_ReturnToMark", "R_BufferData_Reset", "R_BufferData_NewFrame", "R_BufferData_Store", "R_Mesh_CreateMeshBuffer", "R_Mesh_CreateStreamBuffer",
    "R_Mesh_UpdateMeshBuffer", "R_Mesh_DestroyMeshBuffer", "R_Mesh_VertexPointer", "R_Mesh_ColorPointer", "R_Mesh_TexCoordPointer", "R_Mesh_Draw",
    "R_Mesh_PrepareVertices_Vertex3f", "R_Mesh_PrepareVertices_Generic_Arrays", "R_Mesh_ResetTextureState", "R_AnimCache_ClearCache", "R_AnimCache_CacheVisibleEntities",
    "R_AnimCache_GetEntity", "R_EntityMatrix", "RSurf_UploadBuffersForBatch", "RSurf_DrawBatch", "RSurf_SetupDepthAndCulling", "RSurf_PrepareVerticesForBatch",
    "R_SetupShader_Generic_NoTexture", "R_SetupShader_DepthOrShadow", "R_ScissorForBBox", "GL_DepthMask", "GL_ColorMask", "GL_BlendFunc", "GL_Color", "R_PurgeTexture",
    "R_SkinFrame_Find", "R_SkinFrame_FindNextByName", "R_SkinFrame_MarkUsed", "R_SkinFrame_PurgeSkinFrame", "R_SkinFrame_Purge", "R_SkinFrame_PrepareForPurge",
    "Mem_ExpandableArray_AllocRecord", "Image_StripImageExtension", "FS_FileExtension", "FS_StripExtension", "CRC_Block", "dp__strlcpy",
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    for h in ["render.h", "r_stats.h", "r_textures.h", "gl_backend.h", "model_shared.h", "matrixlib.h", "xrs_material.h", "xrs_glstate.h", "xrs_rmain.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(h).display());
    }
    println!("cargo:rerun-if-changed=difftest/rmain_scene.c");
    let (rmain, backend, matrixlib) = (read("gl_rmain.c"), read("gl_backend.c"), read("matrixlib.c"));
    let (fs, image, crc) = (read("fs.c"), read("image.c"), read("com_crc16.c"));
    let common = read("common.c");
    let scene = include_str!("rmain_scene.c");

    let types = until(&rmain, "typedef struct r_glsl_permutation_s", "#define SHADERPERMUTATION_HASHSIZE");
    // The vertex array state on both sides is that of the port of gl_backend.c (tested in glstate_diff.rs), so that
    // the calls to OpenGL have to be the same ones.
    let mut state = until(&backend, "typedef struct gl_state_s\n{\n\t// what every draw call looks at", "#endif\n\n\n/*\nnote: here's strip order");
    state += &until(&backend, "void R_Mesh_VertexPointer(int components, int gltype, size_t stride, const void *pointer, const r_meshbuffer_t *vertexbuffer, size_t bufferoffset)\n{\n\tif (GL_SetArray(", "int R_Mesh_TexBound(");

    // the engine functions they call, original
    let matrix = &matrixlib[matrixlib.find("const matrix4x4_t identitymatrix").expect("identitymatrix")..];
    let mut shared = String::from(matrix);
    shared += &function(&common, "size_t dp__strlcpy(");
    shared += &function(&fs, "const char *FS_FileExtension (");
    shared += &function(&fs, "void FS_StripExtension (");
    shared += &function(&image, "void Image_StripImageExtension (");
    shared += &until(&crc, "#define CRC_INIT_VALUE", "unsigned short CRC_Block(");
    shared += &function(&crc, "unsigned short CRC_Block(");

    let mut code = until(&rmain, "#define SKINFRAME_HASH 1024", "skinframe_t *R_SkinFrame_LoadExternal(");
    code += &until(&rmain, "// LadyHavoc: this stores temporary data used within the same frame", "// LadyHavoc: animcache originally");
    code += &until(&rmain, "void R_AnimCache_ClearCache(void)", "#ifndef XRS_RUST\nqbool R_AnimCache_GetEntity(");
    code += &function(&rmain, "void R_AnimCache_CacheVisibleEntities(");
    code += &until(&rmain, "#ifndef XRS_RUST\nvoid R_EntityMatrix(", "void R_ResetViewRendering2D_Common(");
    code += &function(&rmain, "void RSurf_UploadBuffersForBatch(");
    code += &function(&rmain, "void RSurf_DrawBatch(");
    code += &function(&rmain, "static void R_DrawTextureSurfaceList_Sky(");
    code += &function(&rmain, "static void R_DrawModelDecals(void)\n{");
    code += &until(&rmain, "#ifdef XRS_RUST\n// xonotic-rs: what crates/xrs/src/rmain uses", "void R_DrawCustomSurface(");

    let mut names: Vec<&str> = RENAMED.to_vec();
    for l in matrix.lines().filter(|l| ["void ", "int ", "double ", "float "].iter().any(|t| l.starts_with(t))) {
        let name = l.split('(').next().unwrap().split_whitespace().last().unwrap();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    for (p, define) in [("C_rmain_", ""), ("R_rmain_", "#define XRS_RUST 1\n")] {
        // renamed before the engine's headers declare them
        let mut c = String::from(define);
        for n in &names {
            c += &format!("#define {n} {p}{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"r_shadow.h\"\n#include \"image.h\"\n#include \"xrs_glstate.h\"\n#ifdef XRS_RUST\n#include \"xrs_shadow.h\"\n#include \"xrs_material.h\"\n#include \"xrs_rmain.h\"\nextern const xrs_material_env_t xrs_material_env;\nextern const xrs_rmain_env_t xrs_rmain_env;\n#endif\n#include <stdlib.h>\n#include <stddef.h>\n";
        c += &types;
        c += &format!("#define TEST_NAME(name) {p}##name\n");
        let (stubs, rest) = scene.split_once("// THE STATE\n").expect("marker");
        let (after_state, tests) = rest.split_once("// THE SLICES\n").expect("marker");
        let gl = |s: &str| s.replace("qgl", &format!("{p}qgl"));
        c += &gl(stubs);
        c += &gl(&state);
        c += &gl(after_state);
        c += &shared;
        c += &gl(&code);
        c += &gl(tests);
        compile_engine_c(engine, out, if define.is_empty() { "xrs_c_rmain" } else { "xrs_c_rmain_glue" }, &c);
    }
}
