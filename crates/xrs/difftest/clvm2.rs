// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/clvm2_diff.rs. What clvm_cmds.c has under #ifndef XRS_CLVM2_H is compiled as the original C, and
// its table xrs_clvm2_env as the engine has it for the Rust, so that is tested too. Each side has a client, program,
// scene, message and fonts of its own (`cl` is clvm2_cl[side]). The engine functions they call are stand-ins that log
// their arguments, with floats as their bits, and answer from the same random numbers; strings, matrices and the
// functions that read a message are the original C. The driver at the end (clvm2_driver.c) gives both the same input and
// compares all that they leave.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

const HEAD: &str = r##"
#include <setjmp.h>
#include <time.h>
#include "quakedef.h"
#include "prvm_cmds.h"
#include "csprogs.h"
#include "cl_collision.h"
#include "cl_particles.h"
#include "r_shadow.h"
#include "image.h"
#include "jpeg.h"
#include "palette.h"
#include "sbar.h"
#undef vsnprintf
#undef snprintf
#undef strcpy
#undef sprintf
#define PRVM_KNOWNSTRINGBASE 0x40000000

static int clvm2_side, clvm2_quiet; // which side runs
#define SIDE clvm2_side
static jmp_buf clvm2_jump;
static struct { char text[1 << 21]; size_t len; } clvm2_log[2];
static void clvm2_logv(const char *fmt, va_list va)
{
	int s = clvm2_side; size_t room = sizeof(clvm2_log[s].text) - clvm2_log[s].len;
	if (clvm2_quiet) return;
	vsnprintf(clvm2_log[s].text + clvm2_log[s].len, room, fmt, va);
	// (a message ends where it would when it is printed: one has a NUL in it)
	clvm2_log[s].len += strlen(clvm2_log[s].text + clvm2_log[s].len);
}
static void clvm2_print(const char *fmt, ...) { va_list va; va_start(va, fmt); clvm2_logv(fmt, va); va_end(va); }
static void clvm2_dprint(const char *fmt, ...) { va_list va; clvm2_print("D:"); va_start(va, fmt); clvm2_logv(fmt, va); va_end(va); }
static void clvm2_warning(prvm_prog_t *prog, const char *fmt, ...) { va_list va; clvm2_print("\nwarning %i:", (int)prog->argc); va_start(va, fmt); clvm2_logv(fmt, va); va_end(va); }
static void clvm2_error(const char *fmt, ...) { va_list va; clvm2_print("\nerror:"); va_start(va, fmt); clvm2_logv(fmt, va); va_end(va); longjmp(clvm2_jump, 1); }
static void clvm2_float(float f) { int b; memcpy(&b, &f, 4); clvm2_print(" %08x", f != f ? 0x7fc00000 : b); }
static void clvm2_vec(const float *f, int n) { int i; for (i = 0;i < n;i++) clvm2_float(f[i]); }
/// what is called, then its arguments: f float, i int, s string, v vector, 4 four floats, m matrix, n end of the line
static void clvm2_call(const char *what, const char *kinds, ...)
{
	va_list va;
	if (clvm2_quiet) return;
	clvm2_print("\n%s", what); va_start(va, kinds);
	for (;*kinds;kinds++) switch (*kinds)
	{
	case 'f': clvm2_float(va_arg(va, double)); break;
	case 'i': clvm2_print(" %i", va_arg(va, int)); break;
	case 's': { const char *s = va_arg(va, const char *); clvm2_print(s ? " \"%.300s\"" : " null", s); break; }
	case 'v': { const float *f = va_arg(va, const float *); if (f) clvm2_vec(f, 3); else clvm2_print(" null"); break; }
	case '4': { const float *f = va_arg(va, const float *); if (f) clvm2_vec(f, 4); else clvm2_print(" null"); break; }
	case 'm': clvm2_vec(va_arg(va, const matrix4x4_t *)->m[0], 16); break;
	}
	va_end(va);
}

static unsigned long long clvm2_rng[2];
static unsigned rnd(void) { unsigned long long x = clvm2_rng[SIDE]; x ^= x << 13; x ^= x >> 7; x ^= x << 17; clvm2_rng[SIDE] = x; return (unsigned)(x >> 24); }
static int below(int n) { return (int)(rnd() % (unsigned)n); }
static float unit(void) { return ((int)(rnd() % 2001) - 1000) * 0.001f; }
static float tame(void) { return below(4) ? ((int)(rnd() % 20001) - 10000) * 0.037f : 0; }
static float rf(void)
{
	switch (below(24))
	{
	case 0: case 1: return 0; case 2: return -0.0f; case 3: return 1; case 4: return -1; case 5: return (float)below(400) - 200; case 6: return (rnd() & 1 ? 1e10f : -3e9f) * (1 + below(5)); case 7: return below(5) ? 0.5f : 1.0f / 0.0f;
	case 8: return below(6) ? 1e-3f : 0.0f / 0.0f; default: return ((int)(rnd() % 200001) - 100000) * 0.0037f;
	}
}
static unsigned clvm2_hash(const char *s) { unsigned h = 2166136261u; while (*s) h = (h ^ (unsigned char)*s++) * 16777619u; h ^= h >> 13; h *= 2654435761u; return h ^ h >> 16; }

static client_state_t clvm2_cl[2]; static client_static_t clvm2_cls[2]; static sizebuf_t clvm2_message[2]; static char clvm2_readbuf[2][MAX_INPUTLINE];
static r_refdef_t clvm2_refdef[2]; static viddef_t clvm2_vid; static prvm_prog_t clvm2_progs[2][PRVM_PROG_MAX];
static dp_fonts_t clvm2_fonts[2]; static dp_font_t clvm2_fontlist[2][4];
static matrix4x4_t clvm2_nobob[2], clvm2_withbob[2]; static r_refdef_view_t clvm2_original[2], clvm2_main[2];
#define cl clvm2_cl[SIDE]
#define cls clvm2_cls[SIDE]
#define cl_message clvm2_message[SIDE]
#define cl_readstring clvm2_readbuf[SIDE]
#define r_refdef clvm2_refdef[SIDE]
#define prvm_prog_list clvm2_progs[SIDE]
#define vid clvm2_vid
#define dp_fonts clvm2_fonts[SIDE]
#define viewmodelmatrix_nobob clvm2_nobob[SIDE]
#define viewmodelmatrix_withbob clvm2_withbob[SIDE]
#define csqc_original_r_refdef_view clvm2_original[SIDE]
#define csqc_main_r_refdef_view clvm2_main[SIDE]
#define DrawQ_Color clvm2_color
static float clvm2_color[4];
#define com_token clvm2_com_token
static char clvm2_com_token[MAX_INPUTLINE];
#define palette_rgb clvm2_palette
static unsigned char clvm2_palette[256][3];
#define image_width clvm2_image_width
#define image_height clvm2_image_height
static int clvm2_image_width, clvm2_image_height;
#define key_consoleactive clvm2_consoleactive
static int clvm2_consoleactive;
#define key_dest clvm2_key_dest
static keydest_t clvm2_key_dest;
#define in_mouse_x clvm2_mouse_x
#define in_mouse_y clvm2_mouse_y
#define in_windowmouse_x clvm2_windowmouse_x
#define in_windowmouse_y clvm2_windowmouse_y
static float clvm2_mouse_x, clvm2_mouse_y, clvm2_windowmouse_x, clvm2_windowmouse_y;

#define Con_Printf clvm2_print
#define Con_DPrintf clvm2_dprint
#define VM_Warning clvm2_warning
#define PRVM_EDICT_NUM_ERROR clvm2_edict_error
static unsigned clvm2_edict_error(prvm_prog_t *prog, unsigned n, const char *file, int line) { clvm2_error("bad edict %u\n", n); return 0; }
#undef Mem_Alloc
#undef Mem_Free
#define Mem_Alloc(pool, size) calloc(1, (size) ? (size) : 1)
#define Mem_Free(p) clvm2_free(p)
static void clvm2_free(void *p) { if (!p) abort(); free(p); }
#undef Mem_AllocPool
#undef Mem_FreePool
#define Mem_AllocPool(name, flags, parent) NULL
#define Mem_FreePool(pool) ((void)(pool))
#define vmpartspawner clvm2_vmpartspawner
#define dp__strlcpy clvm2_strlcpy
static size_t clvm2_strlcpy(char *dst, const char *src, size_t size, const char *func, unsigned line)
{
	size_t n = strnlen(src, size);
	if (n == size) { n = size - 1; clvm2_print("\n%s: truncated", !strncmp(func, "C_", 2) ? func + 2 : func); }
	memcpy(dst, src, n); dst[n] = 0; return n;
}
#define dpsnprintf clvm2_snprintf
static int clvm2_snprintf(char *b, size_t size, const char *fmt, ...) { va_list va; int n; va_start(va, fmt); n = vsnprintf(b, size, fmt, va); va_end(va); return n; }

// ---- stand-ins ----
#define NUM(ed) ((ed) ? (int)((ed) - CLVM_prog->edicts) : -1)
#define Sys_DirtyTime clvm2_dirtytime
static double clvm2_clock[2];
static double clvm2_dirtytime(void) { static const double step[8] = {0.25, 0.5, 1, -3, 0.125, 2000, 0.75, 2}; int n = (int)clvm2_clock[SIDE]++; if (clvm2_quiet) return 5; clvm2_print("\ntime"); return n % 37 == 36 ? 0.0 / 0.0 : 100000 + n * 0.001 + step[n & 7]; }
#define PRVM_ED_Free clvm2_ed_free
static void clvm2_ed_free(prvm_prog_t *prog, prvm_edict_t *ed) { clvm2_call("free edict", "i", NUM(ed)); if (!clvm2_quiet) ed->free = true; }
#define COM_ParseToken_VM_Tokenize clvm2_parsetoken
static qbool clvm2_parsetoken(const char **p, qbool newline)
{
	const char *s = *p; int n = 0;
	while (*s == ' ') s++;
	if (!*s) { *p = NULL; return false; }
	while (*s && *s != ' ' && n < MAX_INPUTLINE - 1) com_token[n++] = *s++;
	com_token[n] = 0; *p = s; return true;
}
// a picture is its number, which its name says
#define Draw_CachePic_Flags clvm2_cachepic
static cachepic_t *clvm2_cachepic(const char *path, unsigned flags) { clvm2_call("cachepic", "si", path, flags); return (cachepic_t *)(size_t)(16 + clvm2_hash(path) % 1000); }
#define PIC(pic) ((int)(size_t)(pic))
#define Draw_IsPicLoaded clvm2_picloaded
static qbool clvm2_picloaded(cachepic_t *pic) { return PIC(pic) % 3 != 0; }
#define Draw_GetPicWidth clvm2_picwidth
static int clvm2_picwidth(cachepic_t *pic) { return PIC(pic) % 100; }
#define Draw_GetPicHeight clvm2_picheight
static int clvm2_picheight(cachepic_t *pic) { return PIC(pic) % 77; }
#define Draw_NewPic clvm2_newpic
static cachepic_t *clvm2_newpic(const char *name, int w, int h, unsigned char *pixels, textype_t type, int flags) { clvm2_call("newpic", "siiiii", name, w, h, pixels ? pixels[0] : -1, (int)type, flags); return NULL; }
#define JPEG_LoadImage_BGRA clvm2_jpeg
static unsigned char *clvm2_jpeg(const unsigned char *f, int size, int *mip)
{
	unsigned h = 5; int i; unsigned char *p;
	for (i = 0;i < size;i++) h = h * 31 + f[i];
	clvm2_call("jpeg", "iii", size, h, mip != NULL); image_width = h % 9; image_height = h % 11;
	if (h % 4 == 0) return NULL;
	p = malloc(4); p[0] = (unsigned char)h; return p;
}
#define DrawQ_Pic clvm2_pic
static void clvm2_pic(float x, float y, cachepic_t *pic, float w, float h, float r, float g, float b, float a, int flags) { clvm2_call("pic", "ffiffffffi", x, y, PIC(pic), w, h, r, g, b, a, flags); }
#define DrawQ_RotPic clvm2_rotpic
static void clvm2_rotpic(float x, float y, cachepic_t *pic, float w, float h, float ox, float oy, float angle, float r, float g, float b, float a, int flags) { clvm2_call("rotpic", "ffifffffffffi", x, y, PIC(pic), w, h, ox, oy, angle, r, g, b, a, flags); }
#define DrawQ_SuperPic clvm2_superpic
static void clvm2_superpic(float x, float y, cachepic_t *pic, float w, float h, float s1, float t1, float r1, float g1, float b1, float a1, float s2, float t2, float r2, float g2, float b2, float a2, float s3, float t3, float r3, float g3, float b3, float a3, float s4, float t4, float r4, float g4, float b4, float a4, int flags)
{
	clvm2_call("superpic", "ffiffffffffffffffffffffffffffi", x, y, PIC(pic), w, h, s1, t1, r1, g1, b1, a1, s2, t2, r2, g2, b2, a2, s3, t3, r3, g3, b3, a3, s4, t4, r4, g4, b4, a4, flags);
}
#define DrawQ_Fill clvm2_fill
static void clvm2_fill(float x, float y, float w, float h, float r, float g, float b, float a, int flags) { clvm2_call("fill", "ffffffffi", x, y, w, h, r, g, b, a, flags); }
#define DrawQ_String_Scale clvm2_string
static float clvm2_string(float x, float y, const char *text, size_t maxlen, float w, float h, float sw, float sh, float r, float g, float b, float a, int flags, int *outcolor, qbool ignore, const dp_font_t *fnt)
{
	char one[2] = {maxlen ? text[0] : 0, 0}; int i;
	clvm2_call("string", "ffsiffffffffiiii", x, y, maxlen ? one : text, (int)maxlen, w, h, sw, sh, r, g, b, a, flags, outcolor != NULL, (int)ignore, (int)(fnt - dp_fonts.f));
	for (i = 0;i < 3 && !clvm2_quiet;i++) DrawQ_Color[i] = unit();
	return 1;
}
#define DrawQ_TextWidth_UntilWidth_TrackColors_Scale clvm2_textwidth
static float clvm2_textwidth(const char *text, size_t *maxlen, float w, float h, float sw, float sh, int *outcolor, qbool ignore, const dp_font_t *fnt, float maxwidth) { clvm2_call("textwidth", "siffffiiif", text, (int)*maxlen, w, h, sw, sh, outcolor != NULL, (int)ignore, (int)(fnt - dp_fonts.f), maxwidth); return clvm2_quiet ? 5 : rf(); }
#define DrawQ_SetClipArea clvm2_setcliparea
static void clvm2_setcliparea(float x, float y, float w, float h) { clvm2_call("clip", "ffff", x, y, w, h); }
#define FindFont clvm2_findfont
static dp_font_t *clvm2_findfont(const char *title, qbool allocate) { int i = below(5); clvm2_call("findfont", "si", title, (int)allocate); if (i == 4) return NULL; snprintf(dp_fonts.f[i].title, MAX_QPATH, "%s", title); return dp_fonts.f + i; }
#define LoadFont clvm2_loadfont
static void clvm2_loadfont(qbool override, const char *name, dp_font_t *fnt, float scale, float voffset) { clvm2_call("loadfont", "isiff", (int)override, name, (int)(fnt - dp_fonts.f), scale, voffset); }
#define DrawQ_RecalcView clvm2_recalc2d
static void clvm2_recalc2d(void) { clvm2_call("recalc 2d", "iiii", r_refdef.view.x, r_refdef.view.y, r_refdef.view.width, r_refdef.view.height); }
#define Matrix4x4_QuakeToDuke3D clvm2_shear
static void clvm2_shear(const matrix4x4_t *in, matrix4x4_t *out, double max) { clvm2_call("shear", "mf", in, max); *out = *in; out->m[2][0] *= 0.5f; }
#define CL_MeshEntities_Scene_Clear clvm2_sceneclear
static void clvm2_sceneclear(void) { clvm2_call("scene clear", "m", &r_refdef.view.matrix); }
#define CL_MeshEntities_Scene_FinalizeRenderEntity clvm2_scenefinalize
static void clvm2_scenefinalize(void) { clvm2_call("scene finalize", "i", (int)r_refdef.view.ismain); }
#define CL_UpdateViewEntities clvm2_updateview
static void clvm2_updateview(void) { clvm2_call("update view entities", ""); }
#define CL_UpdateEntityShading clvm2_updateshading
static void clvm2_updateshading(void) { clvm2_call("update shading", ""); }
#define R_RenderView clvm2_renderview
static void clvm2_renderview(int fbo, rtexture_t *depth, rtexture_t *color, int x, int y, int w, int h) { clvm2_call("render", "iiiiiiii", fbo, depth != NULL, color != NULL, x, y, w, h, (int)r_refdef.view.ismain); }
#define R_RTLight_Update clvm2_lightupdate
static void clvm2_lightupdate(rtlight_t *light, int isstatic, matrix4x4_t *matrix, vec3_t color, int style, const char *cubemap, int shadow, vec_t corona, vec_t coronasize, vec_t ambient, vec_t diffuse, vec_t specular, int flags)
{
	clvm2_call("light", "iimvisifffffi", (int)(light - r_refdef.scene.templights), isstatic, matrix, color, style, cubemap, shadow, corona, coronasize, ambient, diffuse, specular, flags);
}
#define CL_GetTagMatrix clvm2_tagmatrix
static int clvm2_tagmatrix(prvm_prog_t *prog, matrix4x4_t *out, prvm_edict_t *ent, int tag, prvm_vec_t *shading) { int i; clvm2_call("tag matrix", "iii", NUM(ent), tag, shading != NULL); for (i = 0;i < 16;i++) out->m[0][i] = i; return 0; }
#define V_CalcRefdefUsing clvm2_calcrefdef
static void clvm2_calcrefdef(const matrix4x4_t *m, const vec3_t angles, qbool teleported, qbool ground, qbool jump, float height, qbool dead, const vec3_t velocity)
{
	int i; clvm2_call("calcrefdef", "mviiifivi", m, angles, (int)teleported, (int)ground, (int)jump, height, (int)dead, velocity, cl.intermission);
	for (i = 0;i < 3;i++) { cl.csqc_vieworiginfromengine[i] = tame(); cl.csqc_viewanglesfromengine[i] = tame(); }
}
#define CL_LinkEdict clvm2_linkedict
static void clvm2_linkedict(prvm_edict_t *ed) { prvm_prog_t *prog = CLVM_prog; clvm2_call("link", "iv", NUM(ed), PRVM_clientedictvector(ed, origin)); }
static model_t clvm2_models[12];
#define Mod_ForName clvm2_modforname
static model_t *clvm2_modforname(const char *name, qbool crash, qbool check, const char *parent) { int i = below(9); clvm2_call("model", "siis", name, (int)crash, (int)check, parent); return i == 8 ? NULL : clvm2_models + 4 + i; }
#define CL_UpdateRenderEntity clvm2_updaterender
static void clvm2_updaterender(entity_render_t *r) { clvm2_call("update render", "im", (int)((entity_t *)r - cl.static_entities), &r->matrix); }
#define CL_ClientMovement_PlayerMove_Frame clvm2_playermove
static void clvm2_playermove(cl_clientmovement_state_t *s)
{
	int i;
	clvm2_call("move", "ivvvviif", NUM(s->self), s->origin, s->velocity, s->mins, s->maxs, (int)s->onground, (int)s->crouched, s->waterjumptime);
	clvm2_call("by", "vfffifiii", s->cmd.viewangles, s->cmd.forwardmove, s->cmd.sidemove, s->cmd.upmove, s->cmd.buttons, s->cmd.frametime, (int)s->cmd.jump, (int)s->cmd.crouch, (int)s->cmd.canjump);
	if (clvm2_quiet) return;
	for (i = 0;i < 3;i++) { s->origin[i] = rf(); s->velocity[i] = rf(); }
	s->onground = below(2); s->crouched = below(2); s->cmd.canjump = below(2); s->waterjumptime = tame();
}
#define CL_GenericHitSuperContentsMask clvm2_hitmask
static int clvm2_hitmask(const prvm_edict_t *ed) { return ed ? 77 + NUM(ed) : 0; }
#define Mod_Q1BSP_NativeContentsFromSuperContents clvm2_native
static int clvm2_native(int c) { return ~c; }
static texture_t clvm2_textures[2] = {{"textures/a/b"}, {""}};
static void clvm2_trace(trace_t *out, int mode, const vec3_t start, const vec3_t mins, const vec3_t maxs, const vec3_t end, int type, prvm_edict_t *pass, int hit, int skip, int skipmat, float extend, qbool brushes, qbool players, int *network, qbool csqc, qbool surfaces)
{
	int i;
	clvm2_call("trace", "ivvvviiiiifiiiii", mode, start, mins, maxs, end, type, NUM(pass), hit, skip, skipmat, extend, (int)brushes, (int)players, network != NULL, (int)csqc, (int)surfaces);
	memset(out, 0, sizeof(*out)); if (network) *network = clvm2_quiet ? 0 : below(3) * 5;
	out->fraction = clvm2_quiet ? 0.5 : below(3) ? 1 : below(1000) * 0.001; out->startsolid = !clvm2_quiet && !below(5); out->allsolid = !clvm2_quiet && !below(9); out->inwater = rnd() & 1; out->inopen = rnd() & 1;
	for (i = 0;i < 3;i++) { out->endpos[i] = start[i] + (end[i] - start[i]) * out->fraction; out->plane.normal[i] = unit(); } out->plane.dist = tame();
	out->startsupercontents = clvm2_quiet ? 0 : below(3) ? rnd() & 63 : 33; out->hitsupercontents = (int)rnd() >> 3; out->hitq3surfaceflags = (int)rnd() >> 3;
	out->ent = below(4) ? CLVM_prog->edicts + below(CLVM_prog->num_edicts) : NULL; i = below(4); out->hittexture = i < 2 ? clvm2_textures + i : NULL;
}
#define xrs_cl_trace clvm2_trace
#define CL_TracePoint clvm2_tracepoint
#define CL_TraceLine clvm2_traceline
#define CL_TraceBox clvm2_tracebox
static trace_t clvm2_tracepoint(const vec3_t s, int type, prvm_edict_t *e, int hit, int skip, int skipmat, qbool b, qbool p, int *n, qbool c) { trace_t t; clvm2_trace(&t, 0, s, s, s, s, type, e, hit, skip, skipmat, 0, b, p, n, c, false); return t; }
static trace_t clvm2_traceline(const vec3_t s, const vec3_t end, int type, prvm_edict_t *e, int hit, int skip, int skipmat, float x, qbool b, qbool p, int *n, qbool c, qbool f) { trace_t t; clvm2_trace(&t, 1, s, s, s, end, type, e, hit, skip, skipmat, x, b, p, n, c, f); return t; }
static trace_t clvm2_tracebox(const vec3_t s, const vec3_t mi, const vec3_t ma, const vec3_t end, int type, prvm_edict_t *e, int hit, int skip, int skipmat, float x, qbool b, qbool p, int *n, qbool c) { trace_t t; clvm2_trace(&t, 2, s, mi, ma, end, type, e, hit, skip, skipmat, x, b, p, n, c, false); return t; }
#define R_CompleteLightPoint clvm2_lightpoint
static void clvm2_lightpoint(float *a, float *d, float *dir, const vec3_t p, const int flags, float l, float m) { int i; clvm2_call("lightpoint", "viff", p, flags, l, m); for (i = 0;i < 3;i++) { a[i] = unit(); d[i] = rf(); dir[i] = unit(); } }
#define Sbar_SortFrags clvm2_sortfrags
static void clvm2_sortfrags(void) { clvm2_call("sort frags", ""); }
#define Sbar_GetSortedPlayerIndex clvm2_sorted
static int clvm2_sorted(int i) { clvm2_call("sorted", "i", i); return i < 8 ? 7 - i : -1; }
#define CL_VM_GetEntitySoundOrigin clvm2_soundorigin
static qbool clvm2_soundorigin(int e, vec3_t out) { clvm2_call("sound origin", "i", e); VectorSet(out, e, 2, 3); return true; }
#define S_FindName clvm2_findname
static sfx_t *clvm2_findname(const char *name) { clvm2_call("find sound", "s", name); return (sfx_t *)(size_t)(16 + clvm2_hash(name) % 1000); }
#define S_StartSound clvm2_startsound
static int clvm2_startsound(int e, int c, sfx_t *s, vec3_t o, float v, float a) { clvm2_call("sound", "iiivff", e, c, PIC(s), o, v, a); return 0; }
#define S_StartSound_StartPosition_Flags clvm2_startsoundat
static int clvm2_startsoundat(int e, int c, sfx_t *s, vec3_t o, float v, float a, float at, int flags, float speed) { clvm2_call("sound at", "iiivfffif", e, c, PIC(s), o, v, a, at, flags, speed); return 0; }
#define CL_FindNonSolidLocation clvm2_nonsolid
static void clvm2_nonsolid(const vec3_t in, vec3_t out, vec_t radius) { int i; clvm2_call("nonsolid", "vf", in, radius); for (i = 0;i < 3;i++) out[i] = in[i] + i * 0.5f; }
#define CL_ParticleEffect clvm2_effect
static void clvm2_effect(int e, float n, const vec3_t a, const vec3_t b, const vec3_t c, const vec3_t d, struct entity_s *ent, int color) { clvm2_call("effect", "ifvvvvii", e, n, a, b, c, d, ent != NULL, color); }
#define CL_ParticleTrail clvm2_trail
static void clvm2_trail(int e, float n, const vec3_t a, const vec3_t b, const vec3_t c, const vec3_t d, struct entity_s *ent, int color, qbool light, qbool parts, float *t0, float *t1, float fade) { clvm2_call("trail", "ifvvvviiii44f", e, n, a, b, c, d, ent != NULL, color, (int)light, (int)parts, t0, t1, fade); }
#define CL_ParticleBox clvm2_particlebox
static void clvm2_particlebox(int e, float n, const vec3_t a, const vec3_t b, const vec3_t c, const vec3_t d, struct entity_s *ent, int color, qbool light, qbool parts, float *t0, float *t1, float fade) { clvm2_call("box", "ifvvvviiii44f", e, n, a, b, c, d, ent != NULL, color, (int)light, (int)parts, t0, t1, fade); }
#define CL_ParticleExplosion clvm2_explosion
static void clvm2_explosion(const vec3_t o) { clvm2_call("explosion", "v", o); }
#define CL_ParticleExplosion2 clvm2_explosion2
static void clvm2_explosion2(const vec3_t o, int s, int l) { clvm2_call("explosion2", "vii", o, s, l); }
#define CL_AllocLightFlash clvm2_lightflash
static void clvm2_lightflash(entity_render_t *ent, matrix4x4_t *m, float radius, float r, float g, float b, float decay, float life, char *cube, int style, int shadow, vec_t c, vec_t cs, vec_t a, vec_t d, vec_t s, int flags) { clvm2_call("flash", "imffffffsiifffffi", ent != NULL, m, radius, r, g, b, decay, life, cube, style, shadow, c, cs, a, d, s, flags); }
#define CL_NewBeam clvm2_newbeam
static void clvm2_newbeam(int e, vec3_t a, vec3_t b, model_t *m, int lightning) { clvm2_call("beam", "ivvii", e, a, b, (int)(m - clvm2_models), lightning); }
#define CL_NewParticle clvm2_newparticle
static particle_t clvm2_particle[2];
static particle_t *clvm2_newparticle(const vec3_t o, unsigned short type, int c1, int c2, int tex, float size, float inc, float alpha, float fade, float gravity, float bounce, float x, float y, float z, float vx, float vy, float vz, float air, float liquid, float oj, float vj, qbool quality, float life, float stretch, pblend_t blend, porientation_t orient, int s1, int s2, int stex, float salpha, float ssize, float angle, float spin, float *tint)
{
	clvm2_call("particle", "viiiiffffffffffffffffiffiiiiifffff", o, type, c1, c2, tex, size, inc, alpha, fade, gravity, bounce, x, y, z, vx, vy, vz, air, liquid, oj, vj, (int)quality, life, stretch, (int)blend, (int)orient, s1, s2, stex, salpha, ssize, angle, spin, tint ? 1.0 : 0.0);
	return clvm2_quiet || below(6) ? clvm2_particle + SIDE : NULL;
}

"##;

/// (the C, what the reference has instead): each of these uses memory that isn't there, or stops the engine
const FIXES: &[(&str, usize, &str)] = &[
    // lightstyle with a negative number
    ("\tif (i >= cl.max_lightstyle)\n", 1, "\tif (i < 0 || i >= cl.max_lightstyle)\n"),
    // te_explosion2 with no colors (divides by 0), and with some that aren't in the palette
    ("palette_rgb[(rand()%colorLength) + colorStart]", 1, "palette_rgb[(unsigned char)((unsigned)(colorLength == 0 || colorLength == -1 ? rand() * 0 : rand()%colorLength) + (unsigned)colorStart)]"),
    // droptofloor without a map
    ("\tif (cl.worldmodel->brush.isq3bsp)\n", 1, "\tif (!cl.worldmodel) return;\n\tif (cl.worldmodel->brush.isq3bsp)\n"),
    // on something that only the server has: the number of a null pointer
    ("groundentity) = PRVM_EDICT_TO_PROG(trace.ent);", 2, "groundentity) = trace.ent ? PRVM_EDICT_TO_PROG(trace.ent) : 0;"),
    // getplayerkeyvalue before there are players
    ("\tif(i < 0 || i >= cl.maxclients)\n", 1, "\tif(i < 0 || i >= cl.maxclients || !cl.scores)\n"),
    // ReadPicture with something that isn't a JPEG: Mem_Free(NULL) stops the engine
    ("\t\t\tDraw_NewPic(name,", 1, "\t\t\tif (data) Draw_NewPic(name,"),
    ("\t\t\tMem_Free(data);\n", 1, "\t\t\tif (data) Mem_Free(data);\n"),
];

/// the parts of clvm_cmds.c that start with this line
fn blocks(src: &str, start: &str) -> String {
    let (mut out, mut depth, mut inside) = (String::new(), 0, false);
    for line in src.split_inclusive('\n') {
        if line.starts_with("#if") {
            if !inside && depth == 0 && line.trim_end() == start {
                inside = true;
                continue;
            }
            depth += 1;
        }
        if line.starts_with("#endif") {
            if inside && depth == 0 {
                inside = false;
                continue;
            }
            depth -= 1;
        }
        if inside {
            out += line;
        }
    }
    out
}

/// the functions that `src` defines: name and head
fn defined(src: &str) -> std::collections::BTreeMap<String, String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut names = std::collections::BTreeMap::new();
    for w in lines.windows(2) {
        if w[1].starts_with('{') && w[0].contains('(') && w[0].starts_with(|c: char| c.is_ascii_alphabetic()) {
            let head = w[0].split('(').next().unwrap().trim_end();
            names.insert(head.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap().to_string(), w[0].to_string());
        }
    }
    names
}
fn static_head(head: &str) -> String {
    if head.starts_with("static ") { head.into() } else { format!("static {head}") }
}

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    println!("cargo:rerun-if-changed=difftest/clvm2_driver.c");
    let headers = [read("xrs_vmdraw.h"), read("xrs_clvm2.h")];
    let (matrixlib, mathlib, common, msg, prvm, edict, collision, cmds) =
        (read("matrixlib.c"), read("mathlib.c"), read("common.c"), read("com_msg.c"), read("prvm_cmds.c"), read("prvm_edict.c"), read("cl_collision.c"), read("clvm_cmds.c"));

    // what the C uses: the original, as functions of other names
    let mut shared = span(&matrixlib, "const matrix4x4_t identitymatrix =", "};\n").replacen("const", "static const", 1);
    for f in ["Copy (", "CreateIdentity (", "Concat (", "Transform (", "CreateFromQuakeEntity(", "FromVectors(", "CreateTranslate (", "ConcatScale (", "CreateScale (", "Scale ("] {
        shared += &function(&matrixlib, &format!("void Matrix4x4_{f}"));
    }
    shared += &function(&matrixlib, "int Matrix4x4_Invert_Full (");
    shared += &function(&mathlib, "void AngleVectors (");
    for f in [
        "int MSG_ReadLittleShort(", "int MSG_ReadLittleLong (", "float MSG_ReadLittleFloat (", "size_t MSG_ReadString_len (", "size_t MSG_ReadBytes (", "float MSG_ReadCoord13i (", "float MSG_ReadCoord16i (", "float MSG_ReadCoord32f (", "float MSG_ReadCoord (",
        "float MSG_ReadAngle8i (", "float MSG_ReadAngle16i (", "float MSG_ReadAngle32f (", "float MSG_ReadAngle (",
    ] {
        shared += &function(if msg.contains(f) { &msg } else { &common }, f);
    }
    shared += &function(&edict, "const char *PRVM_GetString(");
    shared += "static int PRVM_SetEngineString(prvm_prog_t *prog, const char *s)\n{\n\tint i;\n\tif (s >= (char *)prog->tempstringsbuf.data && s < (char *)prog->tempstringsbuf.data + prog->tempstringsbuf.maxsize)\n\t\treturn prog->stringssize + (s - (char *)prog->tempstringsbuf.data);\n\ti = PRVM_KNOWNSTRINGBASE + (int)clvm2_hash(s) % 1000;\n\tclvm2_call(\"enginestring\", \"s\", s);\n\treturn i;\n}\n";
    shared += &function(&edict, "int PRVM_SetTempString(");
    shared += &function(&prvm, "void VM_CheckEmptyString(");
    shared += &function(&prvm, "void VM_SetTraceGlobals(");
    shared += &function(&collision, "model_t *CL_GetModelByIndex(");

    // in the engine these are in other files: the C can't have them inline here either (that would be another program to
    // measure)
    let apart = |src: &str| -> String {
        let lines: Vec<&str> = src.lines().collect();
        lines.iter().enumerate().map(|(i, l)| {
            let function = l.starts_with(|c: char| c.is_ascii_alphabetic()) && l.contains('(') && !l.starts_with("typedef") && (l.contains(") {") || l.contains("){") || lines.get(i + 1).is_some_and(|n| n.starts_with('{')));
            if function { format!("__attribute__((noipa)) {l}\n") } else { format!("{l}\n") }
        }).collect()
    };
    let (tools, standins) = HEAD.split_once("// ---- stand-ins ----\n").unwrap();
    let mut c = tools.to_string() + &apart(standins);
    let functions = defined(&shared);
    for n in functions.keys() {
        c += &format!("#undef {n}\n#define {n} clvm2_{n}\n");
    }
    c += "#define identitymatrix clvm2_identitymatrix\n";
    // the engine's names, but variables of this file
    let cvars = [
        "vid_conwidth", "vid_conheight", "csqc_lowres", "r_drawworld", "v_flipped", "v_yshearing", "cl_viewmodel_scale", "r_fullbright", "collision_extendtracelinelength", "collision_extendtraceboxlength", "collision_extendmovelength", "sv_stepheight",
        "sv_gameplayfix_swiminbmodels", "cl_sound_ric_gunshot", "cl_readpicture_force", "developer_insane", "prvm_stringdebug",
    ];
    for v in cvars {
        c += &format!("#define {v} clvm2_{v}\nstatic cvar_t {v};\n");
    }
    for head in functions.values() {
        c += &format!("{};\n", static_head(head));
    }
    c += &apart(&shared);

    for line in cmds.lines().filter(|l| ["#define PRECACHE_PIC_", "#define PMF_", "#define REFDEFFLAG_"].iter().any(|d| l.starts_with(d))) {
        c += &format!("{line}\n");
    }

    // the C
    let mut body = blocks(&cmds, "#ifndef XRS_CLVM2_H");
    body += "static void CSQC_R_RecalcView (void)\n{\n";
    let recalc = function(&cmds, "void CSQC_R_RecalcView (");
    body += recalc.split_once("#else\n").unwrap().1.split_once("#endif").unwrap().0.replace("\textern matrix4x4_t viewmodelmatrix_nobob;\n", "").replace("\textern matrix4x4_t viewmodelmatrix_withbob;\n", "").as_str();
    body += "}\n";
    for (from, times, to) in FIXES {
        assert_eq!(body.matches(from).count(), *times, "{from}");
        body = body.replace(from, to);
    }
    let functions = defined(&body);
    let helpers = ["VM_InitParticleSpawner", "VM_ResetParticleTheme", "VM_CL_ParticleThemeToGlobals", "VM_CL_ParticleThemeFromGlobals"];
    let builtins: Vec<_> = functions.keys().filter(|n| n.starts_with("VM_") && !helpers.contains(&n.as_str())).collect();
    for (n, head) in &functions {
        // (themes have a type that isn't there yet)
        c += &format!("#undef {n}\n#define {n} C_{n}\n");
        if !head.contains("vmparticle") {
            c += &format!("{};\n", static_head(head));
        }
    }
    c += &body;
    c += &format!("static const prvm_builtin_t clvm2_C_table[] = {{{}}};\n", builtins.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", "));
    c += "static void clvm2_C_recalcview(void) { CSQC_R_RecalcView(); }\n";
    for n in functions.keys() {
        c += &format!("#undef {n}\n");
    }

    // and what the engine has for the Rust: its names for the builtins, its table
    let exports = headers.iter().map(|h| h.matches("#define VM_").count()).sum::<usize>();
    assert_eq!(exports, builtins.len(), "builtins in the headers, and in the C");
    c += "#undef SIDE\n#define SIDE 1\n#include \"xrs_vmdraw.h\"\n#include \"xrs_clvm2.h\"\n";
    for line in blocks(&cmds[cmds.find("#ifdef XRS_CLVM2_H\n// xonotic-rs: what").unwrap()..], "#ifdef XRS_CLVM2_H").split_inclusive('\n') {
        if !line.starts_with("extern") && !line.starts_with("void xrs_cl_trace") {
            c += line;
        }
    }
    c += &format!("static const prvm_builtin_t clvm2_R_table[] = {{{}}};\n", builtins.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", "));
    c += "#undef SIDE\n#define SIDE clvm2_side\nstatic const char *const clvm2_names[] = {";
    for n in &builtins {
        c += &format!("\"{}\", ", n);
    }
    c += "};\n";
    c += include_str!("clvm2_driver.c");
    compile_engine_c(engine, out, "xrs_c_clvm2", &c);
}
