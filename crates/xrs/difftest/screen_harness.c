// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
// The engine around sprites, explosions, the sky and the screen's calculations for tests/screen_diff.rs (see
// difftest/screen.rs, which puts the engine's code at the marker below). Compiled once for the original C and once for
// the port, each with its own state.
#include "quakedef.h"
#include "image.h"
#include "cl_collision.h"
#include "r_shadow.h"
#include "csprogs.h"
#undef snprintf
#undef vsnprintf
#undef sprintf

// ---- log and random numbers
static char logtext[1 << 25];
static int loglen;
static qbool quiet;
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
/// which NaN it is depends on the compiler's order of operands
static unsigned bits(float f) { unsigned u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; }
static void floats(const char *what, const float *v, int count)
{
	int i;
	if (quiet)
		return;
	out("%s", what);
	if (count > 96)
	{
		// only a hash of the many
		unsigned long long h = 14695981039346656037ull;
		for (i = 0; i < count; i++)
			h = (h ^ bits(v[i])) * 1099511628211ull;
		out(" %i: %llx", count, h);
		count = 0;
	}
	for (i = 0; i < count; i++)
		out(" %x", bits(v[i]));
	out("\n");
}
static void doubles(const char *what, double d) { unsigned long long u; memcpy(&u, &d, 8); out("%s %llx\n", what, d != d ? 1 : u); }
static void hash(const char *what, const void *data, size_t size)
{
	const unsigned char *p = (const unsigned char *)data;
	unsigned long long h = 14695981039346656037ull;
	size_t i;
	if (quiet)
		return;
	for (i = 0; i < size; i++)
		h = (h ^ p[i]) * 1099511628211ull;
	out("%s %llx\n", what, h);
}

static unsigned long long rngstate;
static unsigned rnd(void)
{
	rngstate = rngstate * 6364136223846793005ull + 1442695040888963407ull;
	return rngstate >> 33;
}
static int n(int max) { return rnd() % max; }
static float f(float min, float max) { return min + (max - min) * (rnd() / 2147483648.0f); }
static int chance(int one_in) { return n(one_in) == 0; }
static void setf(cvar_t *c, float v) { c->value = v; c->integer = (int)v; }
static float odd(float min, float max)
{
	switch (n(12))
	{
	case 0: return 0;
	case 1: return -f(min, max);
	case 2: return (int)f(min, max);
	default: return f(min, max);
	}
}

// ---- state
client_state_t cl;
client_static_t cls;
server_t sv;
server_static_t svs;
host_static_t host;
viddef_t vid;
r_refdef_t r_refdef;
r_framebufferstate_t r_fb;
rsurfacestate_t rsurface;
dp_fonts_t dp_fonts;
static dp_font_t fonts[16];
gamemode_t gamemode;
qbool sb_showscores, scr_loading;
keydest_t key_dest;
int r_stereo_side;
unsigned char palette_rgb_pantscolormap[16][3], palette_rgb_shirtcolormap[16][3], palette_rgb_pantsscoreboard[16][3], palette_rgb_shirtscoreboard[16][3];
int polygonelement3i[(POLYGONELEMENTS_MAXPOINTS-2)*3];
unsigned short polygonelement3s[(POLYGONELEMENTS_MAXPOINTS-2)*3];
mempool_t *tempmempool, *zonemempool;
rtexturepool_t *r_main_texturepool;
cvar_t r_labelsprites_scale, r_labelsprites_roundtopixels, r_track_sprites, r_track_sprites_flags, r_track_sprites_scalew, r_track_sprites_scaleh;
cvar_t r_overheadsprites_perspective, r_overheadsprites_pushback, r_overheadsprites_scalex, r_overheadsprites_scaley, r_showspriteedges, r_trippy;
cvar_t cl_explosions_lifetime, cl_explosions_alpha_start, cl_explosions_alpha_end, cl_explosions_size_start, cl_explosions_size_end, collision_extendmovelength;
cvar_t sbar_info_pos, cl_rate, r_letterbox, vid_conwidth, vid_conheight, vid_pixelheight;
cvar_t cl_minfps, cl_minfps_fade, cl_minfps_qualitymax, cl_minfps_qualitymin, cl_minfps_qualitymultiply, cl_minfps_qualityhysteresis, cl_minfps_qualitystepmax, cl_minfps_force;

// ---- console, memory
void Con_Printf(const char *fmt, ...) { char b[9000]; va_list a; va_start(a, fmt); vsnprintf(b, sizeof(b), fmt, a); va_end(a); out("print %s", b); }
void Con_DPrintf(const char *fmt, ...) { char b[9000]; va_list a; va_start(a, fmt); vsnprintf(b, sizeof(b), fmt, a); va_end(a); out("dprint %s", b); }
void Con_Print(const char *text) { out("print %s", text); }
void Con_CenterPrint(const char *text) { out("centerprint %s\n", text); }
int dpsnprintf(char *buffer, size_t size, const char *format, ...) { int r; va_list a; va_start(a, format); r = vsnprintf(buffer, size, format, a); va_end(a); return r; }
char *va(char *buf, size_t size, const char *format, ...) { va_list a; va_start(a, format); vsnprintf(buf, size, format, a); va_end(a); return buf; }
size_t dp__strlcpy(char *dst, const char *src, size_t dsize, const char *func, unsigned line)
{
	size_t len = strlen(src);
	if (len >= dsize)
		len = dsize - 1;
	memcpy(dst, src, len);
	dst[len] = 0;
	return len;
}
size_t dp__strlcat(char *dst, const char *src, size_t dsize, const char *func, unsigned line)
{
	size_t len = strlen(dst);
	return len + dp__strlcpy(dst + len, src, dsize - len, func, line);
}
void *_Mem_Alloc(mempool_t *pool, void *data, size_t size, size_t alignment, const char *filename, int fileline) { return calloc(1, size); }
void _Mem_Free(void *data, const char *filename, int fileline) { free(data); }
void Cvar_RegisterVariable(cvar_t *variable) { }
void Cvar_SetValueQuick(cvar_t *var, float value) { setf(var, value); }
void R_RegisterModule(const char *name, void(*start)(void), void(*shutdown)(void), void(*newmap)(void), void(*lost)(void), void(*restored)(void)) { start(); newmap(); }
static double now;
double Sys_DirtyTime(void) { return now; }
size_t Sys_TimeString(char buf[], size_t bufsize, const char *format) { buf[0] = 0; return 0; }
int S_GetSoundRate(void) { return 48000; }
int S_GetSoundChannels(void) { return 2; }
static int updates;
void CL_UpdateScreen(void) { updates++; }

// ---- drawing
static const float *activeverts;
static int activecount;
static texture_t frametexture[8];
void RSurf_ActiveCustomEntity(const matrix4x4_t *matrix, const matrix4x4_t *inversematrix, int entflags, double shadertime, float r, float g, float b, float a, int numvertices, const float *vertex3f, const float *texcoord2f, const float *normal3f, const float *svector3f, const float *tvector3f, const float *color4f, int numtriangles, const int *element3i, const unsigned short *element3s, qbool wantnormals, qbool wanttangents)
{
	const float v[] = {r, g, b, a};
	out("active %i %i %i\n", entflags, numvertices, numtriangles);
	floats("matrix", &matrix->m[0][0], 16);
	floats("inverse", &inversematrix->m[0][0], 16);
	floats("color", v, 4);
	floats("texcoords", texcoord2f, numvertices * 2);
	if (element3i && numvertices > 4)
	{
		hash("elements", element3i, numtriangles * 12);
		hash("elements16", element3s, numtriangles * 6);
	}
	activeverts = vertex3f;
	activecount = numvertices;
}
texture_t *R_GetCurrentTexture(texture_t *t) { return t; }
void R_DrawCustomSurface_Texture(texture_t *t, const matrix4x4_t *texmatrix, int materialflags, int firstvertex, int numvertices, int firsttriangle, int numtriangles, qbool writedepth, qbool prepass, qbool ui)
{
	out("sprite %i %x %i\n", (int)(t - frametexture), materialflags, numvertices);
	floats("verts", activeverts, activecount * 3);
	floats("ambient", t->render_modellight_ambient, 3);
}
void R_DrawCustomSurface(skinframe_t *skinframe, const matrix4x4_t *texmatrix, int materialflags, int firstvertex, int numvertices, int firsttriangle, int numtriangles, qbool writedepth, qbool prepass, qbool ui)
{
	if (numvertices == 4)
	{
		// one line, which the test looks for: the port leaves some out
		out("side %x %i %i %i %i\n", materialflags, firstvertex, numvertices, firsttriangle, numtriangles);
		return;
	}
	out("sphere %x %i %i %i %i\n", materialflags, firstvertex, numvertices, firsttriangle, numtriangles);
	floats("texmatrix", &texmatrix->m[0][0], 16);
	floats("verts", activeverts, activecount * 3);
}
void R_DebugLine(vec3_t start, vec3_t end) { floats("from", start, 3); floats("to", end, 3); }
void R_CalcSprite_Vertex3f(float *v, const vec3_t origin, const vec3_t left, const vec3_t up, float x1, float x2, float y1, float y2)
{
	floats("origin", origin, 3);
	floats("left", left, 3);
	floats("up", up, 3);
	memset(v, 0, 12 * sizeof(float));
	VectorMA(origin, x1 + y1, left, v);
	VectorMA(origin, x2 + y2, up, v + 3);
}
static void (*callback)(const entity_render_t *ent, const rtlight_t *rtlight, int numsurfaces, int *surfacelist);
void R_MeshQueue_AddTransparent(dptransparentsortcategory_t category, const vec3_t center, void (*cb)(const entity_render_t *ent, const rtlight_t *rtlight, int numsurfaces, int *surfacelist), const entity_render_t *ent, int surfacenumber, const rtlight_t *rtlight)
{
	out("transparent %i %i\n", (int)category, surfacenumber);
	floats("center", center, 3);
	callback = cb;
	if (!ent)
		cb(ent, rtlight, 1, &surfacenumber);
}
void R_Mesh_PrepareVertices_Generic_Arrays(int count, const float *vertex3f, const float *color4f, const float *texcoord2f)
{
	floats("verts", vertex3f, count * 3);
	if (color4f)
		floats("colors", color4f, count * 4);
	if (texcoord2f)
		floats("texcoords", texcoord2f, count * 2);
}
void R_Mesh_Draw(int firstvertex, int numvertices, int firsttriangle, int numtriangles, const int *element3i, const r_meshbuffer_t *ib, int o, const unsigned short *element3s, const r_meshbuffer_t *sb, int so)
{
	out("mesh %i %i %i %i\n", firstvertex, numvertices, firsttriangle, numtriangles);
	if (element3s)
		hash("elements16", element3s, numtriangles * 6);
}
void R_SetupShader_Generic(rtexture_t *t, qbool usegamma, qbool notrippy, qbool suppresstexalpha) { out("shader %i %i %i\n", usegamma, notrippy, suppresstexalpha); }
void R_SetupShader_Generic_NoTexture(qbool usegamma, qbool notrippy) { out("shader %i %i\n", usegamma, notrippy); }
void GL_BlendFunc(int a, int b) { out("blend %x %x\n", a, b); }
void GL_DepthRange(float a, float b) { }
void GL_PolygonOffset(float a, float b) { }
void GL_DepthTest(int state) { }
void GL_Color(float r, float g, float b, float a) { const float v[] = {r, g, b, a}; floats("glcolor", v, 4); }
void GL_CullFace(int state) { out("cull %i\n", state); }
void GL_DepthMask(int state) { }
void GL_Scissor(int x, int y, int width, int height) { out("scissor %i %i %i %i\n", x, y, width, height); }
void GL_ScissorTest(int state) { out("scissortest %i\n", state); }
void R_EntityMatrix(const matrix4x4_t *matrix) { }
void fractalnoise(unsigned char *noise, int size, int startgrid) { int i; for (i = 0; i < size * size; i++) noise[i] = rnd(); }
void fractalnoisequick(unsigned char *noise, int size, int startgrid) { fractalnoise(noise, size, startgrid); }
rtexturepool_t *R_AllocTexturePool(void) { return NULL; }
void R_FreeTexturePool(rtexturepool_t **pool) { }
rtexture_t *R_LoadTexture2D(rtexturepool_t *pool, const char *identifier, int width, int height, const unsigned char *data, textype_t textype, int flags, int miplevel, const unsigned int *palette)
{
	out("texture %s %i %i %i %x\n", identifier, width, height, (int)textype, flags);
	hash("pixels", data, width * height * 4);
	return NULL;
}
trace_t CL_TraceLine(const vec3_t start, const vec3_t end, int type, prvm_edict_t *passedict, int hit, int skip, int skipmaterial, float extend, qbool a, qbool b, int *c, qbool d, qbool e)
{
	trace_t t;
	int i;
	memset(&t, 0, sizeof(t));
	out("trace %i %i %x\n", type, hit, bits(extend));
	floats("from", start, 3);
	floats("to", end, 3);
	t.fraction = chance(2) ? 1 : f(0, 1);
	for (i = 0; i < 3; i++)
	{
		t.endpos[i] = start[i] + (end[i] - start[i]) * t.fraction * 1.0000001;
		t.plane.normal[i] = f(-1, 1);
	}
	return t;
}
static int picwidth, picheight;
cachepic_t *Draw_CachePic_Flags(const char *path, unsigned int flags) { out("cachepic %s %x\n", path, flags); return NULL; }
int Draw_GetPicWidth(cachepic_t *pic) { return picwidth; }
int Draw_GetPicHeight(cachepic_t *pic) { return picheight; }
rtexture_t *Draw_GetPicTexture(cachepic_t *pic) { return NULL; }
void DrawQ_Fill(float x, float y, float w, float h, float r, float g, float b, float a, int flags) { const float v[] = {x, y, w, h, r, g, b, a}; floats("fill", v, 8); }
void DrawQ_Line(float width, float x1, float y1, float x2, float y2, float r, float g, float b, float a, int flags) { const float v[] = {width, x1, y1, x2, y2, r, g, b, a}; floats("line", v, 9); }
float DrawQ_String(float x, float y, const char *text, size_t maxlen, float sx, float sy, float r, float g, float b, float a, int flags, int *outcolor, qbool ignorecolorcodes, const dp_font_t *fnt)
{
	const float v[] = {x, y, sx, sy, r, g, b, a};
	out("string \"%.60s\" %i color %i %i font %i\n", text, (int)maxlen, outcolor ? *outcolor : -2, ignorecolorcodes, (int)(fnt - fonts));
	floats("at", v, 8);
	if (outcolor)
		*outcolor = n(10);
	return x;
}
float DrawQ_TextWidth(const char *text, size_t maxlen, float w, float h, qbool ignorecolorcodes, const dp_font_t *fnt)
{
	out("width \"%.60s\" %i %i font %i\n", text, (int)maxlen, ignorecolorcodes, (int)(fnt - fonts));
	return (maxlen ? maxlen : strlen(text)) * w * 0.93f;
}

// ---- pictures and videos
static const unsigned char *framebuffer;
void GL_ReadPixelsBGRA(int x, int y, int width, int height, unsigned char *outpixels) { memcpy(outpixels, framebuffer, width * height * 4); }
qbool PNG_SaveImage_preflipped(const char *filename, int width, int height, qbool has_alpha, unsigned char *data) { return true; }
qbool JPEG_SaveImage_preflipped(const char *filename, int width, int height, unsigned char *data) { return true; }
qbool Image_WriteTGABGRA(const char *filename, int width, int height, const unsigned char *data) { return true; }
qbool Image_WriteTGABGR_preflipped(const char *filename, int width, int height, const unsigned char *data) { return true; }
void Image_CopyMux(unsigned char *o, const unsigned char *in, int width, int height, qbool flipx, qbool flipy, qbool flipdiagonal, int no, int ni, int *indices) { hash("shot", in, width * height * 4); }
void GL_CaptureVideo_BeginVideo(void) { }
qbool SCR_CaptureVideo_Ogg_Available(void) { return false; }
void SCR_CaptureVideo_Ogg_BeginVideo(void) { }
void SCR_CaptureVideo_Avi_BeginVideo(void) { }

//@ENGINE
const char *ENTRY(log)(int *len) { *len = loglen; return logtext; }

static void begin(unsigned long long seed)
{
	int i;
	rngstate = seed * 2654435761u;
	loglen = 0;
	quiet = false;
	dp_fonts.f = fonts;
	dp_fonts.maxsize = 16;
	for (i = 0; i < 6; i++)
		polygonelement3i[i] = polygonelement3s[i] = (const int[]){0, 1, 2, 0, 2, 3}[i];
}

static void randommatrix(matrix4x4_t *m, float distance, float scale)
{
	static const float right[] = {0, 90, 180, 270, -90, 45, 360};
	float a[3];
	int i;
	for (i = 0; i < 3; i++)
		a[i] = chance(3) ? right[n(7)] : f(-180, 360);
	Matrix4x4_CreateFromQuakeEntity(m, f(-distance, distance), f(-distance, distance), f(-distance, distance), a[0], a[1], a[2], scale);
}

static void randomview(void)
{
	r_refdef_view_t *v = &r_refdef.view;
	vec3_t corner;
	int i;
	randommatrix(&v->matrix, chance(4) ? 9000 : 200, 1);
	Matrix4x4_Invert_Simple(&v->inverse_matrix, &v->matrix);
	Matrix4x4_ToVectors(&v->matrix, v->forward, v->left, v->up, v->origin);
	v->width = 1 + n(2000);
	v->height = 1 + n(1500);
	v->frustum_x = f(0.05f, 2.5f);
	v->frustum_y = f(0.05f, 2);
	v->useperspective = !chance(5);
	for (i = 0; i < 4; i++)
	{
		// the planes through the origin and the view's edges
		float s = i & 1 ? -1 : 1;
		if (i < 2)
			VectorMAM(v->frustum_x, v->forward, s, v->left, corner);
		else
			VectorMAM(v->frustum_y, v->forward, s, v->up, corner);
		VectorNormalize(corner);
		VectorCopy(corner, v->frustum[i].normal);
		v->frustum[i].dist = DotProduct(corner, v->origin);
		PlaneClassify(&v->frustum[i]);
	}
	v->viewport.x = n(20);
	v->viewport.y = n(20);
	v->viewport.width = v->width;
	v->viewport.height = v->height;
	v->colorscale = f(0, 2);
}

static entity_render_t ent;
static model_t model;
static mspriteframe_t spriteframes[8];
void ENTRY(sprites)(unsigned long long seed, int count)
{
	int i, k;
	begin(seed);
	ent.model = &model;
	model.data_textures = frametexture;
	model.sprite.sprdata_frames = spriteframes;
	while (count--)
	{
		randomview();
		randommatrix(&ent.matrix, chance(3) ? 30 : 300, f(0.1f, 3));
		if (chance(3))
		{
			// somewhere in or near the view
			vec3_t o;
			VectorMAMAM(1, r_refdef.view.origin, f(1, 900), r_refdef.view.forward, f(-90, 90), r_refdef.view.left, o);
			Matrix4x4_SetOrigin(&ent.matrix, o[0], o[1], o[2]);
		}
		ent.flags = rnd();
		ent.scale = chance(9) ? 0 : f(0.1f, 4);
		ent.alpha = f(0, 1);
		for (i = 0; i < 3; i++)
			ent.colormod[i] = f(0, 2);
		model.sprite.sprnum_type = chance(30) ? n(40) - 20 : chance(2) ? 5 + n(2) : n(8);
		setf(&vid_conwidth, 1 + n(2000));
		setf(&vid_conheight, 1 + n(1500));
		if (chance(3))
		{
			// so that a label's pixel is about one of the screen
			setf(&vid_conwidth, r_refdef.view.width * f(0.5f, 1.5f));
			setf(&vid_conheight, r_refdef.view.height * f(0.5f, 1.5f));
		}
		setf(&r_labelsprites_scale, chance(3) ? 1 : odd(0, 4));
		setf(&r_labelsprites_roundtopixels, n(3) != 0);
		setf(&r_track_sprites, n(4) != 0);
		setf(&r_track_sprites_flags, n(4));
		setf(&r_track_sprites_scalew, odd(0, 2));
		setf(&r_track_sprites_scaleh, odd(0, 2));
		setf(&r_overheadsprites_perspective, odd(0, 15));
		setf(&r_overheadsprites_pushback, odd(0, 30));
		setf(&r_overheadsprites_scalex, odd(0, 2));
		setf(&r_overheadsprites_scaley, odd(0, 2));
		setf(&r_showspriteedges, chance(8));
		r_fb.water.renderingscene = chance(10);
		for (i = 0; i < 8; i++)
		{
			mspriteframe_t *s = &spriteframes[i];
			texture_t *t = &frametexture[i];
			s->up = odd(0, 64);
			s->down = chance(3) ? -s->up : odd(-64, 0);
			s->left = odd(-64, 0);
			s->right = chance(3) ? -s->left : odd(0, 64);
			t->currentmaterialflags = rnd();
			for (k = 0; k < 3; k++)
			{
				t->render_modellight_ambient[k] = f(0, 1);
				t->render_modellight_diffuse[k] = f(0, 1);
			}
		}
		for (i = 0; i < MAX_FRAMEBLENDS; i++)
		{
			ent.frameblend[i].subframe = n(8);
			// (r_showspriteedges uses the loop's variable, so the C would go around forever with more than 5)
			ent.frameblend[i].lerp = (i && chance(2)) || (i > 4 && r_showspriteedges.integer) ? 0 : f(0, 1);
		}
		out("kind %i\n", model.sprite.sprnum_type);
		R_Model_Sprite_Draw(&ent);
		callback(&ent, NULL, 1, &k);
	}
}

void ENTRY(explosions)(unsigned long long seed, int frames)
{
	int i;
	vec3_t org;
	begin(seed);
	R_Explosion_Init();
	setf(&collision_extendmovelength, 16);
	setf(&r_drawexplosions, 1);
	cl.time = f(0, 5000);
	r_refdef.view.colorscale = f(0, 2);
	hash("shape", explosiontexcoord2f, sizeof(explosiontexcoord2f));
	hash("tris", explosiontris, sizeof(explosiontris));
	while (frames--)
	{
		setf(&r_explosionclip, chance(2));
		setf(&cl_explosions_lifetime, f(0.05f, 1));
		setf(&cl_explosions_alpha_start, odd(0, 2));
		setf(&cl_explosions_alpha_end, f(0, 1));
		setf(&cl_explosions_size_start, chance(8) ? cl_explosions_size_end.value : f(0, 40));
		setf(&cl_explosions_size_end, f(0, 200));
		for (i = 0; i < 3; i++)
			org[i] = f(-4000, 4000);
		if (chance(3))
			R_NewExplosion(org);
		out("frame, %i explosions\n", numexplosions);
		R_DrawExplosions();
		cl.time += chance(20) ? -0.01 : f(0, 0.1f);
		for (i = 0; i < MAX_EXPLOSIONS; i++)
		{
			const explosion_t *e = &explosion[i];
			floats("explosion", &e->starttime, 8);
			floats("vert", e->vert[0], 81 * 3);
			floats("vel", e->vertvel[0], 81 * 3);
			out("clipping %i\n", e->clipping);
		}
	}
}

void ENTRY(sky)(unsigned long long seed, int count)
{
	static skinframe_t frame;
	static model_t world;
	int i;
	begin(seed);
	while (count--)
	{
		randomview();
		r_refdef.farclip = f(500, 90000);
		r_refdef.scene.time = f(0, 9000);
		r_refdef.scene.worldmodel = chance(9) ? NULL : &world;
		world.brush.solidskyskinframe = chance(9) ? NULL : &frame;
		setf(&r_trippy, chance(3));
		setf(&r_sky, !chance(9));
		setf(&r_skyscroll1, odd(0, 4));
		setf(&r_skyscroll2, odd(0, 4));
		setf(&r_sky_scissor, chance(2));
		for (i = 0; i < 6; i++)
			skyboxskinframe[i] = count % 7 == 0 || chance(20) ? NULL : &frame;
		R_SkyStartFrame();
		for (i = 0; i < 4; i++)
			skyscissor[i] = n(9);
		out("sky %i %i %i %i trippy %i\n", skyrendersphere, skyrenderbox, skyrendermasked, skyrenderlater, r_trippy.integer);
		R_Sky();
	}
}

static void logview(void)
{
	const r_refdef_view_t *v = &r_refdef.view;
	out("view %i %i %i %i %i %i persp %i cull %i %i %i main %i\n", v->x, v->y, v->z, v->width, v->height, v->depth, v->useperspective, v->usevieworiginculling, v->cullface_front, v->cullface_back, v->ismain);
	floats("frustum", &v->frustum_x, 2);
	floats("ortho", &v->ortho_x, 2);
	floats("matrix", &v->matrix.m[0][0], 16);
}

void ENTRY(view)(unsigned long long seed, int count)
{
	cvar_t *const iso[] = {&v_isometric_xx, &v_isometric_xy, &v_isometric_xz, &v_isometric_yx, &v_isometric_yy, &v_isometric_yz, &v_isometric_zx, &v_isometric_zy, &v_isometric_zz, &v_isometric_tx, &v_isometric_ty, &v_isometric_tz, &v_isometric_relx, &v_isometric_rely, &v_isometric_relz};
	int i;
	begin(seed);
	cls.signon = SIGNONS;
	scr_loading = false; // the text test leaves it set, and there is no view then
	r_refdef.view.cullface_front = 3;
	r_refdef.view.cullface_back = 4;
	while (count--)
	{
		randomview();
		vid.mode.width = 1 + n(chance(3) ? 9 : 4000);
		vid.mode.height = 1 + n(chance(3) ? 9 : 2200);
		setf(&scr_viewsize, chance(2) ? 100 : f(30, 120));
		setf(&r_letterbox, chance(2) ? 0 : f(-20, 130));
		setf(&vid_pixelheight, chance(2) ? 1 : f(0.5f, 2));
		setf(&scr_fov, chance(3) ? 90 : f(1, 170));
		cl.viewzoom = chance(2) ? 1 : f(0.01f, 2);
		r_refdef.frustumscale_x = chance(2) ? 1 : f(-2, 2);
		r_refdef.frustumscale_y = chance(2) ? 1 : f(-2, 2);
		setf(&r_stereo_sidebyside, chance(5));
		setf(&r_stereo_horizontal, chance(5));
		setf(&r_stereo_vertical, chance(5));
		r_stereo_side = n(2);
		r_refdef.view.ismain = false;
		view_size();
		logview();
		// one thing changes at a time (Rust keeps the last result)
		for (i = 0; i < 3; i++)
		{
			switch (n(12))
			{
			case 0: vid.mode.width = 1 + n(4000); break;
			case 1: vid.mode.height = 1 + n(2200); break;
			case 2: setf(&scr_viewsize, f(30, 120)); break;
			case 3: setf(&r_letterbox, f(-20, 130)); break;
			case 4: setf(&vid_pixelheight, f(0.5f, 2)); break;
			case 5: setf(&scr_fov, f(1, 170)); break;
			case 6: cl.viewzoom = f(0.01f, 2); break;
			case 7: r_refdef.frustumscale_x = f(-2, 2); break;
			case 8: r_refdef.frustumscale_y = f(-2, 2); break;
			case 9: setf(&r_stereo_sidebyside, !r_stereo_sidebyside.integer); break;
			case 10: r_stereo_side = !r_stereo_side; break;
			case 11: break;
			}
			view_size();
			logview();
		}

		for (i = 0; i < 15; i++)
			setf(iso[i], chance(2) ? i % 4 == 0 : odd(-3, 3));
		setf(&v_isometric_rot_pitch, chance(2) ? 0 : f(-180, 180));
		setf(&v_isometric_rot_yaw, chance(2) ? 0 : f(-180, 180));
		setf(&v_isometric_rot_roll, chance(2) ? 0 : f(-180, 180));
		setf(&v_isometric_verticalfov, f(1, 900));
		setf(&v_isometric_locked_orientation, n(2));
		setf(&v_isometric_usevieworiginculling, n(2));
		setf(&v_isometric_flipcullface, n(2));
		setf(&r_trippy, chance(3));
		V_MakeViewIsometric();
		logview();

		// time since the last frame
		now = f(1, 100);
		drawscreenstart = now - (chance(9) ? f(-1, 70) : f(0.001f, 0.05f));
		setf(&cl_minfps, chance(9) ? 0 : f(5, 200));
		setf(&cl_minfps_fade, f(0, 1));
		setf(&cl_minfps_qualitymax, f(0.5f, 1.5f));
		setf(&cl_minfps_qualitymin, odd(0, 0.5f));
		setf(&cl_minfps_qualitymultiply, f(0, 1));
		setf(&cl_minfps_qualityhysteresis, f(0, 0.3f));
		setf(&cl_minfps_qualitystepmax, odd(0, 0.3f));
		quality();
		doubles("quality", cl_updatescreen_quality);
		doubles("time", r_refdef.lastdrawscreentime);

		cl.time = f(0, chance(3) ? 100000 : 100);
		gamemode = chance(5) ? GAME_NORMAL : GAME_XONOTIC;
		rainbow();
		hash("pants", palette_rgb_pantscolormap, 48);
		hash("shirt", palette_rgb_shirtcolormap, 48);
		hash("pants2", palette_rgb_pantsscoreboard, 48);
		hash("shirt2", palette_rgb_shirtscoreboard, 48);
	}
}

static netconn_t con;
static client_t clients[2];
static void randomgraph(netgraphitem_t *g)
{
	int i, start = n(256);
	double t = host.realtime - (chance(3) ? f(0, 30) : 0);
	for (i = 0; i < 256; i++)
	{
		netgraphitem_t *p = &g[(start - i) & 255];
		p->time = chance(40) ? f(0, 9000) : t;
		p->reliablebytes = chance(4) ? n(1400) : 0;
		p->unreliablebytes = chance(6) ? -n(3) : n(1400);
		p->ackbytes = n(100);
		p->cleartime = chance(5) ? -1 : p->time + f(-0.1f, 0.2f);
		t -= f(0, 0.06f);
	}
}

/// a message: lines, some empty, some long, with escapes
static void message(char *to, int max)
{
	int i, len = chance(20) ? max : n(chance(3) ? 300 : 40);
	for (i = 0; i < len; i++)
		to[i] = chance(12) ? '\n' : chance(9) ? '\\' : chance(9) ? 'n' : chance(20) ? -1 - n(100) : ' ' + n(90);
	to[len] = 0;
}

void ENTRY(text)(unsigned long long seed, int count)
{
	static char msg[MAX_INPUTLINE];
	cmd_state_t cmd;
	int i, depth = 0;
	begin(seed);
	memset(&cmd, 0, sizeof(cmd));
	cls.netcon = &con;
	svs.clients = clients;
	svs.maxclients = 2;
	key_dest = key_game;
	scr_loadingscreen_picture.string = "gfx/loading";
	while (count--)
	{
		host.realtime = f(0, 9000);
		setf(&vid_conwidth, 1 + n(2000));
		setf(&vid_conheight, 1 + n(1500));
		setf(&net_graph, chance(3) ? n(3) : 0);
		setf(&sbar_info_pos, n(40));
		setf(&cl_rate, chance(9) ? 0 : n(90000));
		cls.state = chance(9) ? ca_disconnected : ca_connected;
		sv.active = chance(2);
		clients[1].netconnection = &con;
		memcpy(clients[1].name, "player", 7);
		if (net_graph.integer)
		{
			randomgraph(con.incoming_netgraph);
			randomgraph(con.outgoing_netgraph);
		}
		SCR_DrawNetGraph();

		cl.time = f(0, 100);
		cl.oldtime = cl.time - f(-0.1f, 0.5f);
		cl.intermission = chance(3) ? n(4) : 0;
		sb_showscores = chance(4);
		setf(&scr_centertime, chance(9) ? 0 : 2);
		setf(&scr_printspeed, chance(5) ? 0 : f(-1, 40));
		message(msg, 16000);
		if (chance(2))
		{
			cmd.argc = 2 + n(2);
			cmd.argv[1] = msg;
			cmd.argv[2] = "a\\nb \\ c\\\\";
			SCR_Centerprint_f(&cmd);
		}
		else if (!chance(4))
			SCR_CenterPrint(msg);
		out("lines %i \"%s\"\n", scr_center_lines, scr_centerstring);
		for (i = 0; i < 3; i++)
		{
			SCR_CheckDrawCenterString();
			cl.time += f(0, 2);
		}
		out("erase %i %i\n", scr_erase_lines, scr_erase_center);

		scr_loading = chance(2);
		if (chance(2) && depth < 20)
		{
			SCR_PushLoadingScreen(chance(5) ? "" : "maps/test.bsp", f(0, chance(5) ? 3 : 1));
			depth++;
		}
		else if (depth || chance(9))
		{
			SCR_PopLoadingScreen(chance(2));
			depth -= depth > 0;
		}
		if (chance(50))
		{
			SCR_ClearLoadingScreen(true);
			depth = 0;
		}
		if (loadingscreenstack)
			floats("loading", &loadingscreenstack->absolute_loading_amount_min, 3);
		if (loadingscreenstack && loadingscreenstack->prev)
			floats("around it", &loadingscreenstack->prev->absolute_loading_amount_min, 3);
		out("updates %i\n", updates);
		vid.mode.width = 1 + n(4000);
		vid.mode.height = 1 + n(2200);
		picwidth = n(3000);
		picheight = n(2000);
		setf(&scr_loadingscreen_scale, chance(2) ? 1 : odd(0, 4));
		setf(&scr_loadingscreen_scale_base, n(2));
		setf(&scr_loadingscreen_scale_limit, n(6));
		setf(&scr_loadingscreen_barheight, n(30));
		scr_loadingscreen_barcolor.string = "0 0.2 1";
		loadingscreenpic_number = n(3);
		SCR_DrawLoadingScreen();
	}
	SCR_ClearLoadingScreen(false);
}

static unsigned char *randompixels(int count)
{
	unsigned char *p = (unsigned char *)malloc(count * 4 + 4);
	int i;
	for (i = 0; i < count * 4; i++)
		p[i] = chance(5) ? 255 * n(2) : rnd();
	return p;
}

static void startvideo(int width, int height)
{
	free(cls.capturevideo.outbuffer);
	memset(&cls.capturevideo, 0, sizeof(cls.capturevideo));
	setf(&cl_capturevideo_ogg, 0);
	vid.mode.width = width;
	vid.mode.height = height;
	setf(&cl_capturevideo_width, 0);
	setf(&cl_capturevideo_height, 0);
	SCR_CaptureVideo_BeginVideo();
}

void ENTRY(pixels)(unsigned long long seed, int count)
{
	static const float gammas[] = {0.5f, 1.3f, 2.2f, 1.0001f, 0, -1, 40, 0.01f};
	int i;
	begin(seed);
	while (count--)
	{
		int w = 2 + n(chance(3) ? 200 : 40), h = 2 + n(30), size = w * h + (w / 2) * (h / 2) * 2;
		unsigned char *in, *plane, *extra;
		capturevideostate_ogg_formatspecific_t format;
		setf(&scr_screenshot_gammaboost, 1);
		if (chance(2))
			scr_screenshot_gammaboost.value = gammas[n(8)];
		startvideo(w, h);
		hash("ramp", cls.capturevideo.vidramp, sizeof(cls.capturevideo.vidramp));
		hash("scale", cls.capturevideo.rgbtoyuvscaletable, sizeof(cls.capturevideo.rgbtoyuvscaletable));
		hash("normalize", cls.capturevideo.yuvnormalizetable, sizeof(cls.capturevideo.yuvnormalizetable));
		in = randompixels(w * h);
		framebuffer = in;
		// exactly as large as needed, for valgrind and the like; and what comes after it must stay
		plane = (unsigned char *)malloc(size + 16);
		memset(plane, 0x55, size + 16);
		SCR_CaptureVideo_ConvertFrame_BGRA_to_I420_flip(w, h, in, plane);
		hash("avi", plane, size + 16);

		memset(&format, 0, sizeof(format));
		format.yuvi = n(2);
		i = w + n(40);
		extra = (unsigned char *)malloc(i * h * 3);
		memset(extra, 0x55, i * h * 3);
		format.yuv[format.yuvi] = (yuv_buffer){w, h, i, w / 2, h / 2, i, extra, extra + i * h, extra + i * h * 2};
		cls.capturevideo.formatspecific = &format;
		SCR_CaptureVideo_Ogg_ConvertFrame_BGRA_to_YUV(in);
		hash("ogg", extra, i * h * 3);
		cls.capturevideo.formatspecific = NULL;

		SCR_ScreenShot("a", (unsigned char *)memset(plane = (unsigned char *)realloc(plane, w * h * 4), 0, w * h * 4), extra, 0, 0, w, h, false, false, false, false, false, chance(5) ? false : true, chance(2));
		free(in);
		free(plane);
		free(extra);
	}
}

/// for the benchmarks
void ENTRY(bench)(int what, int rounds)
{
	static unsigned char *in, *plane, *copy;
	static int prepared;
	int i;
	begin(5);
	if (!prepared)
	{
		in = randompixels(1920 * 1080);
		copy = (unsigned char *)malloc(1920 * 1080 * 4);
		plane = (unsigned char *)malloc(1920 * 1080 * 2);
		setf(&scr_screenshot_gammaboost, 1);
		startvideo(1920, 1080);
		randomgraph(con.incoming_netgraph);
		randomview();
		R_Explosion_Init();
		prepared = 1;
	}
	quiet = true;
	switch (what)
	{
	case 0: // a frame of a video
		while (rounds--)
			SCR_CaptureVideo_ConvertFrame_BGRA_to_I420_flip(1920, 1080, in, plane);
		break;
	case 1: // a screenshot
		framebuffer = in;
		scr_screenshot_gammaboost.value = 1.3f;
		while (rounds--)
			SCR_ScreenShot("a", copy, plane, 0, 0, 1920, 1080, false, false, false, false, false, true, false);
		scr_screenshot_gammaboost.value = 1;
		break;
	case 2: // labels, some outside the view
		setf(&vid_conwidth, 1280);
		setf(&vid_conheight, 720);
		setf(&r_labelsprites_scale, 1);
		setf(&r_labelsprites_roundtopixels, 1);
		setf(&r_track_sprites, 1);
		setf(&r_track_sprites_flags, 1);
		setf(&r_track_sprites_scalew, 1);
		setf(&r_track_sprites_scaleh, 1);
		setf(&r_showspriteedges, 0);
		r_fb.water.renderingscene = false;
		ent.model = &model;
		ent.scale = 1;
		model.data_textures = frametexture;
		model.sprite.sprdata_frames = spriteframes;
		model.sprite.sprnum_type = SPR_LABEL;
		spriteframes[0] = (mspriteframe_t){32, -32, -30, 32};
		memset(ent.frameblend, 0, sizeof(ent.frameblend));
		ent.frameblend[0].lerp = 1;
		R_Model_Sprite_Draw(&ent);
		for (i = 0; i < rounds; i++)
		{
			Matrix4x4_CreateFromQuakeEntity(&ent.matrix, i % 700 - 350, i % 330 - 160, i % 170 - 80, 0, 0, 0, 1);
			callback(&ent, NULL, 1, &i);
		}
		break;
	case 3: // a graph
		host.realtime = con.incoming_netgraph[0].time;
		while (rounds--)
			SCR_DrawNetGraph_DrawGraph(10, 10, 120, 70, 1 / 1500.0f, 20000, "in", 8, 0, con.incoming_netgraph);
		break;
	case 4: // an explosion growing, without walls
		setf(&r_explosionclip, 0);
		setf(&cl_explosions_lifetime, 1000);
		setf(&cl_explosions_alpha_start, 1);
		setf(&cl_explosions_size_start, 16);
		setf(&cl_explosions_size_end, 128);
		cl.time = 1;
		if (!numexplosions)
			R_NewExplosion(r_refdef.view.origin);
		for (i = 0; i < rounds; i++)
		{
			cl.time = 1 + (i & 1023) * 0.001;
			R_MoveExplosion(&explosion[0]);
		}
		break;
	case 5: // view size, quality and colors of a frame
		scr_loading = false;
		cls.signon = SIGNONS;
		gamemode = GAME_XONOTIC;
		cl.viewzoom = 1;
		setf(&scr_viewsize, 100);
		setf(&scr_fov, 90);
		setf(&vid_pixelheight, 1);
		r_refdef.frustumscale_x = r_refdef.frustumscale_y = 1;
		setf(&cl_minfps, 40);
		setf(&cl_minfps_fade, 0.05f);
		setf(&cl_minfps_qualitymax, 1);
		setf(&cl_minfps_qualitymin, 0.25f);
		setf(&cl_minfps_qualitymultiply, 0.4f);
		setf(&cl_minfps_qualityhysteresis, 0.05f);
		setf(&cl_minfps_qualitystepmax, 0.1f);
		while (rounds--)
		{
			cl.time += 0.01;
			now = 2;
			drawscreenstart = 1.99;
			view_size();
			quality();
			rainbow();
		}
		break;
	}
}
