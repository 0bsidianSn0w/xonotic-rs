// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/material_diff.rs: the parts of gl_rmain.c that src/material/ replaces. The same slices are
// compiled twice: without XRS_RUST they are the original C (names C_material_*), with it they are the engine's side of
// the port (R_material_*), so the test covers the glue and the environment record too. material_scene.c has the engine
// around them: it makes random scenes, draws them, and records what reaches OpenGL.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// from `a` up to (not including) `b`
fn until(src: &str, a: &str, b: &str) -> String {
    let s = span(src, a, b);
    s[..s.len() - b.len()].to_string()
}

/// the variables and functions of the engine that the slices use, and those that the slices define
const RENAMED: &[&str] = &[
    // state
    "rsurface", "r_refdef", "r_fb", "r_glsl_permutation", "r_textureframe", "cl", "cls", "vid", "cl_meshentities", "r_waterscrollmatrix", "identitymatrix",
    "gl_modelmatrixchanged", "gl_modelmatrix", "gl_viewmatrix", "gl_projectionmatrix", "gl_modelviewmatrix", "gl_modelviewprojectionmatrix", "gl_modelview16f",
    "gl_modelviewprojection16f", "r_gpuskeletal", "r_shadow_bouncegrid_state", "r_maxsurfacelist", "r_surfacelist", "skyrenderlater", "vec3_origin", "gamemode", "r_main_mempool",
    "r_main_texturepool", "vid_gammatables_trivial", "vid_gammatables_serial", "r_texture_gammaramps_serial",
    "r_shadow_usingshadowmap2d", "r_shadow_usingshadowmaportho", "r_shadow_shadowmapvsdct", "r_shadow_usingdeferredprepass", "r_shadow_shadowmapmatrix",
    "r_shadow_modelshadowmap_texturescale", "r_shadow_modelshadowmap_parameters", "r_shadow_lightshadowmap_texturescale", "r_shadow_lightshadowmap_parameters",
    // functions
    "GL_BlendFunc", "GL_AlphaToCoverage", "GL_DepthMask", "GL_DepthTest", "GL_DepthRange", "GL_PolygonOffset", "GL_CullFace", "GL_ColorMask", "GL_Color",
    "R_Mesh_TexBind", "R_TextureFlags", "R_FrameData_SetMark", "R_FrameData_ReturnToMark", "R_FrameData_Alloc", "R_BufferData_Store",
    "Mod_Skeletal_BuildTransforms", "Mod_BuildNormals", "Mod_BuildTextureVectorsFromNormals", "R_Mesh_PrepareVertices_Vertex3f", "RSurf_DrawBatch",
    "RSurf_UploadBuffersForBatch", "RSurf_PrepareVerticesForBatch", "R_MeshQueue_AddTransparent", "R_SkinFrame_GenerateTexturesFromQPixels", "R_BuildLightMap",
    "R_Textures_Frame", "VID_BuildGammaTables", "R_UpdateTexture", "R_LoadTexture2D", "Cvar_SetValueQuick", "R_SetupShader_Surface", "R_SetupShader_DepthOrShadow",
    "R_SetupShader_DeferredLight", "R_AnimCache_GetEntity", "R_EntityMatrix", "R_Water_AddWaterPlane", "R_UpdateFog", "R_UpdateVariables", "R_GetCurrentTexture",
    "RSurf_ActiveModelEntity", "RSurf_ActiveCustomEntity", "RSurf_SetupDepthAndCulling", "R_DrawModelSurfaces", "R_DrawCustomSurface",
    "R_DrawCustomSurface_Texture", "PlaneClassify", "LoopingFrameNumberFromDouble", "xrs_rsurf_prepare", "xrs_noise4f_tables", "Con_DPrintf",
    "AnglesFromVectors", "AngleVectorsDuke3DFLU", "VectorNormalizeLength",
];
const TEXTURES: &[&str] = &[
    "r_texture_white", "r_texture_black", "r_texture_grey128", "r_texture_notexture", "r_texture_blanknormalmap", "r_texture_whitecube", "r_texture_fogattenuation",
    "r_texture_fogheighttexture", "r_shadow_attenuationgradienttexture", "r_shadow_prepassgeometrynormalmaptexture", "r_shadow_prepasslightingdiffusetexture",
    "r_shadow_prepasslightingspeculartexture", "r_shadow_shadowmap2ddepthbuffer", "r_shadow_shadowmap2ddepthtexture", "r_shadow_shadowmapvsdcttexture", "r_texture_gammaramps",
];
/// cvars with the values the scenes give them (.value and .integer)
const CVARS: &[(&str, &str)] = &[
    ("r_trippy", "0,0,0,1"),
    ("r_water", "0,1"),
    ("r_novis", "0,0,1"),
    ("gl_lightmaps", "0,0,0,0,1,2"),
    ("r_showsurfaces", "0,0,0,0,0,0,1,2,3"),
    ("r_transparent_alphatocoverage", "0,1,2"),
    ("r_transparentdepthmasking", "0,0,1"),
    ("r_transparent_sortsurfacesbynearest", "0,1"),
    ("r_shadow_gloss", "0,1,1,2"),
    ("r_shadow_glossexact", "0,1"),
    ("r_glsl_deluxemapping", "0,1,1,2"),
    ("r_glsl_offsetmapping", "0,1"),
    ("r_glsl_offsetmapping_reliefmapping", "0,1"),
    ("r_glsl_offsetmapping_steps", "-1,2,16"),
    ("r_glsl_offsetmapping_reliefmapping_steps", "0,10"),
    ("r_glsl_offsetmapping_reliefmapping_refinesteps", "0,5"),
    ("r_glsl_offsetmapping_lod_distance", "0,32"),
    ("r_smoothnormals_areaweighting", "0,1"),
    ("r_fullbright", "0,0,1"),
    ("r_fullbright_directed", "0,0,1"),
    ("r_drawfog", "0,1,1"),
    ("r_fog_exp2", "0,1"),
    ("r_wateralpha", "0,0.5,1,1"),
    ("r_water_refractdistort", "0.01,0.3"),
    ("r_water_reflectdistort", "0.01,0.2"),
    ("r_hdr_glowintensity", "0,1"),
    ("r_glsl_offsetmapping_scale", "0.04,1"),
    ("r_shadow_glossexponent", "32,17.5"),
    ("r_shadow_glossintensity", "0,1,0.7"),
    ("r_shadow_gloss2intensity", "0,0.125"),
    ("r_shadow_gloss2exponent", "32,11"),
    ("r_polygonoffset_submodel_factor", "0,1.5"),
    ("r_polygonoffset_submodel_offset", "0,14"),
    ("r_ambient", "0,13"),
    ("r_farclip_base", "0,65536"),
    ("r_farclip_world", "2,0.3"),
    ("r_nearclip", "1,0,900000"),
    ("r_shadow_frontsidecasting", "0,1"),
    ("r_shadow_realtime_world", "0,1"),
    ("r_shadow_realtime_world_shadows", "0,1"),
    ("r_shadow_realtime_world_lightmaps", "0,0.7"),
    ("r_shadow_realtime_dlight", "0,1"),
    ("r_shadow_realtime_dlight_shadows", "0,1"),
    ("gl_flashblend", "0,0,1"),
    ("r_dynamic", "0,1,1"),
    ("r_glsl_skeletal", "0,1"),
    ("r_speeds", "0,1"),
    ("r_q1bsp_lightmap_updates_enabled", "0,1,1"),
    ("r_q1bsp_lightmap_updates_combine", "1,2"),
    ("r_q1bsp_lightmap_updates_hidden_surfaces", "0,1"),
    ("gl_fogenable", "0"),
    ("gl_fogdensity", "0.2"),
    ("gl_fogred", "0.3"),
    ("gl_foggreen", "0.3"),
    ("gl_fogblue", "0.3"),
    ("gl_skyclip", "4608"),
    // only for the environment records
    ("r_batch_debugdynamicvertexpath", "0"),
    ("r_batch_multidraw", "0"),
    ("r_batch_multidraw_mintriangles", "0"),
    ("r_deformvertexes", "0"),
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    for h in ["render.h", "client.h", "r_stats.h", "r_qshader.h", "r_shadow.h", "mathlib.h", "model_shared.h", "model_brush.h", "xrs_material.h", "xrs_shadow.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(h).display());
    }
    println!("cargo:rerun-if-changed=difftest/material_scene.c");
    let (rmain, matrixlib, mathlib) = (read("gl_rmain.c"), read("matrixlib.c"), read("mathlib.c"));
    let scene = include_str!("material_scene.c");

    // the types and globals first, then the scene's engine functions, then the slices, then the scenes
    let types = until(&rmain, "typedef struct r_glsl_permutation_s", "#define SHADERPERMUTATION_HASHSIZE");
    let mut code = String::new();
    code += &function(&mathlib, "int LoopingFrameNumberFromDouble(");
    code += &function(&mathlib, "void PlaneClassify(");
    let matrix = &matrixlib[matrixlib.find("const matrix4x4_t identitymatrix").expect("identitymatrix")..];
    code += matrix;
    code += &until(&rmain, "#ifdef XRS_RUST\n// xonotic-rs: material/uniforms.rs remembers", "void R_GLSL_Restart_f(");
    code += &function(&rmain, "void R_SetupShader_DepthOrShadow(");
    code += &until(&rmain, "#ifndef XRS_RUST\n#define BLENDFUNC_ALLOWS_COLORMOD", "void R_SetupShader_DeferredLight(");
    code += &function(&rmain, "void R_SetupShader_DeferredLight(");
    code += &until(&rmain, "#ifndef XRS_RUST\nqbool R_AnimCache_GetEntity(", "void R_AnimCache_CacheVisibleEntities(");
    code += &function(&rmain, "void R_EntityMatrix(");
    code += &function(&rmain, "void R_Water_AddWaterPlane(");
    code += &until(&rmain, "matrix4x4_t r_waterscrollmatrix;", "static r_refdef_scene_type_t r_currentscenetype");
    code += &until(&rmain, "#ifdef XRS_RUST\n// xonotic-rs: the vertex work", "static void R_LoadQWSkin(");
    code += &until(&rmain, "#ifndef XRS_RUST\ntexture_t *R_GetCurrentTexture(", "float RSurf_FogPoint(");
    code += &until(&rmain, "#ifndef XRS_RUST\nstatic int RSurf_FindWaterPlaneForSurface(", "static void R_DrawTextureSurfaceList_Sky(");
    code += "static void R_DrawTextureSurfaceList_Sky(int texturenumsurfaces, const msurface_t **texturesurfacelist) { test_sky(texturenumsurfaces, texturesurfacelist); }\n\
             static void R_DrawTextureSurfaceList_ShowSurfaces(int texturenumsurfaces, const msurface_t **texturesurfacelist, qbool writedepth) { test_showsurfaces(texturenumsurfaces, texturesurfacelist, writedepth); }\n";
    code += &until(&rmain, "#ifndef XRS_RUST\nstatic void R_DrawTextureSurfaceList_GL20(", "static void R_DrawTextureSurfaceList_ShowSurfaces(");
    code += &until(&rmain, "#ifndef XRS_RUST\nstatic void R_DrawModelTextureSurfaceList(", "float locboxvertex3f[");
    // this memory outlives a scene, and so must not be in the arena
    let (bits, own) = ("bits = (uint64_t *)Mem_Alloc(r_main_mempool, maxwords * sizeof(uint64_t));", "bits = (uint64_t *)calloc(maxwords, sizeof(uint64_t));");
    let lists = until(&rmain, "int r_maxsurfacelist = 0;", "void R_DebugLine(");
    assert!(lists.contains(bits));
    code += &lists.replace(bits, own);
    code += &until(&rmain, "void R_DrawCustomSurface(", "#ifdef XRS_RUST\n// xonotic-rs: what crates/xrs/src/material uses");
    code += &rmain[rmain.find("#ifdef XRS_RUST\n// xonotic-rs: what crates/xrs/src/material uses").unwrap()..];

    let mut matrixnames: Vec<&str> = Vec::new();
    for l in matrix.lines().filter(|l| ["void ", "int ", "double ", "float "].iter().any(|t| l.starts_with(t))) {
        let name = l.split('(').next().unwrap().split_whitespace().last().unwrap();
        if !matrixnames.contains(&name) {
            matrixnames.push(name);
        }
    }

    for (p, define) in [("C_material_", ""), ("R_material_", "#define XRS_RUST 1\n")] {
        // renamed before the engine's headers declare them
        let mut c = define.to_string();
        for n in RENAMED.iter().chain(TEXTURES).chain(CVARS.iter().map(|(n, _)| n)).chain(&matrixnames) {
            c += &format!("#define {n} {p}{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"r_shadow.h\"\n#include \"cl_collision.h\"\n#ifdef XRS_RUST\n#include \"xrs_shadow.h\"\n#include \"xrs_material.h\"\nstatic const xrs_material_env_t xrs_material_env;\n#endif\n#include <stdlib.h>\n#include <stddef.h>\n";
        c += &types;
        c += &format!("#define TEST_NAME(name) {p}##name\n");
        for n in TEXTURES {
            c += &format!("rtexture_t *{n};\n");
        }
        for (n, _) in CVARS {
            c += &format!("cvar_t {n};\n");
        }
        c += "typedef struct test_cvar_s { cvar_t *cvar; int count; float values[12]; } test_cvar_t;\nstatic const test_cvar_t test_cvars[] = {\n";
        for (n, v) in CVARS {
            c += &format!("{{&{n}, {}, {{{v}}}}},\n", v.split(',').count());
        }
        c += "};\nstatic rtexture_t **const test_textures[] = {";
        for n in TEXTURES {
            c += &format!("&{n}, ");
        }
        c += "};\n";
        let (before, after) = scene.split_once("// THE SLICES\n").expect("marker");
        // qgl* are function pointers the slices take the address of or define macros over
        let gl = |s: &str| s.replace("qgl", &format!("{p}qgl"));
        c += &gl(before);
        c += &gl(&code);
        c += &gl(after);
        compile_engine_c(engine, out, if define.is_empty() { "xrs_c_material" } else { "xrs_c_material_glue" }, &c);
    }
}
