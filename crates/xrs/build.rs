// Copyright (C) 2026 xonotic-rs contributors
//
// With the difftest feature this compiles parts of the engine's C sources (Id Software and DarkPlaces
// contributors, engine/CREDITS.md) unchanged, for comparison.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

// With the difftest feature, compiles the engine's original C for the subsystems this crate replaces, with the
// exported functions renamed C_*, so tests/ can run both on the same input. Never part of the engine build.
fn main() {
    #[cfg(feature = "difftest")]
    {
        // `cargo check` only needs the Rust: work with XRS_CHECK=1 set doesn't compile the C (minutes of work)
        println!("cargo:rerun-if-env-changed=XRS_CHECK");
        if std::env::var_os("XRS_CHECK").is_some() {
            return;
        }
        difftest::build();
        let engine = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../engine");
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        parts::build_all(&engine, &out);
    }
}

// one file per ported subsystem in difftest/: each compiles its own slice of the engine's C as a reference
#[cfg(feature = "difftest")]
#[path = "difftest/mod.rs"]
mod parts;

#[cfg(feature = "difftest")]
mod difftest {
    use std::path::Path;

    /// `src` without what only an engine built with XRS_RUST has, so that nothing takes a wrapper around the port for
    /// the original. Those lines become spaces, so everything stays at the same place.
    fn original(src: &str) -> String {
        /// a conditional that is open: about XRS_RUST or not, and whether its lines are kept now
        struct Open {
            ours: bool,
            keep: bool,
        }
        let mut open: Vec<Open> = Vec::new();
        let mut out = String::with_capacity(src.len());
        for line in src.split_inclusive('\n') {
            let mut words = line.trim_start().strip_prefix('#').unwrap_or("").split_whitespace();
            let (directive, name) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
            let ours = match directive {
                "ifdef" | "ifndef" | "if" => {
                    let ours = directive != "if" && name == "XRS_RUST";
                    open.push(Open { ours, keep: !ours || directive == "ifndef" });
                    ours
                }
                "else" => open.last_mut().is_some_and(|o| {
                    o.keep ^= o.ours;
                    o.ours
                }),
                "endif" => open.pop().is_some_and(|o| o.ours),
                _ => false,
            };
            if ours || open.iter().any(|o| !o.keep) {
                out.extend(line.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }));
            } else {
                out.push_str(line);
            }
        }
        out
    }

    /// the text of one top-level C function (from its signature to the closing brace in column 0), the original one if
    /// there is also a wrapper around the port
    pub fn function(src: &str, signature: &str) -> String {
        text_at(src, original(src).find(signature).or_else(|| src.find(signature)), signature)
    }

    /// The wrapper around the port of a function that has one; not for reference code. It must come before the original.
    pub fn wrapper(src: &str, signature: &str) -> String {
        let (first, reference) = (src.find(signature), original(src).find(signature));
        assert!(first < reference, "{signature} has no wrapper in front of the original");
        text_at(src, first, signature)
    }

    fn text_at(src: &str, start: Option<usize>, signature: &str) -> String {
        let i = start.unwrap_or_else(|| panic!("{signature} not found"));
        let j = src[i..].find("\n}\n").expect("function end") + i + 3;
        src[i..j].to_string()
    }

    pub fn build() {
        let engine = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../engine");
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        for f in ["bih.c", "collision.c", "collision.h", "model_shared.h", "model_brush.c", "matrixlib.c", "polygon.c", "cl_collision.c", "model_shared.c", "gl_rsurf.c", "utf8lib.c", "common.c", "gl_draw.c"] {
            println!("cargo:rerun-if-changed={}", engine.join(f).display());
        }
        cc::Build::new()
            .file(engine.join("bih.c"))
            .define("BIH_Build", "C_BIH_Build")
            .define("BIH_GetTriangleListForBox", "C_BIH_GetTriangleListForBox")
            .flag("-ffp-contract=off")
            .opt_level(2)
            .compile("xrs_c_bih");

        // the line traces, cut out of collision.c (the whole file needs the rest of the engine), compiled against
        // the engine's real headers with the same defines as the engine build minus XRS_RUST
        let src = std::fs::read_to_string(engine.join("collision.c")).unwrap();
        let mut c = String::from(
            "#include \"quakedef.h\"\n#include \"collision.h\"\n\
             cvar_t collision_impactnudge = {.name = \"collision_impactnudge\", .value = 0.03125f};\n\
             cvar_t collision_debug_tracelineasbox = {0};\n\
             void C_Collision_BrushForBox(colboxbrushf_t *b, const vec3_t mins, const vec3_t maxs, int s, int q, const texture_t *t);\n\
             #define Collision_BrushForBox C_Collision_BrushForBox\n\
             void C_Collision_TraceBrushBrushFloat(trace_t *t, const colbrushf_t *a, const colbrushf_t *b, const colbrushf_t *c, const colbrushf_t *d);\n\
             #define Collision_TraceBrushBrushFloat C_Collision_TraceBrushBrushFloat\n\
             #define COLLISION_EDGECROSS_MINLENGTH2 (1.0f / 4194304.0f)\n",
        );
        c += &function(&src, "void Collision_BrushForBox(").replace("void Collision_BrushForBox(", "void C_Collision_BrushForBox(");
        c += &function(&src, "void Collision_TraceLineBrushFloat(").replace("Collision_TraceLineBrushFloat(", "C_Collision_TraceLineBrushFloat(");
        // its static helpers first
        c += &function(&src, "static float nearestplanedist_float(");
        c += &function(&src, "static float furthestplanedist_float(");
        c += &function(&src, "void Collision_TraceBrushBrushFloat(").replace("Collision_TraceBrushBrushFloat(", "C_Collision_TraceBrushBrushFloat(");
        c += "#define COLLISION_SNAPSCALE (32.0f)\n#define COLLISION_SNAP (1.0f / COLLISION_SNAPSCALE)\n#define COLLISION_PLANE_DIST_EPSILON (2.0f / COLLISION_SNAPSCALE)\n\
              cvar_t collision_triangle_bevelsides = {0};\ncvar_t collision_triangle_axialsides = {.integer = 1};\ncvar_t developer_extra = {0};\n\
              static void Collision_ValidateBrush(colbrushf_t *b) { }\n";
        c += &function(&src, "static void Collision_SnapCopyPoints(");
        c += &function(&src, "static void Collision_CalcEdgeDirsForPolygonBrushFloat(");
        c += &function(&src, "void Collision_CalcPlanesForTriangleBrushFloat(");
        c += &function(&src, "void Collision_TraceBrushTriangleFloat(").replace("Collision_TraceBrushTriangleFloat(", "C_Collision_TraceBrushTriangleFloat(");
        c += &function(&src, "void Collision_TraceBrushTriangleMeshFloat(").replace("Collision_TraceBrushTriangleMeshFloat(", "C_Collision_TraceBrushTriangleMeshFloat(");
        c += &function(&src, "void Collision_TracePointBrushFloat(").replace("Collision_TracePointBrushFloat(", "C_Collision_TracePointBrushFloat(");
        c += &function(&src, "void Collision_TraceLineTriangleFloat(").replace("Collision_TraceLineTriangleFloat(", "C_Collision_TraceLineTriangleFloat(");
        // the BIH line walk, calling the C traces above
        let mb = std::fs::read_to_string(engine.join("model_brush.c")).unwrap();
        c += "cvar_t collision_bih_fullrecursion = {0};\ncvar_t mod_q3bsp_curves_collisions = {.integer = 1};\n\
";
        let rename = |f: String| {
            f.replace("Mod_CollisionBIH_TracePoint(", "C_Mod_CollisionBIH_TracePoint(")
                .replace("Collision_TracePointBrushFloat(", "C_Collision_TracePointBrushFloat(")
        };
        c += &rename(function(&mb, "void Mod_CollisionBIH_TracePoint("));
        c += "cvar_t mod_q3bsp_optimizedtraceline = {0};\n\
              void Mod_CollisionBIH_TraceLine(model_t *m, const frameblend_t *f, const skeleton_t *s, trace_t *t, const vec3_t a, const vec3_t b, int x, int y, int z) { abort(); }\n";
        c += &rename(function(&mb, "void Mod_CollisionBIH_TraceBrush("))
            .replace("void Mod_CollisionBIH_TraceBrush(", "void C_Mod_CollisionBIH_TraceBrush(")
            .replace("Collision_TraceBrushTriangleFloat(", "C_Collision_TraceBrushTriangleFloat(");
        c += &rename(function(&mb, "static void Mod_CollisionBIH_TraceLineShared("))
            .replace("static void Mod_CollisionBIH_TraceLineShared(", "void C_Mod_CollisionBIH_TraceLineShared(")
            .replace("Collision_TraceLineBrushFloat(", "C_Collision_TraceLineBrushFloat(")
            .replace("Collision_TraceLineTriangleFloat(", "C_Collision_TraceLineTriangleFloat(");
        // clip helpers: entity boxes (model_brush.c) and the extend steps (collision.c, made callable)
        c += &rename(function(&mb, "void Collision_ClipTrace_Box(")).replace("void Collision_ClipTrace_Box(", "void C_Collision_ClipTrace_Box(").replace("Collision_TraceLineBrushFloat(", "C_Collision_TraceLineBrushFloat(");
        c += &rename(function(&mb, "void Collision_ClipTrace_Point(")).replace("void Collision_ClipTrace_Point(", "void C_Collision_ClipTrace_Point(");
        let i = src.find("typedef struct extendtraceinfo_s").unwrap();
        let j = src[i..].find("extendtraceinfo_t;").unwrap() + i + 18;
        c += &src[i..j];
        c += "\n";
        c += &function(&src, "static void Collision_ClipExtendPrepare(").replace("static void Collision_ClipExtendPrepare(", "void C_Collision_ClipExtendPrepare(");
        c += &function(&src, "static void Collision_ClipExtendFinish(").replace("static void Collision_ClipExtendFinish(", "void C_Collision_ClipExtendFinish(");
        let ml = std::fs::read_to_string(engine.join("matrixlib.c")).unwrap();
        c += &function(&ml, "void Matrix4x4_Transform (const matrix4x4_t *in, const float v[3], float out[3])");
        c += &function(&ml, "void Matrix4x4_TransformPositivePlane(");
        c += &function(&src, "static void Collision_TranslateBrush(").replace("static void Collision_TranslateBrush(", "void C_Collision_TranslateBrush(");
        c += &function(&src, "static void Collision_TransformBrush(").replace("static void Collision_TransformBrush(", "void C_Collision_TransformBrush(");
        // the front-ends, calling the C helpers above
        c += "vec3_t vec3_origin = {0, 0, 0};\n";
        let front = |name: &str| {
            function(&src, &format!("void {name}("))
                .replace(&format!("void {name}("), &format!("void C_{name}("))
                .replace("Collision_ClipExtendPrepare(", "C_Collision_ClipExtendPrepare(")
                .replace("Collision_ClipExtendFinish(", "C_Collision_ClipExtendFinish(")
                .replace("Collision_ClipTrace_Box(", "C_Collision_ClipTrace_Box(")
                .replace("Collision_ClipTrace_Point(", "C_Collision_ClipTrace_Point(")
                .replace("Collision_TranslateBrush(", "C_Collision_TranslateBrush(")
                .replace("Collision_TransformBrush(", "C_Collision_TransformBrush(")
        };
        for f in ["Collision_ClipToGenericEntity", "Collision_ClipToWorld", "Collision_ClipLineToGenericEntity", "Collision_ClipLineToWorld", "Collision_ClipPointToGenericEntity", "Collision_ClipPointToWorld", "Collision_CombineTraces"] {
            c += &front(f);
        }
        // brush building: polygon helpers, a console that records, an allocator
        let pg = std::fs::read_to_string(engine.join("polygon.c")).unwrap();
        c += &function(&pg, "void PolygonD_QuadForPlane(");
        c += &function(&pg, "void PolygonD_Divide(");
        c += "#include <stdarg.h>\n#include <stdio.h>\n#undef vsnprintf\n\
              #define COLLISION_SNAP2 (2.0f / COLLISION_SNAPSCALE)\n#define COLLISION_EDGEDIR_DOT_EPSILON (0.999f)\n\
              static char xrs_test_log[65536]; static size_t xrs_test_loglen;\n\
              static void xrs_test_put(const char *m) { size_t n = strlen(m); if (xrs_test_loglen + n < sizeof(xrs_test_log)) { memcpy(xrs_test_log + xrs_test_loglen, m, n); xrs_test_loglen += n; } }\n\
              void Con_DPrint(const char *m) { xrs_test_put(m); }\n\
              void Con_DPrintf(const char *f, ...) { char b[4096]; va_list a; va_start(a, f); vsnprintf(b, sizeof(b), f, a); va_end(a); xrs_test_put(b); }\n\
              size_t xrs_test_log_take(char *out, size_t max) { size_t n = xrs_test_loglen < max ? xrs_test_loglen : max; memcpy(out, xrs_test_log, n); xrs_test_loglen = 0; return n; }\n\
              void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t align, const char *file, int line) {\n\
                char *b = calloc(1, size + 64 + 16); *(size_t *)b = size;\n\
                if (old) { size_t o = *(size_t *)((char *)old - 16); memcpy(b + 16, old, o < size ? o : size); free((char *)old - 16); }\n\
                return b + 16; }\n\
              void *xrs_mem_alloc(void *pool, size_t size) { return _Mem_Alloc(pool, NULL, size, 16, 0, 0); }\n\
              void *xrs_mem_realloc(void *pool, void *data, size_t size) { return _Mem_Alloc(pool, data, size, 16, 0, 0); }\n";
        c += &function(&src, "colbrushf_t *Collision_NewBrushFromPlanes(").replace("colbrushf_t *Collision_NewBrushFromPlanes(", "colbrushf_t *C_Collision_NewBrushFromPlanes(");
        // the trace cache: its block of collision.c, with stub traces that record their calls
        {
            let a = src.find("typedef struct collision_cachedtrace_parameters_s").unwrap();
            let b = src.find("#else\n// xonotic-rs: the trace cache").unwrap();
            c += "static struct { int stats[r_stat_count]; } xrs_test_refdef;\n#define r_refdef xrs_test_refdef\n\
                  cvar_t collision_cache = {.integer = 1};\ncvar_t collision_extendmovelength = {.value = 16};\n\
                  const matrix4x4_t identitymatrix = {{{1,0,0,0},{0,1,0,0},{0,0,1,0},{0,0,0,1}}};\n\
                  void _Mem_Free(void *d, const char *f, int l) { if (d) free((char *)d - 16); }\n\
                  int xrs_test_stats[2];\n\
                  void xrs_stat_photoncache(int cached) { xrs_test_stats[cached]++; }\n\
                  int xrs_test_refstat(int cached) { return xrs_test_refdef.stats[cached ? r_stat_photoncache_cached : r_stat_photoncache_traced]; }\n\
                  int xrs_test_dummy_end;\n";
            c += &src[a..b].replace("Collision_Cache_", "C_Collision_Cache_");
        }
        // fakes for the clip functions: they log their arguments (contents, not stack addresses) and return a
        // trace derived from them; the client traces of both sides run against these
        c += "int xrs_test_traces;\n\
              static unsigned long long xrs_log_buf[1 << 16]; static size_t xrs_log_n; static unsigned long long xrs_cur;\n\
              static void xrs_log(unsigned long long v) { xrs_cur = (xrs_cur ^ v) * 1099511628211ULL; if (xrs_log_n < (1 << 16)) xrs_log_buf[xrs_log_n++] = v; }\n\
              size_t xrs_test_log2_take(unsigned long long *out, size_t max) { size_t n = xrs_log_n < max ? xrs_log_n : max; memcpy(out, xrs_log_buf, n * 8); xrs_log_n = 0; return n; }\n\
              static void xrs_logf(const float *v, int n) { for (int i = 0; i < n; i++) { unsigned u; memcpy(&u, &v[i], 4); xrs_log(u); } }\n\
              static void xrs_logm(const matrix4x4_t *m) { if (!m) xrs_log(0); else xrs_logf(&m->m[0][0], 16); }\n\
              static void xrs_fake(trace_t *t, int id, model_t *model, const void *fb, const void *sk, const float *bmins, const float *bmaxs, int bsc, const matrix4x4_t *m, const matrix4x4_t *im, const float *start, const float *mins, const float *maxs, const float *end, int h, int s, int sm, float extend, int hs)\n\
              {\n\
                xrs_cur = 1469598103934665603ULL;\n\
                xrs_log(id); xrs_log((size_t)model); xrs_log((size_t)fb); xrs_log((size_t)sk);\n\
                if (bmins) xrs_logf(bmins, 3); if (bmaxs) xrs_logf(bmaxs, 3); xrs_log(bsc); xrs_logm(m); xrs_logm(im);\n\
                xrs_logf(start, 3); if (mins) xrs_logf(mins, 3); if (maxs) xrs_logf(maxs, 3); if (end) xrs_logf(end, 3);\n\
                xrs_log(h); xrs_log(s); xrs_log(sm); xrs_logf(&extend, 1); xrs_log(hs);\n\
                unsigned long long x = xrs_cur;\n\
                memset(t, 0, sizeof(*t)); xrs_test_traces++;\n\
                t->fraction = ((x >> 8) & 3) ? ((x >> 12) % 1001) / 1000.0 : 1;\n\
                const float *e = end ? end : start;\n\
                for (int k = 0; k < 3; k++) t->endpos[k] = start[k] + t->fraction * (e[k] - start[k]);\n\
                t->startsolid = ((x >> 24) & 15) == 0; t->allsolid = t->startsolid && ((x >> 28) & 1);\n\
                t->hitsupercontents = (x >> 32) & 0xff; t->plane.normal[2] = 1; t->plane.dist = (x >> 40) & 255;\n\
              }\n\
              void Collision_ClipToGenericEntity(trace_t *trace, model_t *model, const frameblend_t *fb, const skeleton_t *sk, const vec3_t bmins, const vec3_t bmaxs, int bsc, matrix4x4_t *matrix, matrix4x4_t *im, const vec3_t start, const vec3_t mins, const vec3_t maxs, const vec3_t end, int h, int s, int sm, float extend) { xrs_fake(trace, 1, model, fb, sk, bmins, bmaxs, bsc, matrix, im, start, mins, maxs, end, h, s, sm, extend, 0); }\n\
              void Collision_ClipToWorld(trace_t *trace, model_t *model, const vec3_t start, const vec3_t mins, const vec3_t maxs, const vec3_t end, int h, int s, int sm, float extend) { xrs_fake(trace, 2, model, 0, 0, 0, 0, 0, 0, 0, start, mins, maxs, end, h, s, sm, extend, 0); }\n\
              void Collision_ClipLineToGenericEntity(trace_t *trace, model_t *model, const frameblend_t *fb, const skeleton_t *sk, const vec3_t bmins, const vec3_t bmaxs, int bsc, matrix4x4_t *matrix, matrix4x4_t *im, const vec3_t start, const vec3_t end, int h, int s, int sm, float extend, qbool hs) { xrs_fake(trace, 3, model, fb, sk, bmins, bmaxs, bsc, matrix, im, start, 0, 0, end, h, s, sm, extend, hs); }\n\
              void Collision_ClipLineToWorld(trace_t *trace, model_t *model, const vec3_t start, const vec3_t end, int h, int s, int sm, float extend, qbool hs) { xrs_fake(trace, 4, model, 0, 0, 0, 0, 0, 0, 0, start, 0, 0, end, h, s, sm, extend, hs); }\n\
              void Collision_ClipPointToGenericEntity(trace_t *trace, model_t *model, const frameblend_t *fb, const skeleton_t *sk, const vec3_t bmins, const vec3_t bmaxs, int bsc, matrix4x4_t *matrix, matrix4x4_t *im, const vec3_t start, int h, int s, int sm) { xrs_fake(trace, 5, model, fb, sk, bmins, bmaxs, bsc, matrix, im, start, 0, 0, 0, h, s, sm, 0, 0); }\n\
              void Collision_ClipPointToWorld(trace_t *trace, model_t *model, const vec3_t start, int h, int s, int sm) { xrs_fake(trace, 6, model, 0, 0, 0, 0, 0, 0, 0, start, 0, 0, 0, h, s, sm, 0, 0); }\n\
              void Collision_CombineTraces(trace_t *cliptrace, const trace_t *trace, void *touch, qbool isbmodel) { xrs_log(7); xrs_log((size_t)touch); C_Collision_CombineTraces(cliptrace, trace, touch, isbmodel); }\n";
        // the client traces: their globals, the real matrix code, stubs for the entity list and models
        let ml = std::fs::read_to_string(engine.join("matrixlib.c")).unwrap();
        for f in ["void Matrix4x4_Invert_Simple (", "void Matrix4x4_CreateTranslate (", "void Matrix4x4_CreateFromQuakeEntity(", "void Matrix4x4_OriginFromMatrix ("] {
            c += &function(&ml, f);
        }
        c += "#include \"cl_collision.h\"\n\
              client_state_t cl; prvm_prog_t prvm_prog_list[PRVM_PROG_MAX]; gamemode_t gamemode; cvar_t sv_debugmove; prvm_eval_t prvm_badvalue;\n\
              void Con_Printf(const char *f, ...) { char b[4096]; va_list a; va_start(a, f); vsnprintf(b, sizeof(b), f, a); va_end(a); xrs_test_put(b); }\n\
              unsigned int PRVM_EDICT_NUM_ERROR(prvm_prog_t *prog, unsigned int n, const char *file, int line) { xrs_log(8); xrs_log(n); return 0; }\n\
              prvm_edict_t *xrs_test_touch[64]; int xrs_test_ntouch;\n\
              int World_EntitiesInBox(world_t *world, const vec3_t mins, const vec3_t maxs, int maxlist, prvm_edict_t **list) { xrs_log(9); xrs_logf(mins, 3); xrs_logf(maxs, 3); xrs_log(maxlist); for (int i = 0; i < xrs_test_ntouch; i++) list[i] = xrs_test_touch[i]; return xrs_test_ntouch; }\n\
              model_t *xrs_test_models[64];\n\
              model_t *CL_GetModelFromEdict(prvm_edict_t *ed) { xrs_log(10); return xrs_test_models[ed - prvm_prog_list[PRVM_PROG_CLIENT].edicts]; }\n\
              void xrs_test_hullround(model_t *m, const vec3_t a, const vec3_t b, vec3_t c, vec3_t d) { for (int i = 0; i < 3; i++) { c[i] = a[i] - 2.5f; d[i] = b[i] + 0.5f; } }\n";
        let clc = std::fs::read_to_string(engine.join("cl_collision.c")).unwrap();
        let ren = |t: String| t.replace("trace_t CL_TracePoint(", "trace_t C_CL_TracePoint(").replace("trace_t CL_TraceLine(", "trace_t C_CL_TraceLine(").replace("trace_t CL_TraceBox(", "trace_t C_CL_TraceBox(")
            .replace("= CL_TracePoint(", "= C_CL_TracePoint(").replace("return CL_TracePoint(", "return C_CL_TracePoint(").replace("= CL_TraceLine(", "= C_CL_TraceLine(");
        c += &function(&clc, "int CL_GenericHitSuperContentsMask(").replace("int CL_GenericHitSuperContentsMask(", "int C_CL_GenericHitSuperContentsMask(");
        c += "trace_t C_CL_TracePoint(const vec3_t start, int type, prvm_edict_t *passedict, int hitsupercontentsmask, int skipsupercontentsmask, int skipmaterialflagsmask, qbool hitnetworkbrushmodels, qbool hitnetworkplayers, int *hitnetworkentity, qbool hitcsqcentities);\n";
        c += "trace_t C_CL_TraceLine(const vec3_t start, const vec3_t end, int type, prvm_edict_t *passedict, int hitsupercontentsmask, int skipsupercontentsmask, int skipmaterialflagsmask, float extend, qbool hitnetworkbrushmodels, qbool hitnetworkplayers, int *hitnetworkentity, qbool hitcsqcentities, qbool hitsurfaces);\n";
        for f in ["trace_t CL_TracePoint(", "trace_t CL_TraceLine(", "trace_t CL_TraceBox("] {
            c += &ren(function(&clc, f));
        }
        // dynamic meshes
        let ms = std::fs::read_to_string(engine.join("model_shared.c")).unwrap();
        c += &function(&ms, "int Mod_Mesh_IndexForVertex(").replace("int Mod_Mesh_IndexForVertex(", "int C_Mod_Mesh_IndexForVertex(");
        c += &function(&ms, "void Mod_Mesh_AddTriangle(").replace("void Mod_Mesh_AddTriangle(", "void C_Mod_Mesh_AddTriangle(");
        // world visibility: the frustum test and the three functions of gl_rsurf.c that vis.rs replaces
        let rs = std::fs::read_to_string(engine.join("gl_rsurf.c")).unwrap();
        {
            let a = rs.find("#ifdef __SSE__\n#include <xmmintrin.h>").unwrap();
            let b = rs.find("void R_View_WorldVisibility_CullSurfacesFrustum(model_t *model").unwrap();
            c += "mempool_t *tempmempool;\n";
            c += &rs[a..b];
            let rest = &rs[rs.find("#ifdef XRS_RUST\n// xonotic-rs: the three functions").unwrap()..];
            for f in ["void R_View_WorldVisibility_CullSurfacesFrustum(", "void R_View_WorldVisibility_MakeClusterLeafs(", "int R_View_WorldVisibility_PVSLeafs("] {
                c += &function(rest, f).replace("R_View_WorldVisibility_", "C_R_View_WorldVisibility_");
            }
        }
        // UTF-8: utf8lib.c's ported region with its exported names renamed C_* (its tables keep their names: the
        // Rust reads u8_quake2utf8map), utf8_enable switchable by the test, COM_StringLengthNoColors of common.c
        {
            let u = std::fs::read_to_string(engine.join("utf8lib.c")).unwrap();
            let a = u.find("unsigned char utf8_lengths[256]").unwrap();
            let b = u.find("/** Pads a utf-8 string").unwrap();
            let cm = std::fs::read_to_string(engine.join("common.c")).unwrap();
            c += "#include \"utf8lib.h\"\n#include \"draw.h\"\ncvar_t utf8_enable;\nvoid xrs_test_set_utf8(int on) { utf8_enable.integer = on; }\n";
            c += &function(&cm, "size_t\nCOM_StringLengthNoColors(");
            let names = ["u8_strlen", "u8_strnlen", "u8_bytelen", "u8_byteofs", "u8_charidx", "u8_prevbyte", "u8_getchar_utf8_enabled", "u8_getnchar_utf8_enabled", "u8_fromchar", "u8_encodech", "u8_mbstowcs", "u8_wcstombs", "u8_COM_StringLengthNoColors"];
            for n in names {
                c += &format!("#define {n} C_{n}\n");
            }
            c += &u[a..b];
            c += "qbool C_u8_analyze(const char *s, size_t *st, size_t *ln, Uchar *ch, size_t maxlen) { return u8_analyze(s, st, ln, ch, maxlen); }\n\
                  size_t C_xrs_u8_strnlen_colorcodes(const char *s, size_t n) { return u8_strnlen_colorcodes(s, n); }\n\
                  size_t C_xrs_u8_bytelen_colorcodes(const char *s, size_t n) { return u8_bytelen_colorcodes(s, n); }\n";
            for n in names {
                c += &format!("#undef {n}\n");
            }
        }
        // text width: gl_draw.c's loop with stub fonts (ft2.c) that hash every call, so the test sees that the
        // Rust asks FreeType the same questions in the same order
        {
            let g = std::fs::read_to_string(engine.join("gl_draw.c")).unwrap();
            c += "#include \"ft2.h\"\n#include \"ft2_fontdefs.h\"\n\
                  unsigned long long xrs_font_log;\n\
                  static void xrs_flog(unsigned long long v) { xrs_font_log = (xrs_font_log ^ v) * 0x100000001b3ULL + 1; }\n\
                  static unsigned xrs_fbits(float f) { unsigned u; memcpy(&u, &f, 4); return u; }\n\
                  ft2_font_map_t *xrs_test_fmaps[16];\n\
                  int Font_IndexForSize(ft2_font_t *font, float size, float *outw, float *outh) {\n\
                    xrs_flog(1); xrs_flog(xrs_fbits(size)); xrs_flog(outw ? xrs_fbits(*outw) : 7); xrs_flog(outh ? xrs_fbits(*outh) : 7);\n\
                    if (outw && *outw > 4) *outw = floorf(*outw);\n\
                    if (outh && *outh > 4) *outh = floorf(*outh) + 0.5f;\n\
                    return ((int)(size * 3.0f)) % 18 - 1; }\n\
                  ft2_font_map_t *Font_MapForIndex(ft2_font_t *font, int index) { return index < 0 || index >= MAX_FONT_SIZES ? NULL : xrs_test_fmaps[index]; }\n\
                  qbool Font_GetMapForChar(ft2_font_t *font, int map_index, Uchar ch, ft2_font_map_t **outmap, int *outmapch) {\n\
                    xrs_flog(2); xrs_flog(map_index); xrs_flog(ch);\n\
                    if (ch % 61 == 17) { *outmap = NULL; return false; }\n\
                    *outmap = xrs_test_fmaps[(ch >> 8) & 15] ? xrs_test_fmaps[(ch >> 8) & 15] : xrs_test_fmaps[map_index & 15]; *outmapch = ch & 255; return true; }\n\
                  qbool Font_GetKerningForMap(ft2_font_t *font, int map_index, float w, float h, Uchar left, Uchar right, float *outx, float *outy) {\n\
                    xrs_flog(3); xrs_flog(map_index); xrs_flog(xrs_fbits(w)); xrs_flog(xrs_fbits(h)); xrs_flog(left); xrs_flog(right);\n\
                    if ((left + right) % 3) return false;\n\
                    *outx = ((int)(left % 7) - 3) * 0.37f; if (outy) *outy = ((int)(right % 5) - 2) * 0.21f; return true; }\n\
                  #define u8_getnchar_utf8_enabled C_u8_getnchar_utf8_enabled\n\
                  #define DrawQ_TextWidth_UntilWidth_TrackColors_Scale C_DrawQ_TextWidth_UntilWidth_TrackColors_Scale\n";
            c += &function(&g, "static int RGBstring_to_colorindex(");
            c += &function(&g, "float DrawQ_TextWidth_UntilWidth_TrackColors_Scale(const char *text");
            c += "#undef u8_getnchar_utf8_enabled\n#undef DrawQ_TextWidth_UntilWidth_TrackColors_Scale\n";
        }
        // string drawing: DrawQ_String_Scale twice, the original loop (C_) and the one handing over to text.rs (R_),
        // each into its own UI mesh, with the real Mod_Mesh_GetTexture/AddSurface (stub shaders), the text color
        // and pixel snapping of gl_draw.c, and test pictures
        {
            let g = std::fs::read_to_string(engine.join("gl_draw.c")).unwrap();
            let ms = std::fs::read_to_string(engine.join("model_shared.c")).unwrap();
            let span = |a: &str, b: &str| -> String {
                let i = g.find(a).unwrap_or_else(|| panic!("{a}"));
                let j = g[i..].find(b).unwrap_or_else(|| panic!("{b}")) + i + b.len();
                g[i..j].to_string()
            };
            // with the field for the port, which the C ignores
            c += &span("struct cachepic_s\n{", "\n};\n").replace("#ifdef XRS_RUST", "#if 1");
            c += &span("const vec4_t string_colors[] =", "};\n");
            c += "viddef_t vid; cvar_t vid_conwidth, vid_conheight, r_draw2d, r_textshadow, r_nearest_conchars, r_textcontrast, r_textbrightness;\n\
                  qbool r_draw2d_force;\n\
                  void xrs_test_set_draw(float shadow, int nearest, float contrast, float brightness, int vw, int vh, float cw, float ch) {\n\
                    r_textshadow.value = shadow; r_nearest_conchars.integer = nearest; r_textcontrast.value = contrast; r_textbrightness.value = brightness;\n\
                    vid.mode.width = vw; vid.mode.height = vh; vid_conwidth.value = cw; vid_conheight.value = ch; r_draw2d.integer = 1; }\n\
                  void xrs_test_set_draw2d(int on) { r_draw2d.integer = on; }\n\
                  model_t *xrs_test_uimesh;\n#undef CL_Mesh_UI\n#define CL_Mesh_UI() xrs_test_uimesh\n\
                  cachepic_t xrs_test_pics[8];\n\
                  cachepic_t *xrs_test_pic(int k) { cachepic_t *p = &xrs_test_pics[k]; memcpy(p->name, \"gfx/font\", 8); p->name[8] = (char)('0' + (k == 7 ? 1 : k)); p->name[9] = 0; p->width = 64 << (k % 3); p->height = 128 >> (k % 2); return p; }\n\
                  void R_Mod_DrawSky(struct entity_render_s *ent) {}\n void R_Mod_DrawAddWaterPlanes(struct entity_render_s *ent) {}\n\
                  qbool Mod_LoadTextureFromQ3Shader(struct mempool_s *mempool, const char *modelname, texture_t *texture, const char *name, qbool warnmissing, qbool fallback, int defaulttexflags, int defaultmaterialflags) {\n\
                    memset(texture, 0, sizeof(*texture)); { size_t n = strlen(name); if (n >= sizeof(texture->name)) n = sizeof(texture->name) - 1; memcpy(texture->name, name, n); texture->name[n] = 0; } texture->basematerialflags = defaultmaterialflags; texture->currentmaterialflags = defaultmaterialflags; return true; }\n";
            c += &function(&ms, "texture_t *Mod_Mesh_GetTexture(");
            c += &function(&ms, "msurface_t *Mod_Mesh_AddSurface(");
            c += &function(&g, "static float snap_to_pixel_x(float x, float roundUpAt)\n{");
            c += &function(&g, "static float snap_to_pixel_y(float y, float roundUpAt)\n{");
            c += &function(&g, "static void DrawQ_GetTextColor(float color[4], int colorindex, float r, float g, float b, float a, qbool shadow)\n{");
            c += &function(&g, "int Draw_GetPicWidth(");
            c += &function(&g, "int Draw_GetPicHeight(");
            c += &span("float DrawQ_Color[4];\n#ifdef XRS_RUST", "#endif\n").replace("#ifdef XRS_RUST", "#if 1");
            let f = function(&g, "float DrawQ_String_Scale(");
            c += "#define Mod_Mesh_IndexForVertex C_Mod_Mesh_IndexForVertex\n#define Mod_Mesh_AddTriangle C_Mod_Mesh_AddTriangle\n\
                  #define DrawQ_TextWidth_UntilWidth_TrackColors_Scale C_DrawQ_TextWidth_UntilWidth_TrackColors_Scale\n";
            c += &f.replace("float DrawQ_String_Scale(", "float C_DrawQ_String_Scale(");
            c += &f.replace("float DrawQ_String_Scale(", "float R_DrawQ_String_Scale(").replace("#ifdef XRS_RUST", "#if 1").replace("#ifndef XRS_RUST", "#if 0");
            c += "#undef Mod_Mesh_IndexForVertex\n#undef Mod_Mesh_AddTriangle\n#undef DrawQ_TextWidth_UntilWidth_TrackColors_Scale\n";
        }
        // word wrapping: COM_Wordwrap of common.c
        {
            let cm = std::fs::read_to_string(engine.join("common.c")).unwrap();
            c += &function(&cm, "int COM_Wordwrap(").replace("int COM_Wordwrap(", "int C_COM_Wordwrap(");
        }
        compile_engine_c(&engine, &out, "xrs_c_collision", &c);
        // collision_impactnudge is read through the cvar by the C and passed in by value to the Rust
    }

    /// the text from `a` up to and including the first `b` after it
    pub fn span(src: &str, a: &str, b: &str) -> String {
        let i = src.find(a).unwrap_or_else(|| panic!("{a} not found"));
        let j = src[i..].find(b).unwrap_or_else(|| panic!("{b} not found")) + i + b.len();
        src[i..j].to_string()
    }

    /// compiles C code (normally slices of engine sources with the exported names renamed C_*) against the
    /// engine's headers with the engine's float flags and defines, minus XRS_RUST, into the static library `name`
    pub fn compile_engine_c(engine: &Path, out: &Path, name: &str, c: &str) {
        let file = out.join(format!("{name}.c"));
        std::fs::write(&file, c).unwrap();
        let sdl = std::process::Command::new("sh").arg("-c").arg("pkg-config --cflags sdl3 2>/dev/null || sdl2-config --cflags").output().unwrap();
        let mut b = cc::Build::new();
        // the engine's own float flags (defrag/build.sh, makefile.inc), so the reference rounds as the engine does
        b.file(&file).include(&engine).flag("-w").opt_level(3);
        for f in ["-fno-math-errno", "-fno-trapping-math", "-mno-avx", "-ffp-contract=off", "-fno-strict-aliasing"] {
            b.flag(f);
        }
        for f in String::from_utf8_lossy(&sdl.stdout).split_whitespace() {
            b.flag(f);
        }
        b.define("XRS_QC", None).define("CONFIG_MENU", None).define("CONFIG_VIDEO_CAPTURE", None).define("_FILE_OFFSET_BITS", "64").define("__KERNEL_STRICT_NAMES", None);
        b.compile(name);
    }
}
