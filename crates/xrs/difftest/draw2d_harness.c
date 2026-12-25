// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
// The engine around gl_draw.c and sbar.c for tests/draw2d_diff.rs (see difftest/draw2d.rs, which puts the engine's code
// at the marker below). Compiled once for the original C and once for the port, each with its own state.
#include "quakedef.h"
#include "image.h"
#include "wad.h"
#include "cl_video.h"
#include "ft2.h"
#include "ft2_fontdefs.h"
#include "cl_collision.h"
#include "csprogs.h"
#include <time.h>
#undef snprintf
#undef vsnprintf
#undef sprintf

// ---- log and random numbers
static char logtext[1 << 22];
static int loglen;
static qbool quiet = true; // text_diff uses some of this too
static void out(const char *f, ...)
{
	va_list a;
	if (quiet)
		return;
	va_start(a, f);
	loglen += vsnprintf(logtext + loglen, sizeof(logtext) - loglen, f, a);
	va_end(a);
	if (loglen > (int)sizeof(logtext) - 70000)
		abort();
}
static unsigned bits(float f) { unsigned u; memcpy(&u, &f, 4); return u; }
const char *dump_log(int *len) { *len = loglen; return logtext; }

/// into a zeroed array (string.h's functions for this are forbidden in the engine)
static void setname(char *to, const char *from) { memcpy(to, from, strlen(from) + 1); }

static unsigned long long rngstate;
static unsigned rnd(void)
{
	rngstate = rngstate * 6364136223846793005ull + 1442695040888963407ull;
	return rngstate >> 33;
}
static int n(int max) { return rnd() % max; }
static float f(float min, float max) { return min + (max - min) * (rnd() / 2147483648.0f); }
static int chance(int one_in) { return n(one_in) == 0; }

// ---- console, memory, files
void Con_Printf(const char *fmt, ...) { char b[9000]; va_list a; va_start(a, fmt); vsnprintf(b, sizeof(b), fmt, a); va_end(a); out("print %s", b); }
void Con_DPrintf(const char *fmt, ...) { char b[9000]; va_list a; if (quiet) return; va_start(a, fmt); vsnprintf(b, sizeof(b), fmt, a); va_end(a); out("dprint %s", b); }
void Sys_Print(const char *text, size_t textlen) { }
size_t dp__strlcpy(char *dst, const char *src, size_t dsize, const char *func, unsigned line)
{
	char *p = (char *)memccpy(dst, src, '\0', dsize);
	if (p)
		return (p - 1) - dst;
	dst[dsize - 1] = '\0';
	// the C's functions are renamed for the test
	out("truncated %s %s\n", !strncmp(func, "draw2d_", 7) ? func + 9 : func, dst);
	return dsize - 1;
}
mempool_t *tempmempool;
char com_token[MAX_INPUTLINE];
unsigned com_token_len;
void *_Mem_Alloc(mempool_t *pool, void *data, size_t size, size_t alignment, const char *filename, int fileline)
{
	size_t *p = (size_t *)calloc(1, size + 16);
	p[0] = size;
	if (data)
	{
		size_t *q = (size_t *)data - 2;
		memcpy(p + 2, data, q[0] < size ? q[0] : size);
		free(q);
	}
	return p + 2;
}
static union { ft2_font_t font; char bytes[4096]; } ft2dummy;
void _Mem_Free(void *data, const char *filename, int fileline) { if (data && data != (void *)&ft2dummy) free((size_t *)data - 2); }
unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet_, fs_offset_t *filesizepointer)
{
	static const char *const words[] = {"extraspacing", "scale", "bogus", "// comment\n", "\"", "\"\"", "x", "1e3", "-.5", "+2", "/* c */", "\"0.25\""};
	char *text;
	int i, len = 0, count;
	out("load %s\n", path);
	if (chance(3))
		return NULL;
	text = (char *)_Mem_Alloc(NULL, NULL, 20000, 16, "", 0);
	count = chance(4) ? n(256) : 256 + n(40);
	for (i = 0; i < count; i++)
		if (chance(30))
			len += sprintf(text + len, "%s%s", words[n(12)], chance(5) ? "\n" : " ");
		else
			len += sprintf(text + len, "%.*f%s", n(5), f(-0.1f, 1.2f), chance(16) ? "\r\n" : " ");
	*filesizepointer = len;
	return (unsigned char *)text;
}

// ---- textures: a frame has a base if its name and the time allow
static rtexture_t bases[16];
static skinframe_t frames[8192];
static int numframes;
static unsigned hashname(const char *s) { unsigned h = 5381; while (*s) h = h * 33 + (unsigned char)*s++; return h >> 3; }
static rtexture_t *baseof(const char *name) { return &bases[hashname(name) & 15]; }
static int frameindex(const skinframe_t *s) { return s ? (int)(s - frames) : -1; }
void R_SkinFrame_MarkUsed(skinframe_t *s) { if (s) s->loadsequence++; }
void R_SkinFrame_PurgeSkinFrame(skinframe_t *s) { out("purge %i\n", frameindex(s)); if (s) s->base = NULL; }
skinframe_t *R_SkinFrame_LoadExternal_SkinFrame(skinframe_t *s, const char *name, int texflags, qbool complain, qbool fallback)
{
	out("reload %i %s %x %i %i\n", frameindex(s), name, texflags, complain, fallback);
	s->base = !fallback && hashname(name) % 5 == 0 ? NULL : baseof(name);
	return s;
}
skinframe_t *R_SkinFrame_LoadExternal(const char *name, int texflags, qbool complain, qbool fallback)
{
	skinframe_t *s;
	out("loadexternal %s %x %i %i\n", name, texflags, complain, fallback);
	if (!fallback && hashname(name) % 5 == 0)
		return NULL;
	s = &frames[numframes++ & 8191];
	s->base = fallback && hashname(name) % 7 == 0 ? NULL : baseof(name);
	return s;
}
skinframe_t *R_SkinFrame_LoadInternalBGRA(const char *name, int texflags, const unsigned char *skindata, int width, int height, int comparewidth, int compareheight, int comparecrc, qbool sRGB)
{
	skinframe_t *s = &frames[numframes++ & 8191];
	out("loadinternal %s %x %i %i %i %i %i %i %i\n", name, texflags, skindata != NULL, width, height, comparewidth, compareheight, comparecrc, sRGB);
	s->base = baseof(name);
	return s;
}
void R_UpdateTexture(rtexture_t *rt, const unsigned char *data, int x, int y, int z, int width, int height, int depth, int combine)
{
	out("update %i %i %i %i %i %i %i %i %i\n", (int)(rt - bases), data != NULL, x, y, z, width, height, depth, combine);
}
int R_TextureWidth(rtexture_t *rt) { return 8 << (rt - bases) % 5; }
int R_TextureHeight(rtexture_t *rt) { return 200 >> (rt - bases) % 3; }
qbool Image_GetStockPicSize(const char *name, int *w, int *h) { if (hashname(name) % 3) return false; *w = 33; return true; }
void R_Mod_DrawSky(struct entity_render_s *ent) { }
void R_Mod_DrawAddWaterPlanes(struct entity_render_s *ent) { }
qbool Mod_LoadTextureFromQ3Shader(mempool_t *mempool, const char *modelname, texture_t *texture, const char *name, qbool warnmissing, qbool fallback, int defaulttexflags, int defaultmaterialflags)
{
	size_t len = strlen(name);
	out("shader %s\n", name);
	memset(texture, 0, sizeof(*texture));
	memcpy(texture->name, name, len < sizeof(texture->name) ? len : sizeof(texture->name) - 1);
	texture->basematerialflags = texture->currentmaterialflags = defaultmaterialflags;
	return true;
}

// ---- fonts
int con_linewidth;
cvar_t developer_font;
static ft2_font_map_t *fontmaps[MAX_FONT_SIZES];
void Font_UnloadFont(ft2_font_t *font) { out("unloadfont\n"); }
ft2_font_map_t *Font_MapForIndex(ft2_font_t *font, int index) { return fontmaps[index]; }
qbool Font_LoadFont(const char *name, dp_font_t *font)
{
	int i;
	out("font %s face %i sizes", name, font->req_face);
	for (i = 0; i < MAX_FONT_SIZES; i++)
		out(" %x", bits(font->req_sizes[i]));
	for (i = 0; i < MAX_FONT_FALLBACKS; i++)
		out(" [%s]:%i", font->fallbacks[i], font->fallback_faces[i]);
	out(" scale %x voffset %x\n", bits(font->settings.scale), bits(font->settings.voffset));
	if (chance(2))
		return false;
	font->ft2 = &ft2dummy.font;
	return true;
}
void font_start(void) { out("font_start\n"); }
void font_shutdown(void) { int i; out("font_shutdown\n"); for (i = 0; i < dp_fonts.maxsize; i++) dp_fonts.f[i].ft2 = NULL; }
void font_newmap(void) { out("font_newmap\n"); }
rtexturepool_t *R_AllocTexturePool(void) { return (rtexturepool_t *)&ft2dummy; }
void R_FreeTexturePool(rtexturepool_t **pool) { out("free pool %i\n", *pool != NULL); *pool = NULL; }
void Cvar_RegisterVariable(cvar_t *variable) { }
void Cmd_AddCommand(unsigned flags, const char *cmd_name, xcommand_t function, const char *description) { }
void R_RegisterModule(const char *name, void (*start)(void), void (*shutdown)(void), void (*newmap)(void), void (*devicelost)(void), void (*devicerestored)(void)) { }
mempool_t *_Mem_AllocPool(const char *name, unsigned flags, mempool_t *parent, const char *filename, int fileline) { return NULL; }

// ---- state
model_t cl_meshentitymodels[NUM_MESHENTITIES];
model_t *mesh(void) { return CL_Mesh_UI(); }
viddef_t vid;
client_state_t cl;
client_static_t cls;
server_t sv;
host_static_t host;
gamemode_t gamemode;
r_refdef_t r_refdef;
cvar_t vid_conwidth, vid_conheight, teamplay, gl_texturecompression_2d, gl_texturecompression, r_nearest_2d, r_nearest_conchars, r_textshadow, r_textcontrast, r_textbrightness;
cvar_t r_font_postprocess_blur, r_font_postprocess_outline, r_font_postprocess_shadow_x, r_font_postprocess_shadow_y, r_font_postprocess_shadow_z, r_font_hinting, r_font_antialias, r_font_always_reload;
cvar_t collision_extendmovelength, v_kicktime, crosshair, crosshair_size, r_letterbox, cl_prydoncursor;
prvm_prog_t prvm_prog_list[PRVM_PROG_MAX];
float v_dmg_time, v_dmg_roll, v_dmg_pitch;
unsigned char palette_rgb_pantsscoreboard[16][3], palette_rgb_shirtscoreboard[16][3];
static scoreboard_t scores[MAX_SCOREBOARD];

//@HUDMOCKS
static int picindex(const cachepic_t *pic);
static void log_pic(float x, float y, cachepic_t *pic, float w, float h, float r, float g, float b, float a, int flags) { out("pic %i %x %x %x %x %x %x %x %x %i force %i\n", picindex(pic), bits(x), bits(y), bits(w), bits(h), bits(r), bits(g), bits(b), bits(a), flags, r_draw2d_force); }
static void log_fill(float x, float y, float w, float h, float r, float g, float b, float a, int flags) { out("fill %x %x %x %x %x %x %x %x %i force %i\n", bits(x), bits(y), bits(w), bits(h), bits(r), bits(g), bits(b), bits(a), flags, r_draw2d_force); }
static void log_superpic(float x, float y, cachepic_t *pic, float width, float height, float s1, float t1, float r1, float g1, float b1, float a1, float s2, float t2, float r2, float g2, float b2, float a2, float s3, float t3, float r3, float g3, float b3, float a3, float s4, float t4, float r4, float g4, float b4, float a4, int flags)
{
	const float v[] = {x, y, width, height, s1, t1, r1, g1, b1, a1, s2, t2, r2, g2, b2, a2, s3, t3, r3, g3, b3, a3, s4, t4, r4, g4, b4, a4};
	int i;
	out("superpic %i %i", picindex(pic), flags);
	for (i = 0; i < (int)(sizeof(v) / sizeof(v[0])); i++)
		out(" %x", bits(v[i]));
	out("\n");
}
static float log_string(float x, float y, const char *text, size_t maxlen, float w, float h, float r, float g, float b, float a, int flags, int *outcolor, qbool ignorecolors, const dp_font_t *font)
{
	out("string %x %x \"%s\" %i %x %x %x %x %x %x %i %i %i font %i force %i\n", bits(x), bits(y), text, (int)maxlen, bits(w), bits(h), bits(r), bits(g), bits(b), bits(a), flags, outcolor != NULL, ignorecolors, (int)(font - dp_fonts.f), r_draw2d_force);
	return x;
}
static float log_textwidth(const char *text, size_t maxlen, float w, float h, qbool ignorecolors, const dp_font_t *font)
{
	out("width \"%s\" %i %x %x %i font %i\n", text, (int)maxlen, bits(w), bits(h), ignorecolors, (int)(font - dp_fonts.f));
	return strlen(text) * 7.3f;
}
static cachepic_t *log_cachepic(const char *name) { out("cachepic %s\n", name); return NULL; }
static qbool log_isloaded(cachepic_t *pic) { return pic && pic->width > 12; }
static time_t now;
static time_t log_time(time_t *t) { if (t) *t = now; return now; }
size_t Sys_TimeString(char buf[], size_t bufsize, const char *format) { return dp__strlcpy(buf, format, bufsize, "Sys_TimeString", 0); }
void Matrix4x4_OriginFromMatrix(const matrix4x4_t *in, float *o) { VectorClear(o); }
void Matrix4x4_Transform(const matrix4x4_t *in, const float v[3], float o[3]) { VectorCopy(v, o); }
static texture_t hittexture;
static trace_t randomtrace(void)
{
	trace_t t;
	memset(&t, 0, sizeof(t));
	t.fraction = f(0, 1);
	if (chance(2))
		t.hittexture = &hittexture;
	return t;
}
trace_t SV_TraceLine(const vec3_t start, const vec3_t end, int type, prvm_edict_t *passedict, int a, int b, int c, float extend) { return randomtrace(); }
trace_t CL_TraceLine(const vec3_t start, const vec3_t end, int type, prvm_edict_t *passedict, int a, int b, int c, float extend, qbool d, qbool e, int *hit, qbool g, qbool h) { *hit = n(4) - 1; return randomtrace(); }
void MSG_WriteByte(sizebuf_t *sb, int c) { out("byte %i\n", c); }
void MSG_WriteString(sizebuf_t *sb, const char *s) { out("writestring %s\n", s); }
//@HUDMOCKS_END

//@ENGINE
// ---- pictures, fonts and shapes
static int picindex(const cachepic_t *pic) { return pic ? (int)(pic - cachepics) : -1; }

static void setint(cvar_t *c, int i) { c->integer = i; c->value = i; }
static void setfloat(cvar_t *c, float v) { c->value = v; c->integer = (int)v; }

/// a picture's name: some often, some long, some that share their first 127 or 63 characters
static const char *picname(void)
{
	static char s[400];
	static const char *const common[] = {"white", "gfx/hud/luma/health", "gfx/hud/luma/armor", "gfx/conchars", "", "a", "gfx/num_1", "gfx/num_2"};
	int i, len;
	switch (n(8))
	{
	case 0: case 1: case 2:
		return common[n(8)];
	case 3:
		len = 120 + n(16);
		for (i = 0; i < len; i++)
			s[i] = 'a' + i % 7;
		s[len] = 0;
		return s;
	case 4:
		len = 58 + n(12);
		for (i = 0; i < len; i++)
			s[i] = 'k' + i % 3;
		s[len] = 0;
		return s;
	default:
		sprintf(s, "gfx/hud/%s/%i%s", chance(2) ? "luma" : "\xc3\xa9", n(400), chance(3) ? "_bg" : "");
		return s;
	}
}

static const char *fontfiles(void)
{
	static char s[2000];
	int i, k, len = 0, count = n(6);
	for (i = 0; i <= count; i++)
	{
		if (i)
			s[len++] = ',';
		if (chance(12))
			for (k = 124 + n(8); k > 0; k--)
				s[len++] = 'f';
		else if (!chance(10))
			len += sprintf(s + len, "gfx/font%i", n(6));
		if (chance(3))
			len += sprintf(s + len, ":%s", (const char *[]){"1", "2", "", "-3", "x", "99999999999"}[n(6)]);
	}
	s[len] = 0;
	return s;
}

static void dumpfont(const dp_font_t *font)
{
	int i, k;
	unsigned h = 0;
	for (i = 0; i < 256; i++)
		h = h * 31 + bits(font->width_of[i]);
	if (font->ft2)
		for (k = 0; k < MAX_FONT_SIZES; k++)
			for (i = 0; i < 256; i++)
				h = h * 31 + bits(font->width_of_ft2[k][i]);
	out("font %s %s pic %i ft2 %i widths %x max %x scale %x voffset %x token %s %u\n", font->title, font->texpath, picindex(font->pic), font->ft2 != NULL, h, bits(font->maxwidth), bits(font->settings.scale), bits(font->settings.voffset), com_token, com_token_len);
	out("face %i outline %x blur %x shadow %x %x %x hinting %i %i cmdline %s rewrap %i generation %u\n", font->req_face, bits(font->settings.outline), bits(font->settings.blur), bits(font->settings.shadowx), bits(font->settings.shadowy), bits(font->settings.shadowz), font->settings.hinting, font->settings.antialias, font->cmdline, con_linewidth, xrs_font_generation);
}

static void loadfont(void)
{
	static const char *const args[] = {"scale", "voffset", "8", "12", "16", "8", "0", "-1", "1000", "999", "x", "1e-4", "0.0011", "nan", "inf"};
	static char numbers[80][16];
	static char cmdline[8];
	cmd_state_t cmd;
	int i;
	memset(&cmd, 0, sizeof(cmd));
	cmd.null_string = "";
	sprintf(cmdline, "%i", n(chance(2) ? 3 : 1000));
	setint(&r_font_always_reload, chance(4));
	setint(&r_nearest_conchars, chance(3));
	setint(&r_font_antialias, n(3));
	setint(&r_font_hinting, n(4));
	setfloat(&r_font_postprocess_blur, n(5) * 0.3f);
	setfloat(&r_font_postprocess_outline, n(5) * 0.7f);
	setfloat(&r_font_postprocess_shadow_x, n(5) * 0.2f);
	setfloat(&r_font_postprocess_shadow_y, n(5) * 0.1f);
	setfloat(&r_font_postprocess_shadow_z, n(5) * 0.4f);
	setint(&developer_font, chance(2));
	cmd.cmdline = cmdline;
	cmd.argv[0] = "loadfont";
	cmd.argv[1] = (const char *[]){"default", "console", "user1", "x"}[n(4)];
	cmd.argv[2] = fontfiles();
	cmd.argc = 1 + n(chance(4) ? 60 : 9);
	for (i = 3; i < cmd.argc; i++)
	{
		cmd.argv[i] = args[n(15)];
		if (chance(2))
		{
			sprintf(numbers[i], "%.2f", f(1, 40));
			cmd.argv[i] = numbers[i];
		}
	}
	LoadFont_f(&cmd);
	for (i = 0; i < dp_fonts.maxsize; i++)
		if (dp_fonts.f[i].title[0])
			dumpfont(&dp_fonts.f[i]);
}

static void reset(void)
{
	int i;
	numcachepics = 0;
	memset(cachepichash, 0, sizeof(cachepichash));
	if (dp_fonts.f)
		return;
	GL_Draw_Init();
	for (i = 0; i < 3; i++)
	{
		fontmaps[i] = (ft2_font_map_t *)calloc(1, sizeof(ft2_font_map_t));
		fontmaps[i]->size = 8 + 5 * i;
	}
	drawtexturepool = (rtexturepool_t *)&ft2dummy;
}

static void dumppics(void)
{
	int i;
	for (i = 0; i < CACHEPICHASHSIZE; i++)
		if (cachepichash[i])
			out("hash %i: %i\n", i, picindex(cachepichash[i]));
	for (i = 0; i < numcachepics; i++)
	{
		const cachepic_t *p = &cachepics[i];
		out("%i %s %i %i %i %x %i %x next %i frame %i %i %u\n", i, p->name, p->width, p->height, p->autoload, p->texflags, p->lastusedframe, p->flags, picindex(p->chain), frameindex(p->skinframe), p->skinframe && p->skinframe->base, p->skinframe ? p->skinframe->loadsequence : 0);
	}
}

static float pos(void) { static const float odd[] = {0, -0.0f, 1e9f, -1e12f, INFINITY, NAN, 12, 24}; return chance(12) ? odd[n(8)] : chance(2) ? n(80) * 8 : f(-50, 1000); }
static float color(void) { return chance(3) ? f(0, 1) : chance(2); }
static float coord(void) { return chance(3) ? f(-1, 2) : chance(2); }

/// `ops` random calls; the log has all they did to pictures and textures, mesh() what they drew
void run_pics(unsigned long long seed, int ops)
{
	int i;
	cachepic_t *pic = NULL;
	rngstate = seed;
	loglen = 0;
	quiet = false;
	reset();
	Mod_Mesh_Reset(mesh());
	if (seed % 8 == 0)
		mesh()->num_textures = 0; // names of 64 and more add one with every draw
	for (i = 0; i < ops; i++)
	{
		int op = n(24), flags = chance(20) ? n(1 << 10) : n(5);
		if (chance(60))
		{
			setint(&r_nearest_2d, chance(4));
			setint(&gl_texturecompression, chance(2));
			setint(&gl_texturecompression_2d, chance(2));
			vid.mode.width = 640 + n(2000);
			vid.mode.height = 480 + n(1000);
			setfloat(&vid_conwidth, chance(2) ? 800 : f(320, 2000));
			setfloat(&vid_conheight, chance(2) ? 600 : f(200, 1200));
		}
		if (chance(200))
			reset();
		if (chance(400))
			Mod_Mesh_Reset(mesh());
		if (chance(30))
		{
			host.realtime += 0.04;
			Draw_Frame();
		}
		if (chance(5))
			pic = NULL;
		switch (op)
		{
		case 0: case 1: case 2: case 3: case 4: case 5:
			pic = Draw_CachePic_Flags(picname(), chance(4) ? n(512) : chance(2) ? CACHEPICFLAG_NOTPERSISTENT : 0);
			out("%i\n", picindex(pic));
			break;
		case 6: case 7:
			pic = Draw_NewPic(picname(), 8 << n(2), 16, chance(3) ? NULL : (unsigned char *)com_token, TEXTYPE_BGRA, rnd() & 0xff);
			out("%i\n", picindex(pic));
			break;
		case 8:
			Draw_FreePic(picname());
			break;
		case 9:
			if (chance(4))
				loadfont();
			break;
		case 10: case 11: case 12:
			DrawQ_Pic(pos(), pos(), pic, chance(2) ? 0 : pos(), chance(2) ? 0 : pos(), color(), color(), color(), color(), flags);
			break;
		case 13: case 14:
			DrawQ_Fill(pos(), pos(), pos(), pos(), color(), color(), color(), color(), flags);
			break;
		case 15:
			DrawQ_RotPic(pos(), pos(), pic, chance(2) ? 0 : pos(), chance(2) ? 0 : pos(), pos(), pos(), f(-720, 720), color(), color(), color(), color(), flags);
			break;
		case 16: case 17:
			DrawQ_SuperPic(pos(), pos(), pic, chance(2) ? 0 : pos(), chance(2) ? 0 : pos(), coord(), coord(), color(), color(), color(), color(), coord(), coord(), color(), color(), color(), color(), coord(), coord(), color(), color(), color(), color(), coord(), coord(), color(), color(), color(), color(), flags);
			break;
		case 20:
			out("loaded %i\n", Draw_IsPicLoaded(pic));
			break;
		case 21:
		{
			rtexture_t *t = Draw_GetPicTexture(pic);
			out("texture %i\n", t ? (int)(t - bases) : -1);
		}
			break;
		case 22:
			if (!chance(20))
				break;
			gl_draw_shutdown();
			pic = NULL;
			if (chance(2))
				loadfont();
			gl_draw_start();
			con_linewidth = 5;
			break;
		case 23:
			if (chance(20))
				gl_draw_newmap();
			else if (chance(20))
			{
				char title[20];
				const dp_font_t *font;
				sprintf(title, "font%i", n(30));
				font = FindFont(title, chance(2));
				out("find %i of %i\n", font ? (int)(font - dp_fonts.f) : -1, dp_fonts.maxsize);
			}
			break;
		default:
			DrawQ_Line(f(0, 5), pos(), pos(), pos(), pos(), color(), color(), color(), color(), flags);
			break;
		}
	}
	dumppics();
}

/// what a HUD draws in a frame without its text: `count` pictures by name (from 80), a fill after every fourth
void bench_pics(int rounds, int count)
{
	static char names[80][64];
	int i, round;
	quiet = true;
	reset();
	numcachepics = 0;
	setint(&r_nearest_2d, 0);
	for (i = 0; i < 80; i++)
		sprintf(names[i], "gfx/hud/luma/%s%i", i & 1 ? "weapon" : "notify_", i);
	for (round = 0; round < rounds; round++)
	{
		for (i = 0; i < count; i++)
		{
			// neighbours share a picture now and then, as numbers and bars do
			DrawQ_Pic(i % 40 * 20, i / 40 * 24, Draw_CachePic_Flags(names[(i / 2 * 7) % 80], CACHEPICFLAG_NOTPERSISTENT), 20, 24, 1, 1, 1, 0.8f, 0);
			if (i % 4 == 0)
				DrawQ_Fill(i % 40 * 20, i / 40 * 24, 18, 3, 1, 0, 0, 0.5f, 0);
		}
		Mod_Mesh_Reset(mesh());
	}
	quiet = false;
}

// ---- the HUD
static int rstat(void) { return chance(4) ? 0 : chance(6) ? (int)rnd() * (chance(2) ? 1 : -1) : chance(8) ? -n(100) : n(chance(3) ? 30 : 300); }

static void randomhud(void)
{
	static float statsf[MAX_CL_STATS];
	static const gamemode_t games[] = {GAME_NORMAL, GAME_NEXUIZ, GAME_NEXUIZ, GAME_HIPNOTIC, GAME_ROGUE, GAME_QUOTH, GAME_TRANSFUSION, GAME_ZYMOTIC, GAME_XONOTIC, GAME_GOODVSBAD2, GAME_VORETOURNAMENT};
	static const char *const names[] = {"Player", "^1Red^7", "^xf08Pink", "\xff\xfe bad \xc3", "%s%n", "", "", "a name that is much longer than others and full of words"};
	static netconn_t netcon;
	int i, count, few = chance(2);
	gamemode = games[n(11)];
	setint(&teamplay, chance(3) ? 0 : n(8));
	setint(&vid_conwidth, chance(2) ? 800 : 320 + n(1600));
	setint(&vid_conheight, chance(2) ? 600 : 100 + n(1000));
	if (chance(4))
		vid_conheight.value += 0.5f;
	setfloat(&sbar_alpha_fg, f(0, 1));
	setfloat(&sbar_alpha_bg, f(0, 1));
	setint(&sbar_hudselector, n(2));
	setint(&sbar_scorerank, !chance(5));
	setint(&sbar_gametime, !chance(5));
	setfloat(&sbar_miniscoreboard_size, chance(3) ? -1 : chance(4) ? 0 : f(0, 30));
	setint(&sbar_flagstatus_right, n(2));
	setint(&sbar_info_pos, n(100));
	setint(&cl_deathscoreboard, n(2));
	setint(&crosshair, n(3));
	setfloat(&crosshair_size, f(0, 2));
	setint(&cl_prydoncursor, chance(4));
	setint(&r_letterbox, chance(4));
	setfloat(&v_kicktime, 0.5f);
	v_dmg_time = f(-1, 1);
	v_dmg_roll = f(-1, 1);
	v_dmg_pitch = f(-1, 1);
	sb_lines = n(3) * 24;
	sb_showscores = chance(4);
	for (i = 0; i < 16 * 3; i++)
	{
		palette_rgb_pantsscoreboard[i / 3][i % 3] = n(256);
		palette_rgb_shirtscoreboard[i / 3][i % 3] = i / 3 % 5 ? n(256) : 0;
	}
	dp_fonts.f[2].maxwidth = chance(2) ? 1 : f(0.2f, 1.5f);

	cl.time = chance(8) ? f(0, 5) : f(0, 5000);
	cl.completed_time = f(0, 5000);
	cl.intermission = chance(5) ? 1 + n(2) : 0;
	cl.gametype = chance(2) ? GAME_DEATHMATCH : GAME_COOP;
	cl.islocalgame = chance(3);
	cl.csqc_vidvars.drawenginesbar = !chance(10);
	cl.csqc_vidvars.drawcrosshair = chance(2);
	cl.weapontime = cl.time - f(0, 3);
	cl.faceanimtime = cl.time + f(-1, 1);
	cl.qw_teamplay = chance(2);
	cl.last_ping_request = host.realtime - n(5);
	cl.parsingtextexpectingpingforscores = n(3);
	cls.protocol = chance(2) ? PROTOCOL_QUAKEWORLD : chance(2) ? PROTOCOL_DARKPLACES7 : PROTOCOL_QUAKE;
	cls.netcon = chance(2) ? &netcon : NULL;
	cl.statsf = statsf;
	for (i = 0; i < MAX_CL_STATS; i++)
		cl.stats[i] = rstat();
	cl.stats[STAT_ITEMS] = rnd() ^ rnd() << 12;
	cl.stats[STAT_ACTIVEWEAPON] = chance(3) ? n(20) : 1 << n(17);
	statsf[STAT_TIMELIMIT] = chance(3) ? 0 : cl.time / 60 + f(-1, 8);
	// not in the future: the C would index outside its pictures
	for (i = 0; i < 32; i++)
		cl.item_gettime[i] = max(0, cl.time - f(0, 2));
	// nobody left from the last run behind the end of the list, where Sbar_MiniDeathmatchOverlay may look
	memset(fragsort, 0, sizeof(fragsort));
	memset(cl.worldbasename, 0, sizeof(cl.worldbasename));
	memset(cl.worldmessage, 0, sizeof(cl.worldmessage));
	for (i = n(chance(3) ? 127 : 12); i > 0; i--)
		cl.worldbasename[i - 1] = 'a' + n(26);
	for (i = n(60); i > 0; i--)
		cl.worldmessage[i - 1] = chance(25) ? '\n' : ' ' + n(95);

	cl.scores = scores;
	cl.maxclients = count = chance(8) ? MAX_SCOREBOARD : 1 + n(24);
	cl.playerentity = 1 + n(count);
	cl.viewentity = 1 + n(count);
	for (i = 0; i < count; i++)
	{
		scoreboard_t *s = &scores[i];
		memset(s, 0, sizeof(*s));
		setname(s->name, names[n(8)]);
		s->frags = chance(6) ? -666 : chance(20) ? (int)rnd() * 2 : n(few ? 4 : 60) - 5;
		// teams of the C's scoreboard have room for 16
		s->colors = count > 16 || chance(3) ? (chance(2) ? 4 : 13) * 17 : n(256);
		s->qw_entertime = f(0, 100);
		s->qw_ping = chance(3) ? 0 : n(12000) - 100;
		s->qw_packetloss = chance(3) ? 0 : n(150) - 10;
		s->qw_spectator = chance(5);
		setname(s->qw_team, (const char *[]){"", "red", "blue", "sevench"}[n(4)]);
	}
}

static void randominfo(void)
{
	setint(&cl_showfps, n(3));
	setint(&cl_showsound, chance(3));
	setint(&cl_showblur, chance(3));
	setint(&cl_showspeed, n(8) - 1);
	setint(&cl_showtopspeed, chance(3) ? 0 : n(8) - 1);
	setfloat(&cl_showspeed_factor, chance(2) ? 2.54f : f(0, 5));
	setint(&cl_showtime, chance(3));
	setint(&cl_showdate, chance(3));
	setint(&cl_showtex, chance(3));
	cl_showtime_format.string = chance(6) ? "" : "12:34:56";
	cl_showdate_format.string = "a date that does not fit into the buffer";
	cl.motionbluralpha = f(0, 1);
	cl.movement_velocity[0] = f(-2000, 2000);
	cl.movement_velocity[1] = f(-2000, 2000);
	cl.movement_velocity[2] = f(-2000, 2000);
	now += n(3);
	sv.active = chance(2);
	memset(hittexture.name, 'x', 20);
	cls.soundstats.mixedsounds = n(100);
	cls.soundstats.totalsounds = n(1000);
	cls.soundstats.latency_milliseconds = n(200);
	cls.timedemo = chance(3);
	cls.td_frames = n(100000);
	cls.td_starttime = f(0, 100);
	cls.td_onesecondavgcount = n(50);
	cls.td_onesecondminfps = f(0, 500);
	cls.td_onesecondavgfps = f(0, 50000);
	cls.td_onesecondmaxfps = f(0, 5000);
	showfps_framerate = chance(5) ? 0 : chance(4) ? f(0, 2) : f(0, 1000);
}

void run_hud(unsigned long long seed)
{
	int i, k;
	cachepic_t **pics[] = {&sb_disc, &sb_nums[0][0], &sb_nums[1][0], &sb_colon, &sb_slash, &sb_ibar, &sb_sbar, &sb_scorebar, &sb_sbar_minimal, &sb_sbar_overlay, &sb_weapons[0][0], &sb_ammo[0], &sb_sigil[0], &sb_armor[0], &sb_items[0], &sb_faces[0][0], &sb_health, &sb_face_invis, &sb_face_quad, &sb_face_invuln, &sb_face_invis_invuln, &rsb_invbar[0], &rsb_weapons[0], &rsb_items[0], &rsb_ammo[0], &rsb_teambord, &hsb_weapons[0][0], &hsb_items[0], &zymsb_crosshair_center, &zymsb_crosshair_left1, &zymsb_crosshair_left2, &zymsb_crosshair_right, &sb_ranking, &sb_complete, &sb_inter, &sb_finale};
	static const int counts[] = {1, 11, 11, 1, 1, 1, 1, 1, 1, 1, 63, 4, 4, 3, 32, 10, 1, 1, 1, 1, 1, 2, 5, 2, 3, 1, 35, 2, 1, 1, 1, 1, 1, 1, 1, 1};
	int next = 0;
	rngstate = seed;
	loglen = 0;
	quiet = false;
	reset();
	for (i = 0; i < (int)(sizeof(counts) / sizeof(counts[0])); i++)
		for (k = 0; k < counts[i]; k++)
		{
			cachepics[next].width = next * 5 % 37;
			pics[i][k] = &cachepics[next++];
		}
	host.realtime = f(0, 1000);
	sbar_x = n(400);
	sbar_y = n(400);
	randomhud();
	randominfo();
	Sbar_SortFrags();
	out("lines %i teams %i\n", scoreboardlines, teamlines);
	for (i = -1; i <= scoreboardlines; i++)
		out(" %i", Sbar_GetSortedPlayerIndex(i));
	for (i = 0; i < teamlines; i++)
		out(" %i: %s %i %i\n", teamsort[i], teams[i].name, teams[i].frags, teams[i].colors);
	Sbar_Draw();
	out("at %i %i\n", sbar_x, sbar_y);
	out("inventory\n");
	Sbar_DrawInventory();
	out("frags\n");
	Sbar_DrawFrags();
	out("face\n");
	Sbar_DrawFace();
	out("solo\n");
	Sbar_SoloScoreboard();
	out("overlay\n");
	Sbar_DeathmatchOverlay();
	out("mini\n");
	Sbar_MiniDeathmatchOverlay(n(900), n(700));
	out("score\n");
	Sbar_Score(n(40) - 20);
	out("at %i %i\n", sbar_x, sbar_y);
	out("numbers\n");
	for (i = 0; i < 10; i++)
	{
		Sbar_DrawNum(n(300), n(300), rstat(), 1 + n(4), n(2));
		Sbar_DrawXNum(n(300), n(300), rstat(), n(9) - 4, 1 + n(40), color(), color(), color(), color(), n(5));
		Sbar_DrawGauge(pos(), pos(), sb_disc, f(1, 90), f(1, 200), f(0, 200), f(-200, 50), f(-0.5f, 1.5f), f(-0.5f, 1.5f), color(), color(), color(), color(), color(), color(), color(), color(), color(), color(), color(), color(), n(5));
	}
	out("info\n");
	for (i = 0; i < 4; i++)
	{
		Sbar_ShowFPS();
		randominfo();
	}
}

/// for the benchmark: the sorted list of `count` players, `rounds` times
int bench_sort(int rounds, int count)
{
	int i, sum = 0;
	reset();
	gamemode = GAME_XONOTIC;
	cl.scores = scores;
	cl.maxclients = count;
	rngstate = 5;
	for (i = 0; i < count; i++)
	{
		scores[i].name[0] = 'a';
		scores[i].frags = n(50);
	}
	for (i = 0; i < rounds; i++)
	{
		Sbar_SortFrags();
		sum += Sbar_GetSortedPlayerIndex(i % count);
	}
	return sum;
}
