// With the difftest feature, compiles the engine's original C for the subsystems this crate replaces, with the
// exported functions renamed C_*, so tests/ can run both on the same input. Never part of the engine build.
fn main() {
    #[cfg(feature = "difftest")]
    difftest::build();
}

#[cfg(feature = "difftest")]
mod difftest {
    use std::path::Path;

    /// the text of one top-level C function (from its signature to the closing brace in column 0)
    fn function(src: &str, signature: &str) -> String {
        let i = src.find(signature).unwrap_or_else(|| panic!("{signature} not found"));
        let j = src[i..].find("\n}\n").expect("function end") + i + 3;
        src[i..j].to_string()
    }

    pub fn build() {
        let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engine");
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        for f in ["bih.c", "collision.c", "collision.h", "model_shared.h", "model_brush.c", "matrixlib.c", "polygon.c"] {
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
              void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t align, const char *file, int line) { return calloc(1, size + 64); }\n\
              void *xrs_mem_alloc(void *pool, size_t size) { return calloc(1, size + 64); }\n";
        c += &function(&src, "colbrushf_t *Collision_NewBrushFromPlanes(").replace("colbrushf_t *Collision_NewBrushFromPlanes(", "colbrushf_t *C_Collision_NewBrushFromPlanes(");
        // the trace cache: its block of collision.c, with stub traces that record their calls
        {
            let a = src.find("typedef struct collision_cachedtrace_parameters_s").unwrap();
            let b = src.find("typedef struct extendtraceinfo_s").unwrap();
            c += "static struct { int stats[r_stat_count]; } xrs_test_refdef;\n#define r_refdef xrs_test_refdef\n\
                  cvar_t collision_cache = {.integer = 1};\ncvar_t collision_extendmovelength = {.value = 16};\n\
                  const matrix4x4_t identitymatrix = {{{1,0,0,0},{0,1,0,0},{0,0,1,0},{0,0,0,1}}};\n\
                  void _Mem_Free(void *d, const char *f, int l) { free(d); }\n\
                  int xrs_test_stats[2]; int xrs_test_traces;\n\
                  void xrs_stat_photoncache(int cached) { xrs_test_stats[cached]++; }\n\
                  int xrs_test_refstat(int cached) { return xrs_test_refdef.stats[cached ? r_stat_photoncache_cached : r_stat_photoncache_traced]; }\n\
                  static void xrs_test_fake(trace_t *t, void *model, const float *m, const float *s, const float *e, int h, float x) {\n\
                    memset(t, 0, sizeof(*t)); xrs_test_traces++; t->fraction = s[0] * 0.5 + e[1] + h + x + (m ? m[3] : 7); t->endpos[2] = (double)(size_t)model; t->hitsupercontents = h; }\n\
                  void Collision_ClipLineToGenericEntity(trace_t *trace, model_t *model, const frameblend_t *fb, const skeleton_t *sk, const vec3_t bmins, const vec3_t bmaxs, int bsc, matrix4x4_t *matrix, matrix4x4_t *im, const vec3_t start, const vec3_t end, int h, int s, int sm, float extend, qbool hs) { xrs_test_fake(trace, model, &matrix->m[0][0], start, end, h ^ s ^ sm, extend); }\n\
                  void Collision_ClipLineToWorld(trace_t *trace, model_t *model, const vec3_t start, const vec3_t end, int h, int s, int sm, float extend, qbool hs) { xrs_test_fake(trace, model, NULL, start, end, h ^ s ^ sm, extend); }\n";
            c += &src[a..b].replace("Collision_Cache_", "C_Collision_Cache_");
        }
        let file = out.join("collision_ref.c");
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
        b.compile("xrs_c_collision");
        // collision_impactnudge is read through the cvar by the C and passed in by value to the Rust
    }
}
