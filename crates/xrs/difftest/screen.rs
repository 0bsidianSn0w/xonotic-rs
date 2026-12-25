// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/screen_diff.rs: r_sprites.c, r_explosion.c, r_sky.c and the parts of view.c, cl_screen.c,
// cap_avi.c and cap_ogg.c that calculate, compiled twice from the same text: as the engine's original C (screen_C_*) and
// with XRS_RUST defined (screen_R_*), the thin C around the Rust. difftest/screen_harness.c has what both need of the
// engine, which writes all it is asked to do into a log, and the code that drives them.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let upto = |src: &str, a: &str, b: &str| span(src, a, b).strip_suffix(b).unwrap().to_string();
    let harness = Path::new(env!("CARGO_MANIFEST_DIR")).join("difftest/screen_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let harness = std::fs::read_to_string(harness).unwrap();
    let (mocks, drivers) = harness.split_once("//@ENGINE\n").unwrap();
    read("xrs_screen.h");
    let (sprites, explosion, sky, view, screen) = (read("r_sprites.c"), read("r_explosion.c"), read("r_sky.c"), read("view.c"), read("cl_screen.c"));
    let (avi, ogg, palette) = (read("cap_avi.c"), read("cap_ogg.c"), read("palette.c"));

    let mut body = read("matrixlib.c") + &function(&read("mathlib.c"), "void PlaneClassify(");
    for src in [&view, &screen] {
        for line in src.lines().filter(|l| l.starts_with("cvar_t ") && l.ends_with("};")) {
            body += &format!("{line}\n");
        }
    }
    body += &upto(&palette, "void BuildGammaTable16(", "static void Palette_Shutdown(");
    body += &sprites;
    body += &explosion;
    body += &upto(&sky, "// FIXME: fix skybox after vid_restart", "/*\n==================\nR_SetSkyBox");
    body += &upto(&sky, "static const float skyboxvertex3f", "//====");
    body += &upto(&view, "void V_MakeViewIsometric(void)", "#ifndef XRS_RUST\nvoid V_FadeViewFlashs");
    body += &upto(&screen, "char\t\tscr_centerstring[", "/*\n==============\nSCR_DrawTurtle");
    body += &upto(&screen, "static void SCR_CaptureVideo_BeginVideo(void)", "void SCR_CaptureVideo_EndVideo(void)");
    body += &upto(&screen, "qbool SCR_ScreenShot(char *filename", "//====");
    // parts of long functions
    body += "static void view_size(void)\n{\n";
    body += &upto(&screen, "\tif (!scr_loading && cls.signon == SIGNONS)\n\t{\n", "\t\t// if CSQC is loaded");
    body += "\t}\n}\nstatic double drawscreenstart, cl_updatescreen_quality = 1;\nstatic void quality(void)\n{\n\tdouble drawscreendelta;\n";
    body += &upto(&screen, "\tif(drawscreenstart)\n", "\tdrawscreenstart = Sys_DirtyTime();");
    body += "}\nstatic void rainbow(void)\n{\n";
    body += &upto(&screen, "\tif(IS_NEXUIZ_DERIVED(gamemode))\n\t{\n\t\t// play", "#ifdef CONFIG_VIDEO_CAPTURE\n\tif (vid_hidden");
    body += "}\n";
    body += &upto(&screen, "typedef struct loadingscreenstack_s", "/// User-friendly connection status");
    body += &upto(&screen, "void SCR_PushLoadingScreen (", "qbool R_Stereo_ColorMasking(void)");
    body += &upto(&avi, "static void SCR_CaptureVideo_ConvertFrame_BGRA_to_I420_flip(", "static void SCR_CaptureVideo_Avi_VideoFrames(");
    body += "typedef struct { int y_width, y_height, y_stride, uv_width, uv_height, uv_stride; unsigned char *y, *u, *v; } yuv_buffer;\n";
    body += "typedef struct { yuv_buffer yuv[2]; int yuvi; } capturevideostate_ogg_formatspecific_t;\n";
    body += "#define LOAD_FORMATSPECIFIC_OGG() capturevideostate_ogg_formatspecific_t *format = (capturevideostate_ogg_formatspecific_t *) cls.capturevideo.formatspecific\n";
    body += &upto(&ogg, "static void SCR_CaptureVideo_Ogg_ConvertFrame_BGRA_to_YUV(", "static void SCR_CaptureVideo_Ogg_VideoFrames(");

    for side in ["C", "R"] {
        let name = format!("xrs_c_screen_{side}");
        let mut c = format!("#define ENTRY(name) screen_{side}_##name\n{mocks}");
        if side == "R" {
            c += "#define XRS_RUST\n#include \"xrs_screen.h\"\n";
        }
        c += &body;
        c += drivers;
        compile_engine_c(engine, out, &name, &c);
        // the other global names are the engine's: hidden, so that they don't clash with those of other tests
        let status = std::process::Command::new("objcopy")
            .args(["--wildcard", &format!("--keep-global-symbol=screen_{side}_*")])
            .arg(out.join(format!("lib{name}.a")))
            .status()
            .expect("objcopy (binutils)");
        assert!(status.success());
    }
}
