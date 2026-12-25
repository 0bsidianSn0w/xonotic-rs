// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/draw2d_diff.rs: the 2D parts of gl_draw.c and all of sbar.c that draws, compiled twice from the
// same text: as the engine's original C (names starting with draw2d_C_) and with XRS_RUST defined (draw2d_R_), the thin C
// around the Rust. So the test covers that glue too. draw2d_harness.c has what both need of the engine, written so that
// everything they do ends up in a log, and the code that drives them.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// every global name of the engine that the code or the harness defines
const NAMES: &str = "
    CRC_Block Con_Printf Con_DPrintf dp__strlcpy dpsnprintf dpvsnprintf va Sys_Print Sys_TimeString com_token com_token_len COM_ParseToken_Simple
    _Mem_Alloc _Mem_Free FS_LoadFile tempmempool
    R_SkinFrame_MarkUsed R_SkinFrame_PurgeSkinFrame R_SkinFrame_LoadExternal R_SkinFrame_LoadExternal_SkinFrame R_SkinFrame_LoadInternalBGRA
    R_UpdateTexture R_TextureWidth R_TextureHeight Image_GetStockPicSize R_Mod_DrawSky R_Mod_DrawAddWaterPlanes
    Font_LoadFont Font_UnloadFont Font_MapForIndex Font_SnapTo con_linewidth developer_font
    Mod_Mesh_GetTexture Mod_Mesh_AddSurface Mod_Mesh_IndexForVertex Mod_Mesh_AddTriangle Mod_Mesh_Reset Mod_LoadTextureFromQ3Shader
    cl_meshentitymodels vid vid_conwidth vid_conheight cl cls sv host gamemode teamplay dp_fonts drawtexturepool draw_frame r_refdef
    gl_texturecompression_2d gl_texturecompression r_nearest_2d r_nearest_conchars r_textshadow r_textbrightness r_textcontrast
    r_font_postprocess_blur r_font_postprocess_outline r_font_postprocess_shadow_x r_font_postprocess_shadow_y r_font_postprocess_shadow_z
    r_font_hinting r_font_antialias r_font_always_reload r_draw2d_force
    Draw_CachePic_Flags Draw_CachePic Draw_GetPicName Draw_GetPicWidth Draw_GetPicHeight Draw_IsPicLoaded Draw_GetPicTexture Draw_Frame Draw_NewPic
    Draw_FreePic LoadFont FindFont DrawQ_Pic DrawQ_RotPic DrawQ_Fill DrawQ_SuperPic DrawQ_Line DrawQ_String DrawQ_TextWidth
    Matrix4x4_OriginFromMatrix Matrix4x4_Transform SV_TraceLine CL_TraceLine prvm_prog_list collision_extendmovelength
    MSG_WriteByte MSG_WriteString palette_rgb_pantsscoreboard palette_rgb_shirtscoreboard v_dmg_time v_dmg_roll v_dmg_pitch v_kicktime
    crosshair crosshair_size r_letterbox cl_prydoncursor sb_lines sb_showscores sb_disc sb_nums sb_colon sb_slash sb_ibar sb_sbar sb_scorebar
    sb_sbar_minimal sb_sbar_overlay sb_weapons sb_ammo sb_sigil sb_armor sb_items sb_faces sb_health sb_face_invis sb_face_quad sb_face_invuln
    sb_face_invis_invuln rsb_invbar rsb_weapons rsb_items rsb_ammo rsb_teambord hsb_weapons hipweapons hsb_items zymsb_crosshair_center
    zymsb_crosshair_line zymsb_crosshair_health zymsb_crosshair_ammo zymsb_crosshair_clip zymsb_crosshair_background zymsb_crosshair_left1
    zymsb_crosshair_left2 zymsb_crosshair_right sb_ranking sb_complete sb_inter sb_finale cl_showfps cl_showsound cl_showblur cl_showspeed
    cl_showspeed_factor cl_showtopspeed cl_showtime cl_showtime_format cl_showdate cl_showdate_format cl_showtex sbar_alpha_bg sbar_alpha_fg
    sbar_hudselector sbar_scorerank sbar_gametime sbar_miniscoreboard_size sbar_flagstatus_right sbar_flagstatus_pos sbar_info_pos
    cl_deathscoreboard crosshair_color_red crosshair_color_green crosshair_color_blue crosshair_color_alpha sbar_x sbar_y Sbar_GetSortedPlayerIndex
    Sbar_SortFrags Sbar_ShowFPS_Update Sbar_ShowFPS Sbar_Draw Sbar_Score Sbar_DeathmatchOverlay topspeed topspeedxy current_time top_time topxy_time
    run_pics run_hud dump_log mesh bench_pics bench_sort";

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let (draw, sbar, common, model, ft2) = (read("gl_draw.c"), read("sbar.c"), read("common.c"), read("model_shared.c"), read("ft2.c"));
    let crc = read("com_crc16.c");
    read("xrs_draw2d.h");
    let harness = Path::new(env!("CARGO_MANIFEST_DIR")).join("difftest/draw2d_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let harness = std::fs::read_to_string(harness).unwrap();
    let (mocks, drivers) = harness.split_once("//@ENGINE\n").unwrap();
    let upto = |src: &str, a: &str, b: &str| span(src, a, b).strip_suffix(b).unwrap().to_string();

    let mut body = String::new();
    body += "#define CRC_INIT_VALUE 0xffff\n#define CRC_XOR_VALUE 0\n";
    body += &span(&crc, "static const u16 crctable[256] =", "};\n");
    body += &function(&crc, "unsigned short CRC_Block(");
    // the mesh functions as the engine had them all in C; the port has its own way in and out of them
    for f in ["texture_t *Mod_Mesh_GetTexture(", "msurface_t *Mod_Mesh_AddSurface(", "int Mod_Mesh_IndexForVertex(", "void Mod_Mesh_AddTriangle(", "void Mod_Mesh_Reset("] {
        body += &function(&model, f).replace("#ifdef XRS_RUST", "#if 0");
    }
    body += &function(&common, "int dpvsnprintf (");
    body += &function(&common, "int dpsnprintf (");
    body += &function(&common, "char *va(");
    body += &function(&common, "qbool COM_ParseToken_Simple(");
    body += &function(&ft2, "float Font_SnapTo(");
    body += &upto(&draw, "struct cachepic_s\n{", "cvar_t r_textshadow =").replace("#ifdef XRS_RUST", "#if 1");
    body += &upto(&draw, "static cachepic_t *cachepichash[", "/*\n===============\nDraw_Init");
    body += "qbool r_draw2d_force = false;\n";
    body += &upto(&draw, "#ifdef XRS_RUST\nvoid DrawQ_Pic(float x", "/// color tag printing");
    body += &upto(&draw, "#ifndef XRS_RUST\nvoid DrawQ_SuperPic(", "void DrawQ_SetClipArea(");
    // the HUD draws into the log
    const LOGGED: [(&str, &str); 7] = [
        ("DrawQ_Pic", "log_pic"), ("DrawQ_Fill", "log_fill"), ("DrawQ_SuperPic", "log_superpic"), ("DrawQ_String", "log_string"),
        ("DrawQ_TextWidth", "log_textwidth"), ("Draw_CachePic", "log_cachepic"), ("Draw_IsPicLoaded", "log_isloaded"),
    ];
    for (n, log) in LOGGED {
        body += &format!("#undef {n}\n#define {n} {log}\n");
    }
    body += "#define time(t) log_time(t)\n";
    body += span(&harness, "//@HUDMOCKS\n", "//@HUDMOCKS_END\n").as_str();
    body += &upto(&sbar, "cachepic_t *sb_disc;", "static void Sbar_IntermissionOverlay (void);");
    body += "static void Sbar_IntermissionOverlay (void);\nstatic void Sbar_FinaleOverlay (void);\n";
    body += &sbar[sbar.find("int sbar_x, sbar_y;").unwrap()..];

    let mocks = mocks.replace(&span(&harness, "//@HUDMOCKS\n", "//@HUDMOCKS_END\n"), "");
    for side in ["C", "R"] {
        let mut c = String::new();
        for n in NAMES.split_whitespace() {
            c += &format!("#define {n} draw2d_{side}_{n}\n");
        }
        c += &mocks;
        if side == "R" {
            c += "#define XRS_RUST\n#include \"xrs_draw2d.h\"\n";
        }
        c += &body;
        for (n, _) in LOGGED {
            c += &format!("#undef {n}\n#define {n} draw2d_{side}_{n}\n");
        }
        if side == "R" {
            // the parts that only Rust calls now
            c += "#define Sbar_DrawInventory xrs_sbar_inventory\n#define Sbar_DrawFrags xrs_sbar_frags\n#define Sbar_DrawXNum xrs_sbar_drawxnum\n";
            c += "#define Sbar_DrawFace() xrs_sbar_face(vid_conheight.integer - SBAR_HEIGHT)\n#define Sbar_MiniDeathmatchOverlay xrs_sbar_miniscoreboard\n";
            c += "#undef Sbar_Score\n#define Sbar_Score xrs_sbar_score\n";
            // a function, so that the random arguments are evaluated in the same order
            c += "static void Sbar_DrawGauge(float x, float y, cachepic_t *pic, float w, float h, float ry, float rh, float c1, float c2, float r1, float g1, float b1, float a1, float r2, float g2, float b2, float a2, float r3, float g3, float b3, float a3, int flags)\n";
            c += "{\n\tconst float colors[3][4] = {{r1, g1, b1, a1}, {r2, g2, b2, a2}, {r3, g3, b3, a3}};\n\txrs_sbar_gauge(x, y, pic, w, h, ry, rh, c1, c2, colors, flags);\n}\n";
        }
        c += drivers;
        compile_engine_c(engine, out, &format!("xrs_c_draw2d_{side}"), &c);
    }
}
