// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
// The engine around ft2.c for tests/font_diff.rs (see difftest/font.rs, which puts ft2.c at the marker below). Compiled
// once for the original C and once for the port, each with its own state.
#include "quakedef.h"
#include "image.h"
#include "ft2.h"
#include "ft2_defs.h"
#include "ft2_fontdefs.h"
#ifndef WIN32
#include <dlfcn.h>
#endif
#undef snprintf
#undef vsnprintf
#undef sprintf
#undef strcpy

// ---- log and random numbers
static char *logtext;
static size_t loglen, logsize;
static qbool quiet;
static void outv(const char *f, va_list a)
{
	if (quiet)
		return;
	if (logsize - loglen < 20000)
		logtext = (char *)realloc(logtext, logsize = logsize * 2 + 100000);
	loglen += vsnprintf(logtext + loglen, 20000, f, a);
}
static void out(const char *f, ...) { va_list a; va_start(a, f); outv(f, a); va_end(a); }
const char *dump_log(int *len) { *len = (int)loglen; return logtext; }
static unsigned bits(float f) { unsigned u; memcpy(&u, &f, 4); return u; }

static unsigned long long rngstate;
static unsigned rnd(void)
{
	rngstate = rngstate * 6364136223846793005ull + 1442695040888963407ull;
	return rngstate >> 33;
}
static int n(int max) { return rnd() % max; }
static float f(float min, float max) { return min + (max - min) * (rnd() / 2147483648.0f); }
static int chance(int one_in) { return n(one_in) == 0; }
/// a random number that only depends on these
static unsigned hash3(unsigned a, unsigned b, unsigned c)
{
	unsigned long long h = (a * 0x9e3779b97f4a7c15ull ^ b) * 0xff51afd7ed558ccdull;
	h = ((h ^ h >> 33) + c) * 0xc4ceb9fe1a85ec53ull;
	return (unsigned)(h >> 32);
}
static unsigned long long hashdata(const void *data, size_t len)
{
	const unsigned char *p = (const unsigned char *)data;
	unsigned long long h = 1469598103934665603ull, v;
	for (; len >= 8; len -= 8, p += 8)
	{
		memcpy(&v, p, 8);
		h = (h ^ v) * 0x9e3779b97f4a7c15ull;
		h ^= h >> 29;
	}
	while (len--)
		h = (h ^ *p++) * 1099511628211ull;
	return h;
}

// ---- console and strings
void Con_Printf(const char *fmt, ...) { va_list a; va_start(a, fmt); out("print "); outv(fmt, a); va_end(a); }
void Con_DPrintf(const char *fmt, ...) { va_list a; va_start(a, fmt); out("dprint "); outv(fmt, a); va_end(a); }
void Con_Print(const char *s) { out("print %s", s); }
void Con_DPrint(const char *s) { out("dprint %s", s); }
size_t dp__strlcpy(char *dst, const char *src, size_t dsize, const char *func, unsigned line)
{
	char *p = (char *)memccpy(dst, src, '\0', dsize);
	if (p)
		return (p - 1) - dst;
	dst[dsize - 1] = '\0';
	out("truncated %s %s\n", !strncmp(func, "font_C_", 7) ? func + 7 : func, dst);
	return dsize - 1;
}
dp_fonts_t dp_fonts;
int dpsnprintf(char *buffer, size_t buffersize, const char *format, ...)
{
	int i, k, len;
	va_list a;
	va_start(a, format);
	if (strstr(format, "%p"))
	{
		// the name of a map's texture: which map the address means, instead of the address
		const char *name = va_arg(a, const char *);
		double size = va_arg(a, double);
		void *start = va_arg(a, void *);
		unsigned first = va_arg(a, unsigned);
		char label[32] = "temp";
		if (strcmp(format, "%s_%g_%p_%u"))
			abort();
		for (i = 0; i < dp_fonts.maxsize; i++)
			for (k = 0; k < MAX_FONT_SIZES; k++)
				if (dp_fonts.f[i].ft2 && dp_fonts.f[i].ft2->font_maps[k] == start)
					sprintf(label, "font%imap%i", i, k);
		len = snprintf(buffer, buffersize, "%s_%g_%s_%u", name, size, label, first);
	}
	else
		len = vsnprintf(buffer, buffersize, format, a);
	va_end(a);
	return len < (int)buffersize ? len : -1;
}
char *va(char *buf, size_t buflen, const char *format, ...) { va_list a; va_start(a, format); vsnprintf(buf, buflen, format, a); va_end(a); return buf; }
unsigned int CeilPowerOf2(unsigned int value) { unsigned v = 1; while (v < value) v <<= 1; return v; }
void Cvar_RegisterVariable(cvar_t *variable) { }

// ---- memory: a list of blocks with guard bytes behind them
typedef struct block_s { struct block_s *prev, *next; size_t size; size_t pad; } block_t;
static block_t blocks = {&blocks, &blocks};
static int badblocks;
#define GUARD 64
void *_Mem_Alloc(mempool_t *pool, void *data, size_t size, size_t alignment, const char *filename, int fileline)
{
	block_t *b;
	if (!pool || data)
		abort();
	if (!size)
		return NULL;
	b = (block_t *)calloc(1, sizeof(block_t) + size + GUARD);
	if (!b)
		abort();
	b->size = size;
	memset((char *)(b + 1) + size, 0x5a, GUARD);
	b->next = blocks.next;
	b->prev = &blocks;
	b->next->prev = b->prev->next = b;
	return b + 1;
}
void _Mem_Free(void *data, const char *filename, int fileline)
{
	block_t *b = (block_t *)data - 1;
	int i;
	if (!data)
		abort();
	for (i = 0; i < GUARD; i++)
		if (((unsigned char *)data)[b->size + i] != 0x5a)
		{
			badblocks++;
			break;
		}
	b->prev->next = b->next;
	b->next->prev = b->prev;
	memset(data, 0xdd, b->size < 256 ? b->size : 256);
	free(b);
}
mempool_t *_Mem_AllocPool(const char *name, unsigned flags, mempool_t *parent, const char *filename, int fileline) { return (mempool_t *)&blocks; }
void _Mem_FreePool(mempool_t **pool, const char *filename, int fileline)
{
	while (blocks.next != &blocks)
		_Mem_Free(blocks.next + 1, "", 0);
	*pool = NULL;
}

// ---- files: "fake<number>" with some extensions exist, their contents are the number; or real ones
static qbool use_real;
unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet_, fs_offset_t *filesizepointer)
{
	unsigned char *data = NULL;
	out("load %s\n", path);
	if (use_real)
	{
		FILE *file = fopen(path, "rb");
		long size;
		if (!file)
			return NULL;
		fseek(file, 0, SEEK_END);
		size = ftell(file);
		rewind(file);
		data = (unsigned char *)_Mem_Alloc(pool, NULL, size, 16, "", 0);
		if (fread(data, 1, size, file) != (size_t)size)
			abort();
		fclose(file);
		*filesizepointer = size;
	}
	else if (!strncmp(path, "fake", 4))
	{
		int number = atoi(path + 4);
		const char *ext = strchr(path, '.');
		static const char *const exts[] = {"", ".ttf", ".otf", ".pfb"};
		if (strcmp(ext ? ext : "", exts[number % 4]) && (!ext || strcmp(ext, ".afm") || number % 8 != 3))
			return NULL;
		data = (unsigned char *)_Mem_Alloc(pool, NULL, 8, 16, "", 0);
		memcpy(data, &number, 4);
		*filesizepointer = 8;
	}
	return data;
}
const char *FS_FileExists(const char *filename) { out("exists %s\n", filename); return strstr(filename, "picture.png") ? filename : NULL; }

// ---- textures
struct cachepic_s { char name[MAX_QPATH]; qbool loaded; };
static cachepic_t pics[4096];
static int numpics;
static qbool texturesfail;
cachepic_t *Draw_NewPic(const char *picname, int width, int height, unsigned char *pixels, textype_t textype, int texflags)
{
	int i;
	unsigned long long h = quiet ? 0 : hashdata(pixels, (size_t)width * height * 4);
	for (i = 0; i < numpics && strcmp(pics[i].name, picname); i++)
		;
	if (i == numpics)
	{
		if (++numpics > 4096)
			abort();
		strcpy(pics[i].name, picname);
	}
	pics[i].loaded = !(texturesfail && h % 9 == 0);
	out("pic %i %s %i %i %i %x %016llx\n", i, picname, width, height, (int)textype, texflags, h);
	return &pics[i];
}
qbool Draw_IsPicLoaded(cachepic_t *pic) { return pic->loaded; }
const char *Draw_GetPicName(cachepic_t *pic) { return pic ? pic->name : ""; }

// ---- a FreeType whose fonts are random, but always the same for a font, size and glyph
#define HAS(face, bit) ((face)->number >> (bit) & 1)
enum { MANYKERNED = 5, FAILING, BIG, BADMODES, SMALLONLY, TALL, KERNED, FEWGLYPHS };
typedef struct
{
	FT_FaceRec rec; // first
	FT_GlyphSlotRec slot;
	FT_SizeRec size;
	int number;
	int pixels;
	unsigned ch;
	unsigned char *bitmap;
}
fakeface_t;
static qbool hostileglyphs;
static FT_Error fake_init(FT_Library *lib) { *lib = (FT_Library)&blocks; return 0; }
static FT_Error fake_done(FT_Library lib) { return 0; }
static FT_Error fake_newface(FT_Library lib, const FT_Byte *data, FT_Long size, FT_Long index, FT_Face *out_)
{
	fakeface_t *face;
	int number;
	memcpy(&number, data, 4);
	out("newface %i %i %i\n", number, (int)size, (int)index);
	if (index > 1 || number % 13 == 5)
		return 2;
	face = (fakeface_t *)calloc(1, sizeof(fakeface_t));
	face->number = number + (int)index * 100000;
	face->rec.glyph = &face->slot;
	face->rec.size = &face->size;
	face->rec.face_flags = HAS(face, KERNED) ? FT_FACE_FLAG_KERNING | FT_FACE_FLAG_SFNT : ~FT_FACE_FLAG_KERNING;
	*out_ = &face->rec;
	return 0;
}
static FT_Error fake_doneface(FT_Face face_)
{
	fakeface_t *face = (fakeface_t *)face_;
	out("doneface %i\n", face->number);
	free(face->bitmap);
	free(face);
	return 0;
}
static FT_Error fake_setsize(FT_Face face_, FT_F26Dot6 w, FT_F26Dot6 h, FT_UInt xres, FT_UInt yres)
{
	fakeface_t *face = (fakeface_t *)face_;
	if (!face || w != h || w % 64 || xres != 72 || yres != 72)
		return 1;
	if (HAS(face, SMALLONLY) && h > 14 * 64)
		return 3;
	face->pixels = (int)(h / 64);
	face->size.metrics.height = HAS(face, TALL) ? h * 13 / 10 : h;
	return 0;
}
static FT_UInt fake_charindex(FT_Face face_, FT_ULong ch)
{
	fakeface_t *face = (fakeface_t *)face_;
	if (!face)
		return 0;
	face->ch = (unsigned)ch;
	if (ch < 32 || (ch >= 127 && ch < 160) || hash3(face->number, (unsigned)ch, 1) % 8 < (HAS(face, FEWGLYPHS) ? 5 : 1))
		return 0;
	// some characters share a glyph
	return hash3(face->number, (unsigned)(ch % 40 == 0 ? 65 : ch), 2) % 60000 + 1;
}
static FT_Error fake_loadglyph(FT_Face face_, FT_UInt glyph, FT_Int32 flags)
{
	fakeface_t *face = (fakeface_t *)face_;
	FT_GlyphSlot s;
	FT_Bitmap *b;
	unsigned long long keep = rngstate;
	int i, size, limit, kind;
	if (!face)
		return 1;
	out("glyph %i %u %x at %i\n", face->number, glyph, flags, face->pixels);
	if (HAS(face, FAILING) && hash3(face->number, glyph, 3) % 30 == 0)
		return 4;
	rngstate = hash3(face->number, glyph, face->pixels * 16 + (flags >> 16));
	rnd();
	s = &face->slot;
	b = &s->bitmap;
	limit = face->pixels + 2;
	b->width = n(limit);
	b->rows = n(limit);
	if (chance(10))
		b->width = b->rows = 0;
	// Beyond the cell, but not beyond the map: past that the C would write outside of it. So only in the upper half.
	if (HAS(face, BIG) && face->ch < 0x3400 && face->ch % 256 < 128 && chance(6))
	{
		b->width = n(face->pixels * 5);
		b->rows = n(face->pixels * 5);
	}
	if (hostileglyphs && chance(3))
	{
		b->width = n(chance(4) ? 5000 : 300);
		b->rows = n(chance(4) ? 3000 : 300);
	}
	kind = flags & FT_LOAD_MONOCHROME ? 1 : chance(12) ? 3 + n(2) : 2;
	if (HAS(face, BADMODES) && chance(200))
		kind = (int []){0, 5, 7, 100}[n(4)];
	b->pixel_mode = (char)kind;
	b->pitch = kind == 1 ? (b->width + 7) / 8 : kind == 3 ? (b->width + 3) / 4 : kind == 4 ? (b->width + 1) / 2 : b->width;
	if (kind == 1 ? chance(2) : chance(8))
		b->pitch += n(3);
	size = b->pitch * b->rows;
	free(face->bitmap);
	b->buffer = face->bitmap = (unsigned char *)malloc(size + 1);
	kind = n(4);
	for (i = 0; i < size; i++)
		face->bitmap[i] = kind == 0 ? 255 : kind == 1 ? rnd() : chance(3) ? rnd() : chance(2) ? 255 : 0;
	s->bitmap_left = n(9) - 3;
	s->bitmap_top = n(face->pixels + 6) - 3;
	s->advance.x = n(face->pixels * 64 + 1) - (chance(20) ? 200 : 0);
	s->metrics.horiBearingX = n(400) - 100;
	rngstate = keep;
	return 0;
}
static FT_Error fake_kerning(FT_Face face_, FT_UInt left, FT_UInt right, FT_UInt mode, FT_Vector *v)
{
	fakeface_t *face = (fakeface_t *)face_;
	unsigned h;
	if (!face || mode != FT_KERNING_DEFAULT)
		return 1;
	h = hash3(face->number + face->pixels, left, right);
	v->x = h % 4 == 0 || HAS(face, MANYKERNED) ? (int)(h >> 8) % 400 - 200 : 0;
	v->y = h % 32 == 0 ? (int)(h >> 20) % 400 - 200 : 0;
	return h % 50 == 1;
}
static FT_Error fake_attach(FT_Face face_, FT_Open_Args *args)
{
	out("attach %i %i %i %i\n", ((fakeface_t *)face_)->number, (int)args->flags, *(const int *)args->memory_base, (int)args->memory_size);
	return ((fakeface_t *)face_)->number % 3 == 0;
}

static void *freetype(void)
{
#ifndef WIN32
	void *lib = dlopen("libfreetype.so.6", RTLD_LAZY | RTLD_LOCAL);
	return lib ? lib : dlopen("libfreetype.dylib", RTLD_LAZY | RTLD_LOCAL);
#else
	return NULL;
#endif
}
qbool has_freetype(void) { return freetype() != NULL; }
qbool Sys_LoadDependency(const char **dllnames, dllhandle_t *handle, const dllfunction_t *fcts)
{
	static const struct { const char *name; void *function; } fakes[] = {
		{"FT_Init_FreeType", (void *)fake_init}, {"FT_Done_FreeType", (void *)fake_done}, {"FT_New_Memory_Face", (void *)fake_newface},
		{"FT_Done_Face", (void *)fake_doneface}, {"FT_Set_Char_Size", (void *)fake_setsize}, {"FT_Load_Glyph", (void *)fake_loadglyph},
		{"FT_Get_Char_Index", (void *)fake_charindex}, {"FT_Get_Kerning", (void *)fake_kerning}, {"FT_Attach_Stream", (void *)fake_attach},
	};
	int i;
	*handle = use_real ? (dllhandle_t)freetype() : (dllhandle_t)&blocks;
	for (; fcts->name; fcts++)
	{
		*fcts->funcvariable = NULL;
#ifndef WIN32
		if (use_real && !(*fcts->funcvariable = dlsym((void *)*handle, fcts->name)))
			abort();
#endif
		for (i = 0; !use_real && i < (int)(sizeof(fakes) / sizeof(fakes[0])); i++)
			if (!strcmp(fakes[i].name, fcts->name))
				*fcts->funcvariable = fakes[i].function;
	}
	return true;
}
void Sys_FreeLibrary(dllhandle_t *handle) { *handle = NULL; }

viddef_t vid;
cvar_t vid_height, vid_conwidth, vid_conheight;

//@ENGINE
// ---- drivers
static void setint(cvar_t *c, int i) { c->integer = i; c->value = i; }
static void setfloat(cvar_t *c, float v) { c->value = v; c->integer = (int)v; }

static int mapindex(const ft2_font_map_t *list, const ft2_font_map_t *map)
{
	int i;
	for (i = 0; list; list = list->next, i++)
		if (list == map)
			return i;
	return -1;
}

static void dumpmap(const ft2_font_map_t *m, const char *kind)
{
	int i;
	unsigned h = 0;
	// the bool's padding isn't set
	for (i = 0; i < FONT_CHARS_PER_MAP; i++)
		h = (h ^ m->glyphs[i].image) * 16777619 + (unsigned)hashdata(&m->glyphs[i].txmin, 40);
	out(" %s %x size %x %x cell %i pic %s static %i glyphs %x chars %llx sf %a %a\n", kind, m->start, bits(m->size), bits(m->intSize), m->glyphSize, m->pic ? m->pic->name : "-", m->static_tex, h, hashdata(m->glyphchars, sizeof(m->glyphchars)), m->sfx, m->sfy);
	if (m->kerning)
		out("  kerning %llx %llx\n", hashdata(m->kerning->kerning, sizeof(m->kerning->kerning)), hashdata(m->kerning->nonzero, sizeof(m->kerning->nonzero)));
}

static void dumpfont(const ft2_font_t *font, qbool main)
{
	int i, k;
	const ft2_font_map_t *m;
	// not the size FreeType is set to: the port doesn't set it for kerning it remembers
	out("%s %.64s kerning %i image %i face %i data %i attachments %i\n", main ? "font" : "fallback", font->name, font->has_kerning, font->image_font, font->face != NULL, font->data != NULL, (int)font->attachmentcount);
	for (i = 0; i < MAX_FONT_SIZES; i++)
	{
		for (m = font->font_maps[i]; m; m = m->next)
			dumpmap(m, "map");
		if (font->font_maps[i] && font->font_maps[i]->incmap)
		{
			const font_incmap_t *inc = font->font_maps[i]->incmap;
			size_t size = (size_t)inc->fontmap->glyphSize * inc->fontmap->glyphSize * 4;
			out(" incmaps %i %x merged %i %i\n", inc->charcount, inc->newmap_start, inc->tier1_merged, inc->tier2_merged);
			for (k = 0; k < 16; k++)
				out(" %llx %llx", inc->data_tier1[k] ? hashdata(inc->data_tier1[k], size) : 0, inc->data_tier2[k] ? hashdata(inc->data_tier2[k], size * 16) : 0);
			out("\n");
			for (m = inc->fontmap; m; m = m->next)
				dumpmap(m, "incmap");
		}
	}
	if (font->next)
		dumpfont(font->next, false);
}

static void unload(dp_font_t *d)
{
	if (d->ft2)
	{
		Font_UnloadFont(d->ft2);
		Mem_Free(d->ft2);
		d->ft2 = NULL;
	}
}

static int fontnumber(void) { return n(8192); }
static void fontname(char *name, int size)
{
	if (chance(12))
		snprintf(name, size, "%s", (const char *[]){"none", "gfx/picture", "", "a/very/long/name/that/does/not/fit/in/the/sixty-four/characters/of/a/font's/name/but/exists"}[n(4)]);
	else if (chance(60))
	{
		memset(name, 'x', size - 1);
		name[size - 1 - n(6)] = 0;
	}
	else
		snprintf(name, size, "fake%i%s", fontnumber(), chance(12) ? "_with_a_name_that_is_longer_than_the_sixty-three_characters_of_a_font" : "");
}
static float radius(void) { static const float usual[] = {0, 1, 0, 1, 2, 0.5f, -1, 8, 20}; return chance(2) ? usual[n(5)] : chance(4) ? usual[n(9)] : f(-1, 4); }

static void loadfont(dp_font_t *d, int maxsize)
{
	char name[MAX_QPATH];
	int i, sizes = 1 + n(4);
	unload(d);
	d->settings.antialias = !chance(4);
	d->settings.hinting = n(5) - 1;
	d->settings.blur = chance(2) ? radius() : 0;
	d->settings.outline = chance(2) ? radius() : 0;
	d->settings.shadowx = chance(4) ? radius() : 0;
	d->settings.shadowy = chance(4) ? -radius() : 0;
	d->settings.shadowz = chance(6) ? radius() : 0;
	d->req_face = chance(5) ? n(4) - 1 : 0;
	for (i = 0; i < MAX_FONT_SIZES; i++)
		d->req_sizes[i] = i >= sizes ? -1 : chance(10) ? 0 : chance(8) ? f(0, 3) : chance(2) ? 4 + n(maxsize - 4) : f(4, maxsize);
	for (i = 0; i < MAX_FONT_FALLBACKS; i++)
	{
		d->fallbacks[i][0] = 0;
		if (chance(2))
			fontname(d->fallbacks[i], MAX_QPATH);
		d->fallback_faces[i] = chance(8);
	}
	fontname(name, MAX_QPATH);
	out("result %i\n", Font_LoadFont(name, d));
}

static int character(void)
{
	switch (n(12))
	{
	case 0: case 1: case 2: return n(256);
	case 3: return 0x400 + n(256);
	case 4: return 256 + n(0x500);
	case 5: return (const int []){0x33ff, 0x3400, 0x4dbf, 0x4dc0, 0x9fff, 0xa000, 0xd7af, 0xd7b0, 0xe000, 0xf8ff, 0xf900, 0xffff, 0x10000, 0x10ffff, 0x110000, 255, 256, 0x3ff}[n(18)];
	case 6: return 0x2000 + n(0x100);
	default: return 0x4e00 + n(400);
	}
}

static float number(void) { static const float odd[] = {0, -0.0f, -1, -20, 1e9f, INFINITY, NAN, 12}; return chance(8) ? odd[n(8)] : f(0, 40); }

static void operation(void)
{
	dp_font_t *d = &dp_fonts.f[n(dp_fonts.maxsize)];
	ft2_font_t *font = d->ft2;
	ft2_font_map_t *map = NULL;
	int index = n(chance(10) ? 18 : 4) - (chance(20) ? 1 : 0), mapch = -1, i;
	float w = number(), h = number(), x = 7, y = 7;
	if (chance(40))
	{
		vid.mode.width = 320 + n(3000);
		vid.mode.height = chance(20) ? 0 : 240 + n(2000);
		setfloat(&vid_height, 200 + n(1000));
		setfloat(&vid_conwidth, chance(2) ? vid.mode.width : f(320, 2000));
		setfloat(&vid_conheight, chance(2) && vid.mode.height ? vid.mode.height : f(200, 1200));
		setfloat(&r_font_size_snapping, (const float []){0, 1, 1, 4, 1000}[n(5)]);
		setint(&r_font_kerning, !chance(5));
		setint(&r_font_compress, chance(4));
		setint(&r_font_nonpoweroftwo, !chance(4));
		setint(&r_font_disable_incmaps, chance(5) ? 1 + n(2) : 0);
		setint(&developer_font, chance(12));
	}
	out("size %x snap %x\n", bits(Font_VirtualToRealSize(w)), bits(Font_SnapTo(h, 1 / (w + 1))));
	if (!font)
		return;
	i = Font_IndexForSize(font, h, chance(3) ? NULL : &w, chance(3) ? NULL : &h);
	out("index %i %x %x\n", i, bits(w), bits(h));
	if (!Font_MapForIndex(font, index))
		index = i;
	for (i = n(12); i >= 0; i--)
	{
		int left = character(), ch = character();
		qbool ok;
		if (ch >= 256 && !Font_MapForIndex(font, index))
			continue; // the C crashes
		ok = Font_GetMapForChar(font, index, ch, &map, &mapch);
		// what is found is always in the list of the map's size, so the map's name and glyph say enough
		out("char %x: %i %i start %x", ch, ok, mapch, map ? map->start : -1);
		if (ok && map)
			out(" %s glyph %x %llx in %i", map->pic ? map->pic->name : "-", map->glyphs[mapch].image, hashdata(&map->glyphs[mapch].txmin, 40), mapindex(font->font_maps[index], map));
		out("\nkerning %x %x: %i", left, ch, Font_GetKerningForMap(font, index, w, h, left, ch, &x, chance(4) ? NULL : &y));
		out(" %x %x\n", bits(x), bits(y));
	}
	if (chance(10))
	{
		out("kerning at %x: %i", bits(h), Font_GetKerningForSize(font, w, h, character(), character(), &x, &y));
		out(" %x %x\n", bits(x), bits(y));
	}
	if (chance(60) && Font_MapForIndex(font, index))
	{
		i = 256 + n(0x500);
		map = FontMap_FindForChar(Font_MapForIndex(font, index), i);
		out("find %x: %x\n", i, map ? map->start : -1);
		out("legacy load %i", Font_LoadMapForIndex(font, index, i, &map));
		out(" %x\n", map ? map->start : -1);
	}
}

static void setup(int count)
{
	int i;
	if (!dp_fonts.f)
		dp_fonts.f = (dp_font_t *)calloc(4, sizeof(dp_font_t));
	dp_fonts.maxsize = count;
	numpics = 0;
	memset(pics, 0, sizeof(pics));
	badblocks = 0;
	loglen = 0;
	vid.mode.width = 1024;
	vid.mode.height = 768;
	setfloat(&vid_height, 768);
	setfloat(&vid_conwidth, 1024);
	setfloat(&vid_conheight, 768);
	setfloat(&r_font_size_snapping, 1);
	setint(&r_font_kerning, 1);
	setint(&r_font_nonpoweroftwo, 1);
	setint(&r_font_compress, 0);
	setint(&r_font_disable_incmaps, 0);
	setint(&developer_font, 0);
	setint(&r_font_disable_freetype, 0);
	for (i = 0; i < count; i++)
		if (dp_fonts.f[i].ft2)
			abort();
	font_start();
}

static void finish(void)
{
	int i;
	for (i = 0; i < dp_fonts.maxsize; i++)
		if (dp_fonts.f[i].ft2)
			dumpfont(dp_fonts.f[i].ft2, true);
	font_shutdown();
	out("damaged blocks %i\n", badblocks);
}

/// random fonts and `ops` random calls; the log has all calls into the engine, all results and all maps
void run(unsigned long long seed, int ops)
{
	int i;
	rngstate = seed;
	quiet = use_real = hostileglyphs = false;
	setup(1 + n(3));
	texturesfail = chance(8);
	if (seed % 50 == 49)
		setint(&r_font_disable_freetype, 1);
	for (i = 0; i < dp_fonts.maxsize; i++)
		loadfont(&dp_fonts.f[i], 28);
	for (i = 0; i < ops; i++)
	{
		if (chance(300))
			loadfont(&dp_fonts.f[n(dp_fonts.maxsize)], 28);
		if (chance(1000))
		{
			font_shutdown();
			font_start();
		}
		operation();
	}
	// more than two full incremental maps of one size
	for (i = 0; ops > 1000 && i < 600 && dp_fonts.f[0].ft2 && Font_MapForIndex(dp_fonts.f[0].ft2, 0); i++)
	{
		ft2_font_map_t *map = NULL;
		int mapch = -1, ch = 0x5000 + i * 7 % 600;
		qbool ok = Font_GetMapForChar(dp_fonts.f[0].ft2, 0, ch, &map, &mapch);
		out("fill %x: %i %i %x %s\n", ch, ok, mapch, map ? map->start : -1, map && map->pic ? map->pic->name : "-");
	}
	finish();
}

/// Glyphs of any size anywhere: returns how many memory blocks were written past their end. Only for the port.
int hostile(unsigned long long seed)
{
	int i, mapch;
	ft2_font_map_t *map;
	dp_font_t *d;
	quiet = true;
	use_real = false;
	rngstate = seed;
	setup(1);
	hostileglyphs = true;
	texturesfail = false;
	d = dp_fonts.f;
	loadfont(d, 20);
	for (i = 0; d->ft2 && i < 40; i++)
	{
		map = ft2_oldstyle_map;
		if (Font_GetMapForChar(d->ft2, n(18) - 1, character(), &map, &mapch) ? map && !(mapch >= 0 && mapch < 256) : map != NULL)
			badblocks += 1000;
		Font_GetKerningForMap(d->ft2, 0, 8, 8, character() - 300, character() - 300, NULL, NULL);
	}
	// sizes whose map is over 2 GB
	d->req_sizes[0] = 990;
	d->req_sizes[1] = -1;
	font_shutdown();
	font_start();
	if (d->ft2 || Font_LoadFont("fake1024", d))
		badblocks += 10000;
	font_shutdown();
	return badblocks;
}

/// a font file through the system's FreeType
void real_font(const char *path, const char *fallback, unsigned long long seed)
{
	static const float radii[] = {0, 1, 0, 1, 2};
	dp_font_t *d;
	int i;
	quiet = hostileglyphs = texturesfail = false;
	use_real = true;
	rngstate = seed;
	setup(1);
	d = dp_fonts.f;
	memset(d, 0, sizeof(*d));
	d->settings.antialias = seed % 5 != 4;
	d->settings.hinting = n(4);
	d->settings.outline = radii[n(5)];
	d->settings.blur = radii[n(5)];
	d->settings.shadowx = chance(4);
	for (i = 0; i < MAX_FONT_SIZES; i++)
		d->req_sizes[i] = i < 3 ? 8 + n(24) : -1;
	snprintf(d->fallbacks[0], MAX_QPATH, "%s", fallback);
	out("result %i\n", Font_LoadFont(path, d));
	for (i = 0; i < 300; i++)
		operation();
	finish();
}

/// text of some script: `count` characters looked up with their kerning, `rounds` times
float bench_text(int first, int range, int rounds)
{
	ft2_font_t *font = dp_fonts.f[0].ft2;
	ft2_font_map_t *map;
	float x, sum = 0;
	int i, r, mapch, prev = first;
	rngstate = 1;
	for (r = 0; r < rounds; r++)
		for (i = 0; i < 100; i++)
		{
			int ch = first + n(range);
			Font_GetMapForChar(font, 0, ch, &map, &mapch);
			if (Font_GetKerningForMap(font, 0, 12, 12, prev, ch, &x, NULL))
				sum += x;
			sum += map->glyphs[mapch].advance_x;
			prev = ch;
		}
	return sum;
}

/// loads a real font, or with an empty path the made-up one
void bench_setup(const char *path, float size, float outline, float blur)
{
	dp_font_t *d;
	int i;
	quiet = true;
	texturesfail = hostileglyphs = false;
	use_real = path[0] != 0;
	if (dp_fonts.f)
		unload(dp_fonts.f);
	if (font_mempool)
		font_shutdown();
	setup(1);
	d = dp_fonts.f;
	memset(d, 0, sizeof(*d));
	d->settings.antialias = 1;
	d->settings.hinting = 3;
	d->settings.outline = outline;
	d->settings.blur = blur;
	for (i = 0; i < MAX_FONT_SIZES; i++)
		d->req_sizes[i] = i ? -1 : size;
	if (!Font_LoadFont(path[0] ? path : "fake2048", d))
		abort();
}

/// renders a map of 256 characters `rounds` times
void bench_load(int rounds)
{
	ft2_font_map_t *map;
	while (rounds--)
		Font_LoadMapForIndex(dp_fonts.f[0].ft2, 0, 0x400, &map);
}
