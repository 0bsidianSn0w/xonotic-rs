// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/rsurf_diff.rs: the parts of gl_rmain.c, fractalnoise.c and polygon.c that src/rsurf/
// replaces. The same slices are compiled twice: without XRS_RUST they are the original C (names C_rsurf_*), with it
// they are the engine's side of the port (R_rsurf_*), so the test covers the glue too.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// from `a` up to (not including) `b`
fn until(src: &str, a: &str, b: &str) -> String {
    let s = span(src, a, b);
    s[..s.len() - b.len()].to_string()
}

const RENAMED: &[&str] = &[
    "rsurface", "r_refdef", "cl", "decalskinframe", "r_waterscrollmatrix", "identitymatrix", "r_batch_debugdynamicvertexpath", "r_batch_multidraw",
    "r_batch_multidraw_mintriangles", "r_deformvertexes", "r_smoothnormals_areaweighting", "r_showsurfaces", "cl_decals_bias", "cl_decals_models",
    "cl_decals_newsystem_intensitymultiplier", "cl_decals_time", "cl_decals_fadetime", "cl_decals_max", "R_FrameData_Alloc", "R_FrameData_Store",
    "Mod_BuildNormals", "Mod_BuildTextureVectorsFromNormals", "RSurf_FogVertex", "RSurf_PrepareVerticesForBatch", "R_DecalSystem_Reset", "PolygonF_Clip",
    "noise4f", "xrs_noise4f_tables", "AngleVectors", "AnglesFromVectors",
];
const MATRIX: &[&str] = &[
    "Concat", "CreateRotate", "CreateTranslate", "CreateScale3", "ConcatRotate", "ConcatTranslate", "CreateFromQuakeEntity", "FromArray12FloatGL",
    "Invert_Simple", "Transform", "Transform3x3",
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    for h in ["render.h", "client.h", "r_stats.h", "r_qshader.h", "mathlib.h", "model_shared.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(h).display());
    }
    let (rmain, noise, polygon, matrixlib, mathlib, shared) = (read("gl_rmain.c"), read("fractalnoise.c"), read("polygon.c"), read("matrixlib.c"), read("mathlib.c"), read("model_shared.c"));

    let mut code = String::new();
    for f in MATRIX {
        let spaced = format!("void Matrix4x4_{f} (");
        code += &function(&matrixlib, if matrixlib.contains(&spaced) { &spaced } else { spaced.trim_end_matches(" (") });
    }
    code += &function(&mathlib, "void AngleVectors (");
    code += &span(&mathlib, "void AnglesFromVectors (", "#endif\n}\n");
    // the port has its own
    code += &format!("#ifndef XRS_RUST\n{}{}#endif\n", function(&shared, "void Mod_BuildNormals("), function(&shared, "void Mod_BuildTextureVectorsFromNormals("));
    code += &noise[noise.find("#define NOISE_SIZE").expect("NOISE_SIZE")..];
    code += &span(&polygon, "#ifndef XRS_RUST\nint PolygonF_Clip(", "#endif\n");
    code += &until(&rmain, "#ifdef XRS_RUST\n// xonotic-rs: the vertex work", "static void R_LoadQWSkin(");
    code += &until(&rmain, "#ifndef XRS_RUST\nfloat RSurf_FogVertex(", "void RSurf_UploadBuffersForBatch(");
    code += &until(&rmain, "#ifndef XRS_RUST\nstatic void RSurf_RenumberElements(", "void RSurf_DrawBatch(void)");
    code += &until(&rmain, "void R_DecalSystem_Reset(", "// do not call this outside of rendering code");
    code += &until(&rmain, "extern cvar_t cl_decals_max;\nstatic void R_DrawModelDecals_FadeEntity(", "static void R_DrawModelDecals(void)");

    for (p, define) in [("C_rsurf_", ""), ("R_rsurf_", "#define XRS_RUST 1\n")] {
        let mut c = format!("{define}#include \"quakedef.h\"\n#include \"polygon.h\"\n#include \"cl_collision.h\"\n#include <stdlib.h>\n");
        for n in RENAMED {
            c += &format!("#undef {n}\n#define {n} {p}{n}\n");
        }
        for n in MATRIX {
            c += &format!("#define Matrix4x4_{n} {p}Matrix4x4_{n}\n");
        }
        // the engine around the slices
        for n in ["GL_DepthMask", "GL_DepthRange", "GL_PolygonOffset", "GL_DepthTest", "GL_CullFace", "GL_BlendFunc", "R_SetupShader_Generic", "R_Mesh_Draw", "R_Mesh_PrepareVertices_Generic_Arrays", "RSurf_ActiveModelEntity", "RSurf_ActiveCustomEntity"] {
            c += &format!("#undef {n}\n#define {n}(...) ((void)0)\n");
        }
        c += "#undef Mem_Alloc\n#define Mem_Alloc(pool, size) calloc(1, (size))\n#undef Mem_Free\n#define Mem_Free free\n";
        c += "rsurfacestate_t rsurface;\nr_refdef_t r_refdef;\nstatic client_state_t cl;\nskinframe_t *decalskinframe;\nstatic matrix4x4_t r_waterscrollmatrix;\n\
              static const matrix4x4_t identitymatrix = {{{1, 0, 0, 0}, {0, 1, 0, 0}, {0, 0, 1, 0}, {0, 0, 0, 1}}};\n";
        for n in RENAMED.iter().filter(|n| n.starts_with("r_batch") || n.starts_with("cl_decals") || ["r_deformvertexes", "r_smoothnormals_areaweighting", "r_showsurfaces"].contains(n)) {
            c += &format!("cvar_t {n};\n");
        }
        c += "static cvar_t r_polygonoffset_decals_factor, r_polygonoffset_decals_offset;\n";
        // frame memory: never clean, and with a guard after each piece
        c += &format!(
            "static unsigned char *arena; static size_t arena_used; static size_t arena_ends[64]; static int arena_num, arena_fast;\n#define ARENA_SIZE (32u << 20)\n\
             void *R_FrameData_Alloc(size_t size) {{ void *d; size = (size + 15) & ~(size_t)15; if (!arena) arena = (unsigned char *)aligned_alloc(64, ARENA_SIZE);\n\
             if (arena_used + size + 64 > ARENA_SIZE || arena_num == 64) abort(); d = arena + arena_used; arena_used += size;\n\
             if (!arena_fast) {{ memset(d, 0xAA, size + 64); arena_ends[arena_num++] = arena_used; arena_used += 64; }} return d; }}\n\
             void *R_FrameData_Store(size_t size, void *data) {{ void *d = R_FrameData_Alloc(size); if (d && data) memcpy(d, data, size); return d; }}\n\
             qbool {p}arena_reset(qbool fast) {{ int i, j; qbool ok = true; for (i = 0;i < arena_num;i++) for (j = 0;j < 64;j++) if (arena[arena_ends[i] + j] != 0xAA) ok = false;\n\
             arena_num = 0; arena_used = 0; arena_fast = fast; return ok; }}\n"
        );
        // answers of the BIH, set by the test
        c += &format!(
            "static int bih_count; static const int *bih_t_list, *bih_s_list;\n\
             static int xrs_test_bihlist(int max, int *t, int *s) {{ int i; for (i = 0;i < bih_count && i < max;i++) {{ t[i] = bih_t_list[i]; s[i] = bih_s_list[i]; }} return bih_count; }}\n\
             void {p}set_bih(int count, const int *t, const int *s) {{ bih_count = count; bih_t_list = t; bih_s_list = s; }}\n\
             #undef BIH_GetTriangleListForBox\n#define BIH_GetTriangleListForBox(bih, max, t, s, mins, maxs) xrs_test_bihlist(max, t, s)\n"
        );
        c += &code;
        c += &format!(
            "typedef struct test_settings_s {{ int debugdynamic, multidraw, mintriangles, deform, areaweighting; float bias, intensity, decaltime, fadetime; int decalmodels, decalsmax; unsigned int decalsequence;\n\
             float forward[3], right[3], up[3], origin[3]; double time; qbool fogabove, fogenabled; const unsigned short *lightstyles; const float *fogtable; matrix4x4_t water; entity_render_t *worldentity; unsigned char *surfacevisible; }} test_settings_t;\n\
             void {p}setup(const test_settings_t *s) {{\n\
             r_batch_debugdynamicvertexpath.integer = s->debugdynamic; r_batch_multidraw.integer = s->multidraw; r_batch_multidraw_mintriangles.integer = s->mintriangles; r_deformvertexes.integer = s->deform; r_smoothnormals_areaweighting.integer = s->areaweighting;\n\
             cl_decals_bias.value = s->bias; cl_decals_newsystem_intensitymultiplier.value = s->intensity; cl_decals_time.value = s->decaltime; cl_decals_fadetime.value = s->fadetime; cl_decals_models.integer = s->decalmodels; cl_decals_max.integer = s->decalsmax; cl.decalsequence = s->decalsequence;\n\
             VectorCopy(s->forward, r_refdef.view.forward); VectorCopy(s->right, r_refdef.view.right); VectorCopy(s->up, r_refdef.view.up); VectorCopy(s->origin, r_refdef.view.origin); r_refdef.scene.time = s->time;\n\
             r_refdef.fogplaneviewabove = s->fogabove; r_refdef.fogenabled = s->fogenabled; memcpy(r_refdef.scene.lightstylevalue, s->lightstyles, sizeof(r_refdef.scene.lightstylevalue)); memcpy(r_refdef.fogmasktable, s->fogtable, sizeof(r_refdef.fogmasktable));\n\
             r_waterscrollmatrix = s->water; r_refdef.scene.worldentity = s->worldentity; r_refdef.viewcache.world_surfacevisible = s->surfacevisible; memset(r_refdef.stats, 0, sizeof(r_refdef.stats)); }}\n\
             int {p}stats(int *out) {{ memcpy(out, r_refdef.stats, sizeof(r_refdef.stats)); return r_stat_count; }}\n\
             int {p}drawndecals(void) {{ return r_refdef.stats[r_stat_drawndecals]; }}\n\
             void {p}tcmod(matrix4x4_t *m, q3shaderinfo_layer_tcmod_t *t, int flags) {{ R_tcMod_ApplyToMatrix(m, t, flags); }}\n\
             void {p}splat(entity_render_t *ent, const float *o, const float *n, const float *c, const float *tc, float size, unsigned int seq) {{ R_DecalSystem_SplatEntity(ent, o, n, c[0], c[1], c[2], c[3], tc[0], tc[1], tc[2], tc[3], size, seq); }}\n\
             void {p}fade(entity_render_t *ent) {{ R_DrawModelDecals_FadeEntity(ent); }}\n\
             void {p}draw(entity_render_t *ent) {{ R_DrawModelDecals_Entity(ent); }}\n"
        );
        compile_engine_c(engine, out, if define.is_empty() { "xrs_c_rsurf" } else { "xrs_c_rsurf_glue" }, &c);
    }
}
