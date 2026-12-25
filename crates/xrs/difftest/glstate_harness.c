// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Compiled once by difftest/glstate.rs, after glstate_harness.h: a GL that remembers its state and contents, with one
// context for each side, and the engine around gl_backend.c and gl_textures.c.

typedef struct
{
	int width, height, depth, internalformat, format, type, compressed;
	size_t size;
	unsigned char *data; // NULL: undefined contents
	uint64_t hash;
}
level_t;

typedef struct
{
	int target; // 0: name is free or never bound
	qbool alive;
	int params[9];
	level_t levels[6][16];
}
texture_t_;

typedef struct
{
	qbool alive;
	size_t size;
	unsigned char *data;
}
buffer_t;

typedef struct
{
	int enabled, components, type, normalized, stride;
	unsigned int buffer;
	const void *pointer;
}
attrib_t;

#define FAKETEXTURES 512
#define FAKEBUFFERS 256

typedef struct
{
	texture_t_ *textures;
	buffer_t buffers[FAKEBUFFERS];
	int numfbos, numrenderbuffers;
	uint64_t fbohash[64];
	unsigned int bound[33][3], arraybuffer, elementbuffer, uniformbuffer, packbuffer, fbo, readfbo;
	int stencil, stencilmask, stencilop[3], stencilfunc[3], clearstencil;
	int errors, numshaders, numfences;
	int unit;
	attrib_t attribs[10];
	float color[4];
	int viewport[4], scissor[4], blendfunc[4], blendequation, hint, unpack, pack;
	int depthfunc, depthmask, colormask, cullface;
	float polygonoffset[2], clearcolor[4];
	double depthrange[2], cleardepth;
	qbool blend, cull, depthtest, scissortest, polygonoffsetfill, a2c;
}
gl_t;

typedef struct
{
	unsigned int calls[128];
	event_t *events;
	int numevents;
	gl_t gl;
	uint64_t rng;
	int live, leaked;
}
side_t;

static side_t sides[2], *cur = sides;
static const char *callnames[128];
static int numcallnames;
static int currentop;
static qbool bookkeeping = true; // off for the benchmark

#define MAXEVENTS 400000
#define COUNT(name) { static int id = -1; if (id < 0) id = callid(name); cur->calls[id]++; }

static int callid(const char *name)
{
	int i;
	for (i = 0;i < numcallnames;i++)
		if (!strcmp(callnames[i], name))
			return i;
	callnames[numcallnames] = name;
	return numcallnames++;
}

jmp_buf glstate_jmp;
unsigned char glstate_data[GLSTATE_DATASIZE];
unsigned int glstate_palette[2][256];

uint64_t glstate_hash(uint64_t h, const void *data, size_t size)
{
	const unsigned char *p = (const unsigned char *)data;
	uint64_t v;
	for (;size >= 8;size -= 8, p += 8)
	{
		memcpy(&v, p, 8);
		h = (h ^ v) * 0x9E3779B97F4A7C15ull;
		h ^= h >> 29;
	}
	v = size;
	memcpy(&v, p, size);
	h = (h ^ v ^ (uint64_t)size << 56) * 0x9E3779B97F4A7C15ull;
	return h ^ h >> 32;
}

/// any NaN is like any other, and the bits of all other floats count
uint64_t glstate_hashf(uint64_t h, const float *f, int n)
{
	int i;
	for (i = 0;i < n;i++)
	{
		float v = f[i] != f[i] ? 0.0f / 0.0f : f[i];
		int bits;
		memcpy(&bits, &v, 4);
		if (v != v) bits = 0x7fc00000;
		h = glstate_hash(h, &bits, 4);
	}
	return h;
}

static event_t *newevent(const char *what)
{
	event_t *e;
	if (cur->numevents == MAXEVENTS) abort();
	e = cur->events + cur->numevents++;
	memset(e, 0, sizeof(*e));
	e->what = what;
	e->op = currentop;
	return e;
}

void glstate_log(const char *what, uint64_t value)
{
	newevent(what)->fields[0] = value;
}

unsigned int glstate_rnd(unsigned int n)
{
	cur->rng ^= cur->rng << 13;
	cur->rng ^= cur->rng >> 7;
	cur->rng ^= cur->rng << 17;
	return (unsigned int)((cur->rng >> 20) % n);
}

void glstate_op(int op)
{
	currentop = op;
}

// ---- GL ----

static int target2d(GLenum target)
{
	switch(target)
	{
	case GL_TEXTURE_2D: return 0;
	case GL_TEXTURE_3D: return 1;
	default: return 2;
	}
}

static texture_t_ *boundtexture(GLenum target)
{
	return cur->gl.textures + cur->gl.bound[cur->gl.unit][target2d(target)];
}

static size_t pixelsize(int format, int type)
{
	int components = format == GL_RGBA || format == GL_BGRA ? 4 : 1;
	switch(type)
	{
	case GL_UNSIGNED_BYTE: return components;
	case GL_HALF_FLOAT: return components * 2;
	case GL_FLOAT: return components * 4;
	case GL_UNSIGNED_SHORT: return components * 2;
	default: return 4;
	}
}

static void rehash(level_t *l)
{
	int v[8] = {l->width, l->height, l->depth, l->internalformat, l->format, l->type, l->compressed, (int)l->size};
	l->hash = glstate_hash(1, v, sizeof(v));
	if (l->data)
		l->hash = glstate_hash(l->hash, l->data, l->size);
}

static void setlevel(GLenum target, int level, int internalformat, int width, int height, int depth, int format, int type, int compressed, size_t size, const void *data)
{
	int side = target >= GL_TEXTURE_CUBE_MAP_POSITIVE_X && target < GL_TEXTURE_CUBE_MAP_POSITIVE_X + 6 ? target - GL_TEXTURE_CUBE_MAP_POSITIVE_X : 0;
	level_t *l = &boundtexture(target)->levels[side][level];
	if (level >= 16) abort();
	l->width = width;l->height = height;l->depth = depth;
	l->internalformat = internalformat;l->format = format;l->type = type;l->compressed = compressed;
	l->size = size;
	free(l->data);
	l->data = NULL;
	if (data)
	{
		l->data = (unsigned char *)malloc(size + 1);
		memcpy(l->data, data, size);
	}
	rehash(l);
	newevent("teximage")->fields[0] = l->hash ^ level * 77 ^ side * 1313 ^ (uint64_t)cur->gl.bound[cur->gl.unit][target2d(target)] << 40;
}

static uint64_t texturehash(const texture_t_ *t)
{
	int side, level;
	uint64_t h = glstate_hash(t->target, t->params, sizeof(t->params));
	for (side = 0;side < 6;side++)
		for (level = 0;level < 16;level++)
			if (t->levels[side][level].width)
				h = glstate_hash(h + side * 16 + level, &t->levels[side][level].hash, 8);
	return h;
}

/// everything that has an effect on drawing or clearing, by group
static void effective(event_t *e, qbool drawing)
{
	gl_t *g = &cur->gl;
	int i, j;
	uint64_t h;
	if (g->stencil) e->fields[4] = glstate_hash(glstate_hash(1, g->stencilop, 12), g->stencilfunc, 12);
	if (g->scissortest) e->fields[1] = glstate_hash(1, g->scissor, 16);
	e->fields[4] = glstate_hash(glstate_hash(e->fields[4], &g->colormask, 4), &g->stencilmask, 4);
	e->fields[9] = glstate_hash(e->fields[9], &g->fbo, 4);
	e->fields[3] = glstate_hash(1, &g->depthmask, 4);
	if (!drawing)
		return;
	e->fields[0] = glstate_hash(1, g->viewport, 16);
	if (g->blend) e->fields[2] = glstate_hash(1, g->blendfunc, 16) + g->blendequation;
	{
		int v[2] = {g->depthtest, g->depthfunc};
		e->fields[3] = glstate_hash(glstate_hash(e->fields[3], v, 8), g->depthrange, 16);
	}
	{
		int v[4] = {g->cull, g->cullface, g->a2c, g->polygonoffsetfill};
		e->fields[4] = glstate_hash(glstate_hash(e->fields[4], v, 16), g->polygonoffset, 8);
	}
	e->fields[5] = glstate_hash(1, g->bound, sizeof(g->bound));
	for (h = 0, i = 0;i < 33;i++)
		for (j = 0;j < 3;j++)
			if (g->bound[i][j])
			{
				uint64_t t = texturehash(g->textures + g->bound[i][j]);
				h = glstate_hash(h, &t, 8);
			}
	e->fields[6] = h;
	for (h = 0, i = 0;i < 10;i++)
		if (g->attribs[i].enabled)
			h = glstate_hash(h + i, &g->attribs[i], sizeof(g->attribs[i]));
	e->fields[7] = h;
	if (!g->attribs[1].enabled) e->fields[8] = glstate_hashf(1, g->color, 4);
}

static void GLAPIENTRY fake_qglViewport(GLint x, GLint y, GLsizei w, GLsizei h) { COUNT("glViewport") Vector4Set(cur->gl.viewport, x, y, w, h); }
static void GLAPIENTRY fake_qglScissor(GLint x, GLint y, GLsizei w, GLsizei h) { COUNT("glScissor") Vector4Set(cur->gl.scissor, x, y, w, h); }
static void GLAPIENTRY fake_qglBlendFunc(GLenum s, GLenum d) { COUNT("glBlendFunc") Vector4Set(cur->gl.blendfunc, s, d, s, d); }
static void GLAPIENTRY fake_qglBlendFuncSeparate(GLenum s, GLenum d, GLenum sa, GLenum da) { COUNT("glBlendFunc") Vector4Set(cur->gl.blendfunc, s, d, sa, da); }
static void GLAPIENTRY fake_qglBlendEquation(GLenum e) { COUNT("glBlendEquation") cur->gl.blendequation = e; }
static void capability(GLenum cap, qbool on)
{
	COUNT("glEnable/glDisable")
	switch(cap)
	{
	case GL_BLEND: cur->gl.blend = on; break;
	case GL_CULL_FACE: cur->gl.cull = on; break;
	case GL_DEPTH_TEST: cur->gl.depthtest = on; break;
	case GL_SCISSOR_TEST: cur->gl.scissortest = on; break;
	case GL_POLYGON_OFFSET_FILL: cur->gl.polygonoffsetfill = on; break;
	case GL_SAMPLE_ALPHA_TO_COVERAGE: cur->gl.a2c = on; break;
	case GL_STENCIL_TEST: cur->gl.stencil = on; break;
	default: glstate_log("glEnable", cap * 2 + on);
	}
}
static void GLAPIENTRY fake_qglEnable(GLenum cap) { capability(cap, true); }
static void GLAPIENTRY fake_qglDisable(GLenum cap) { capability(cap, false); }
static void GLAPIENTRY fake_qglDepthFunc(GLenum f) { COUNT("glDepthFunc") cur->gl.depthfunc = f; }
static void GLAPIENTRY fake_qglDepthMask(GLboolean f) { COUNT("glDepthMask") cur->gl.depthmask = f; }
static void GLAPIENTRY fake_qglDepthRange(GLclampd a, GLclampd b) { COUNT("glDepthRange") cur->gl.depthrange[0] = a; cur->gl.depthrange[1] = b; }
static void GLAPIENTRY fake_qglColorMask(GLboolean r, GLboolean g, GLboolean b, GLboolean a) { COUNT("glColorMask") cur->gl.colormask = r << 3 | g << 2 | b << 1 | a; }
static void GLAPIENTRY fake_qglCullFace(GLenum f) { COUNT("glCullFace") cur->gl.cullface = f; }
static void GLAPIENTRY fake_qglPolygonOffset(GLfloat a, GLfloat b) { COUNT("glPolygonOffset") cur->gl.polygonoffset[0] = a; cur->gl.polygonoffset[1] = b; }
static void GLAPIENTRY fake_qglHint(GLenum target, GLenum mode) { COUNT("glHint") cur->gl.hint = mode; }
static void GLAPIENTRY fake_qglPixelStorei(GLenum p, GLint v) { COUNT("glPixelStorei") if (p == GL_UNPACK_ALIGNMENT) cur->gl.unpack = v; else cur->gl.pack = v; }

static void GLAPIENTRY fake_qglActiveTexture(GLenum t) { COUNT("glActiveTexture") cur->gl.unit = t - GL_TEXTURE0; if (cur->gl.unit < 0 || cur->gl.unit > 32) abort(); }
static void GLAPIENTRY fake_qglGenTextures(GLsizei n, GLuint *names)
{
	int i;
	COUNT("glGenTextures")
	for (i = 1;cur->gl.textures[i].alive;i++)
		if (i == FAKETEXTURES - 2) abort();
	cur->gl.textures[i].alive = true;
	*names = i;
}
static void freetexture(texture_t_ *t)
{
	int i, j;
	for (i = 0;i < 6;i++)
		for (j = 0;j < 16;j++)
			free(t->levels[i][j].data);
	memset(t, 0, sizeof(*t));
}
static void GLAPIENTRY fake_qglDeleteTextures(GLsizei n, const GLuint *names)
{
	int i, j;
	COUNT("glDeleteTextures")
	if (!*names) return;
	if (!cur->gl.textures[*names].alive) abort();
	freetexture(cur->gl.textures + *names);
	for (i = 0;i < 33;i++)
		for (j = 0;j < 3;j++)
			if (cur->gl.bound[i][j] == *names)
				cur->gl.bound[i][j] = 0;
	glstate_log("delete texture", *names);
}
static void GLAPIENTRY fake_qglBindTexture(GLenum target, GLuint name)
{
	texture_t_ *t = cur->gl.textures + name;
	COUNT("glBindTexture")
	if (name && (!t->alive || (t->target && t->target != (int)target))) glstate_log("invalid glBindTexture", name);
	t->target = name ? target : 0;
	cur->gl.bound[cur->gl.unit][target2d(target)] = name;
}
static void GLAPIENTRY fake_qglTexParameteri(GLenum target, GLenum p, GLint v)
{
	int i;
	COUNT("glTexParameteri")
	switch(p)
	{
	case GL_TEXTURE_MIN_FILTER: i = 0;break;
	case GL_TEXTURE_MAG_FILTER: i = 1;break;
	case GL_TEXTURE_WRAP_S: i = 2;break;
	case GL_TEXTURE_WRAP_T: i = 3;break;
	case GL_TEXTURE_WRAP_R: i = 4;break;
	case GL_TEXTURE_MAX_ANISOTROPY_EXT: i = 5;break;
	case GL_TEXTURE_COMPARE_MODE: i = 6;break;
	case GL_TEXTURE_COMPARE_FUNC: i = 7;break;
	case GL_TEXTURE_MAX_LEVEL: i = 8;break;
	default: abort();
	}
	boundtexture(target)->params[i] = v;
}
static void GLAPIENTRY fake_qglTexImage2D(GLenum target, GLint level, GLint internalformat, GLsizei w, GLsizei h, GLint border, GLenum format, GLenum type, const GLvoid *pixels)
{
	COUNT("glTexImage2D")
	setlevel(target, level, internalformat, w, h, 1, format, type, false, (size_t)w * h * pixelsize(format, type), pixels);
}
static void GLAPIENTRY fake_qglTexImage3D(GLenum target, GLint level, GLenum internalformat, GLsizei w, GLsizei h, GLsizei d, GLint border, GLenum format, GLenum type, const GLvoid *pixels)
{
	COUNT("glTexImage3D")
	setlevel(target, level, internalformat, w, h, d, format, type, false, (size_t)w * h * d * pixelsize(format, type), pixels);
}
static void GLAPIENTRY fake_qglCompressedTexImage2D(GLenum target, GLint level, GLenum internalformat, GLsizei w, GLsizei h, GLint border, GLsizei size, const void *pixels)
{
	COUNT("glCompressedTexImage2D")
	setlevel(target, level, internalformat, w, h, 1, 0, 0, true, size, pixels);
}
static void GLAPIENTRY fake_qglTexSubImage2D(GLenum target, GLint level, GLint x, GLint y, GLsizei w, GLsizei h, GLenum format, GLenum type, const GLvoid *pixels)
{
	level_t *l = &boundtexture(target)->levels[0][level];
	size_t bpp = pixelsize(format, type);
	int j;
	COUNT("glTexSubImage2D")
	if (x < 0 || y < 0 || w < 0 || h < 0 || x + w > l->width || y + h > l->height || bpp * l->width * l->height != l->size)
	{
		glstate_log("invalid glTexSubImage2D", x);
		return;
	}
	if (!l->data)
		l->data = (unsigned char *)calloc(1, l->size + 1);
	for (j = 0;j < h;j++)
		memcpy(l->data + ((y + j) * l->width + x) * bpp, (const unsigned char *)pixels + j * w * bpp, w * bpp);
	rehash(l);
	newevent("texsubimage")->fields[0] = l->hash;
}
static void GLAPIENTRY fake_qglCopyTexSubImage2D(GLenum target, GLint level, GLint tx, GLint ty, GLint x, GLint y, GLsizei w, GLsizei h)
{
	int v[8] = {level, tx, ty, x, y, w, h, cur->gl.fbo};
	level_t *l = &boundtexture(target)->levels[0][level];
	COUNT("glCopyTexSubImage2D")
	l->hash = glstate_hash(l->hash + cur->numevents, v, sizeof(v));
	newevent("copytex")->fields[0] = l->hash;
}
static void GLAPIENTRY fake_qglGetTexLevelParameteriv(GLenum target, GLint level, GLenum p, GLint *out) { *out = boundtexture(target)->levels[0][level].internalformat; }
static void getimage(GLenum target, int level, size_t size, unsigned char *out)
{
	level_t *l = &boundtexture(target)->levels[0][level];
	size_t i;
	uint64_t h = l->hash;
	for (i = 0;i < size;i++)
		out[i] = (unsigned char)((h = h * 6364136223846793005ull + 1) >> 56);
}
static void GLAPIENTRY fake_qglGetTexImage(GLenum target, GLint level, GLenum format, GLenum type, GLvoid *out)
{
	level_t *l = &boundtexture(target)->levels[0][level];
	getimage(target, level, l->width * l->height * 4, (unsigned char *)out);
}
static void GLAPIENTRY fake_qglGetCompressedTexImage(GLenum target, GLint level, void *out)
{
	level_t *l = &boundtexture(target)->levels[0][level];
	int block = l->internalformat == GL_COMPRESSED_RGB_S3TC_DXT1_EXT || l->internalformat == GL_COMPRESSED_RGBA_S3TC_DXT1_EXT ? 8 : 16;
	getimage(target, level, (l->width + 3) / 4 * ((l->height + 3) / 4) * block, (unsigned char *)out);
}

static unsigned int *bufferbinding(GLenum target)
{
	return target == GL_PIXEL_PACK_BUFFER ? &cur->gl.packbuffer : target == GL_ARRAY_BUFFER ? &cur->gl.arraybuffer : target == GL_ELEMENT_ARRAY_BUFFER ? &cur->gl.elementbuffer : &cur->gl.uniformbuffer;
}
static void GLAPIENTRY fake_qglGenBuffers(GLsizei n, GLuint *names)
{
	int i;
	COUNT("glGenBuffers")
	for (;n > 0;n--, names++)
	{
		for (i = 1;cur->gl.buffers[i].alive;i++)
			if (i == FAKEBUFFERS - 2) abort();
		cur->gl.buffers[i].alive = true;
		*names = i;
	}
}
static void GLAPIENTRY fake_qglBindBuffer(GLenum target, GLuint name) { COUNT("glBindBuffer") if (name && !cur->gl.buffers[name].alive) abort(); *bufferbinding(target) = name; }
static void deletebuffer(const GLuint *names)
{
	gl_t *g = &cur->gl;
	buffer_t *b = g->buffers + *names;
	int i;
	COUNT("glDeleteBuffers")
	if (!b->alive) abort();
	free(b->data);
	memset(b, 0, sizeof(*b));
	if (g->arraybuffer == *names) g->arraybuffer = 0;
	if (g->elementbuffer == *names) g->elementbuffer = 0;
	if (g->uniformbuffer == *names) g->uniformbuffer = 0;
	if (g->packbuffer == *names) g->packbuffer = 0;
	for (i = 0;i < 10;i++)
		if (g->attribs[i].buffer == *names)
		{
			g->attribs[i].buffer = 0;
			g->attribs[i].pointer = (void *)1; // detached
		}
}
static void GLAPIENTRY fake_qglDeleteBuffers(GLsizei n, const GLuint *names) { while (n-- > 0) deletebuffer(names++); }
static void bufferdata(GLenum target, size_t offset, size_t size, const void *data, qbool whole)
{
	unsigned int name = *bufferbinding(target);
	buffer_t *b = cur->gl.buffers + name;
	event_t *e;
	if (!name) { glstate_log("no buffer for data", target); return; }
	if (whole)
	{
		b->data = (unsigned char *)realloc(b->data, size + 1);
		memset(b->data, 0, size);
		b->size = size;
	}
	if (offset + size > b->size) { glstate_log("buffer data beyond the end", offset); return; }
	if (data) memcpy(b->data + offset, data, size);
	e = newevent("bufferdata");
	e->fields[0] = name;
	e->fields[1] = offset;
	e->fields[2] = size;
	e->fields[3] = data ? glstate_hash(1, data, size) : 0;
}
static void GLAPIENTRY fake_qglBufferData(GLenum target, GLsizeiptr size, const GLvoid *data, GLenum usage) { COUNT("glBufferData") bufferdata(target, 0, size, data, true); }
static void GLAPIENTRY fake_qglBufferSubData(GLenum target, GLintptr offset, GLsizeiptr size, const GLvoid *data) { COUNT("glBufferSubData") bufferdata(target, offset, size, data, false); }
static void GLAPIENTRY fake_qglVertexAttribPointer(GLuint i, GLint components, GLenum type, GLboolean normalized, GLsizei stride, const GLvoid *pointer)
{
	attrib_t *a = cur->gl.attribs + i;
	COUNT("glVertexAttribPointer")
	a->components = components;
	a->type = type;
	a->normalized = normalized;
	a->stride = stride;
	a->buffer = cur->gl.arraybuffer;
	a->pointer = pointer;
}
static void GLAPIENTRY fake_qglEnableVertexAttribArray(GLuint i) { COUNT("glEnable/DisableVertexAttribArray") cur->gl.attribs[i].enabled = true; }
static void GLAPIENTRY fake_qglDisableVertexAttribArray(GLuint i) { COUNT("glEnable/DisableVertexAttribArray") cur->gl.attribs[i].enabled = false; }
static void GLAPIENTRY fake_qglVertexAttrib4f(GLuint i, GLfloat a, GLfloat b, GLfloat c, GLfloat d) { COUNT("glVertexAttrib4f") if (i != 1) abort(); Vector4Set(cur->gl.color, a, b, c, d); }
static void GLAPIENTRY fake_qglGenVertexArrays(GLsizei n, GLuint *names) { *names = 1; }
static void GLAPIENTRY fake_qglBindVertexArray(GLuint a) { }

static void draw(int a, int b, int c, const void *d)
{
	event_t *e;
	int v[3] = {a, b, c};
	e = newevent("draw");
	e->fields[9] = glstate_hash(glstate_hash(d ? 1 : 0, v, 12), &d, 8);
	e->fields[9] = glstate_hash(e->fields[9], &cur->gl.elementbuffer, 4);
	effective(e, true);
}
static void GLAPIENTRY fake_qglDrawArrays(GLenum mode, GLint first, GLsizei count)
{
	unsigned int e = cur->gl.elementbuffer;
	COUNT("glDraw*")
	cur->gl.elementbuffer = 0; // not used
	draw(mode, first, count, NULL);
	cur->gl.elementbuffer = e;
}
static void GLAPIENTRY fake_qglDrawElements(GLenum mode, GLsizei count, GLenum type, const GLvoid *indices) { COUNT("glDraw*") draw(mode, count, type, indices); }
static void GLAPIENTRY fake_qglClearColor(GLclampf r, GLclampf g, GLclampf b, GLclampf a) { COUNT("glClear*") Vector4Set(cur->gl.clearcolor, r, g, b, a); }
static void GLAPIENTRY fake_qglClearDepth(GLclampd d) { COUNT("glClear*") cur->gl.cleardepth = d; }
static void GLAPIENTRY fake_qglClearStencil(GLint s) { COUNT("glClear*") cur->gl.clearstencil = s; }
static void GLAPIENTRY fake_qglClear(GLbitfield mask)
{
	event_t *e = newevent("clear");
	COUNT("glClear*")
	e->fields[9] = mask;
	e->fields[8] = glstate_hashf(1, cur->gl.clearcolor, 4) ^ (uint64_t)(int64_t)(cur->gl.cleardepth * 1000);
	if (mask & GL_STENCIL_BUFFER_BIT) e->fields[8] += (uint64_t)cur->gl.clearstencil << 32;
	effective(e, false);
}
static void GLAPIENTRY fake_qglStencilMask(GLuint m) { cur->gl.stencilmask = m; }
static void GLAPIENTRY fake_qglStencilFunc(GLenum f, GLint r, GLuint m) { VectorSet(cur->gl.stencilfunc, f, r, m); }
static void GLAPIENTRY fake_qglStencilOp(GLenum a, GLenum b, GLenum c) { VectorSet(cur->gl.stencilop, a, b, c); }

glstate_fail_t glstate_fail;
static GLenum GLAPIENTRY fake_qglGetError(void)
{
	if (!cur->gl.errors) return GL_NO_ERROR;
	cur->gl.errors--;
	return GL_OUT_OF_MEMORY;
}
static void GLAPIENTRY fake_qglGetIntegerv(GLenum p, GLint *v) { *v = p == GL_FRAMEBUFFER_BINDING ? glstate_fail.defaultfbo : 0; }
static void GLAPIENTRY fake_qglFinish(void) { glstate_log("finish", 0); }
static void GLAPIENTRY fake_qglDebugMessageControlARB(GLenum source, GLenum type, GLenum severity, GLsizei count, const GLuint* ids, GLboolean enabled)
{
	int v[5] = {source, type, severity, count, enabled};
	glstate_log("debug control", glstate_hash(1, v, sizeof(v)));
}
static void GLAPIENTRY fake_qglDebugMessageCallbackARB(GLDEBUGPROCARB callback, const GLvoid* userParam)
{
	callback(GL_DEBUG_SOURCE_API_ARB, GL_DEBUG_TYPE_ERROR_ARB, 1, GL_DEBUG_SEVERITY_HIGH_ARB, 4, "test", NULL);
}

static void GLAPIENTRY fake_qglBufferStorage(GLenum target, GLsizeiptr size, const GLvoid *data, GLbitfield flags)
{
	COUNT("glBufferStorage")
	bufferdata(target, 0, size, data, true);
	glstate_log("storage flags", flags);
	cur->gl.errors += glstate_fail.storage;
}
static void *mapbuffer(GLenum target, uint64_t how)
{
	buffer_t *b = cur->gl.buffers + *bufferbinding(target);
	glstate_log("map", how * 1000 + *bufferbinding(target));
	if (glstate_fail.map)
	{
		cur->gl.errors += glstate_fail.map - 1;
		return NULL;
	}
	return b->data;
}
static void *GLAPIENTRY fake_qglMapBufferRange(GLenum target, GLintptr offset, GLsizeiptr length, GLbitfield access)
{
	COUNT("glMapBufferRange")
	return mapbuffer(target, access * 77 + offset * 1313 + length);
}
static GLvoid *GLAPIENTRY fake_qglMapBuffer(GLenum target, GLenum access) { COUNT("glMapBuffer") return mapbuffer(target, access); }
static GLboolean GLAPIENTRY fake_qglUnmapBuffer(GLenum target) { COUNT("glUnmapBuffer") glstate_log("unmap", *bufferbinding(target)); return true; }

static void GLAPIENTRY fake_qglReadPixels(GLint x, GLint y, GLsizei w, GLsizei h, GLenum format, GLenum type, GLvoid *pixels)
{
	int v[8] = {x, y, w, h, format, type, cur->gl.readfbo, cur->gl.packbuffer};
	size_t i, size = (size_t)w * h * 4;
	unsigned char *out = (unsigned char *)pixels;
	uint64_t n = cur->numevents * 6364136223846793005ull;
	COUNT("glReadPixels")
	glstate_log("readpixels", glstate_hash(1, v, sizeof(v)));
	if (cur->gl.packbuffer)
	{
		if (size > cur->gl.buffers[cur->gl.packbuffer].size) abort();
		out = cur->gl.buffers[cur->gl.packbuffer].data + (size_t)pixels;
	}
	for (i = 0;i < size;i++)
		out[i] = (unsigned char)((n = n * 6364136223846793005ull + 1) >> 56);
}
static void GLAPIENTRY fake_qglBlitFramebuffer(GLint a, GLint b, GLint c, GLint d, GLint e, GLint f, GLint g, GLint h, GLbitfield mask, GLenum filter)
{
	int v[12] = {a, b, c, d, e, f, g, h, mask, filter, cur->gl.fbo, cur->gl.readfbo};
	COUNT("glBlitFramebuffer")
	glstate_log("blit", glstate_hash(1, v, sizeof(v)));
}

static GLuint GLAPIENTRY fake_qglCreateShader(GLenum type) { glstate_log("create shader", type); return glstate_fail.create & 1 ? 0 : ++cur->gl.numshaders; }
static GLuint GLAPIENTRY fake_qglCreateProgram(void) { return glstate_fail.create & 2 ? 0 : ++cur->gl.numshaders; }
static void GLAPIENTRY fake_qglShaderSource(GLuint shader, GLsizei n, const GLchar **strings, const GLint *lengths)
{
	uint64_t h = lengths != NULL;
	int i;
	for (i = 0;i < n;i++) h = glstate_hash(h, strings[i], strlen(strings[i]));
	glstate_log("shader source", h + shader);
}
static void GLAPIENTRY fake_qglCompileShader(GLuint shader) { glstate_log("compile", shader); }
static void GLAPIENTRY fake_qglLinkProgram(GLuint program) { glstate_log("link", program); }
static void GLAPIENTRY fake_qglAttachShader(GLuint program, GLuint shader) { glstate_log("attach", program * 1000 + shader); }
static void GLAPIENTRY fake_qglDeleteShader(GLuint shader) { glstate_log("delete shader", shader); }
static void GLAPIENTRY fake_qglDeleteProgram(GLuint program) { glstate_log("delete program", program); }
static void GLAPIENTRY fake_qglGetShaderiv(GLuint shader, GLenum p, GLint *v) { glstate_log("shader parameter", p); *v = !glstate_fail.compile || glstate_rnd(3); }
static void GLAPIENTRY fake_qglGetProgramiv(GLuint program, GLenum p, GLint *v) { glstate_log("program parameter", p); *v = !glstate_fail.compile || glstate_rnd(3); }
static void infolog(GLsizei size, GLsizei *length, GLchar *out)
{
	static const char *const words[] = {"", "error", "ERROR", "Error", "WARNING", "warning", "Warning", "all is fine", "fragment shader will run in software", "err or warn ing", "line 1\nline 2"};
	int i, n = glstate_rnd(3);
	if (length || size != MAX_INPUTLINE) abort();
	*out = 0;
	for (i = 0;i < n;i++)
	{
		const char *word = words[glstate_rnd(sizeof(words) / sizeof(words[0]))];
		size_t len = strlen(word);
		memcpy(out, word, len);
		out[len] = ' ';
		out[len + 1] = 0;
		out += len + 1;
	}
}
static void GLAPIENTRY fake_qglGetShaderInfoLog(GLuint shader, GLsizei size, GLsizei *length, GLchar *out) { infolog(size, length, out); }
static void GLAPIENTRY fake_qglGetProgramInfoLog(GLuint program, GLsizei size, GLsizei *length, GLchar *out) { infolog(size, length, out); }
static void GLAPIENTRY fake_qglBindAttribLocation(GLuint program, GLuint i, const GLchar *name) { glstate_log("attribute", glstate_hash(i, name, strlen(name)) + program); }
static void GLAPIENTRY fake_qglBindFragDataLocation(GLuint program, GLuint i, const GLchar *name) { glstate_log("output", glstate_hash(i, name, strlen(name)) + program); }

static GLsync GLAPIENTRY fake_qglFenceSync(GLenum condition, GLbitfield flags)
{
	glstate_log("fence", condition + flags);
	return glstate_fail.fence ? NULL : (GLsync)(size_t)(++cur->gl.numfences * 16);
}
static GLenum GLAPIENTRY fake_qglClientWaitSync(GLsync sync, GLbitfield flags, GLuint64 timeout) { glstate_log("wait", (size_t)sync * 1313 + flags * 7 + timeout); return GL_ALREADY_SIGNALED; }
static void GLAPIENTRY fake_qglDeleteSync(GLsync sync) { glstate_log("delete fence", (size_t)sync); }

static void GLAPIENTRY fake_qglGenFramebuffers(GLsizei n, GLuint *names) { *names = ++cur->gl.numfbos; }
static void GLAPIENTRY fake_qglDeleteFramebuffers(GLsizei n, const GLuint *names)
{
	glstate_log("delete framebuffer", *names);
	if (cur->gl.fbo == *names) cur->gl.fbo = 0;
	if (cur->gl.readfbo == *names) cur->gl.readfbo = 0;
}
static void GLAPIENTRY fake_qglBindFramebuffer(GLenum target, GLuint name)
{
	COUNT("glBindFramebuffer")
	if (target != GL_READ_FRAMEBUFFER) cur->gl.fbo = name;
	if (target != GL_DRAW_FRAMEBUFFER) cur->gl.readfbo = name;
}
static void GLAPIENTRY fake_qglFramebufferTexture2D(GLenum t, GLenum attachment, GLenum textarget, GLuint texture, GLint level)
{
	int v[4] = {attachment, textarget, texture, cur->gl.fbo};
	glstate_log("fbo texture", glstate_hash(1, v, 16));
}
static void GLAPIENTRY fake_qglFramebufferRenderbuffer(GLenum t, GLenum attachment, GLenum rt, GLuint renderbuffer)
{
	int v[3] = {attachment, renderbuffer, cur->gl.fbo};
	glstate_log("fbo renderbuffer", glstate_hash(1, v, 12));
}
static GLenum GLAPIENTRY fake_qglCheckFramebufferStatus(GLenum t) { return glstate_fail.framebuffer ? GL_FRAMEBUFFER_UNSUPPORTED : GL_FRAMEBUFFER_COMPLETE; }
static void GLAPIENTRY fake_qglDrawBuffer(GLenum b) { glstate_log("drawbuffer", b); }
static void GLAPIENTRY fake_qglDrawBuffers(GLsizei n, const GLenum *b) { glstate_log("drawbuffers", glstate_hash(n, b, n * 4)); }
static void GLAPIENTRY fake_qglReadBuffer(GLenum b) { glstate_log("readbuffer", b); }
static void GLAPIENTRY fake_qglGenRenderbuffers(GLsizei n, GLuint *names) { *names = ++cur->gl.numrenderbuffers; }
static void GLAPIENTRY fake_qglDeleteRenderbuffers(GLsizei n, const GLuint *names) { glstate_log("delete renderbuffer", *names); }
static void GLAPIENTRY fake_qglBindRenderbuffer(GLenum t, GLuint name) { }
static void GLAPIENTRY fake_qglRenderbufferStorage(GLenum t, GLenum f, GLsizei w, GLsizei h) { int v[3] = {f, w, h}; glstate_log("renderbuffer", glstate_hash(1, v, 12)); }

// for the benchmark: only calls that have to return something do anything
static void nothing(void) { }
static unsigned int nullname;
static void GLAPIENTRY null_gen(GLsizei n, GLuint *names) { nullname = nullname % 100000 + 1; *names = nullname; }

// ---- engine ----

viddef_t vid;
client_static_t cls;
mempool_t *tempmempool, *r_main_mempool;
cvar_t developer, developer_extra, gl_maxframelatency, scr_screenshot_jpeg, scr_screenshot_png;
const char *gl_version = "fake";

void Con_Print(const char *msg) { if (bookkeeping) glstate_log("print", glstate_hash(1, msg, strlen(msg))); }
#undef vsnprintf
void Con_Printf(const char *fmt, ...)
{
	char b[4096];
	va_list a;
	va_start(a, fmt);
	vsnprintf(b, sizeof(b), fmt, a);
	va_end(a);
	if (getenv("GLSTATE_PRINT")) fprintf(stderr, "%i: %s", (int)(cur - sides), b);
	// (the address of the pool follows)
	Con_Print(!strncmp(b, "texturepool ", 12) && strstr(b, " total:") ? strstr(b, " total:") : b);
}
// these print addresses, so only the format counts
void Con_DPrintf(const char *fmt, ...)
{
	char b[MAX_INPUTLINE + 100];
	va_list a;
	va_start(a, fmt);
	vsnprintf(b, sizeof(b), fmt, a);
	va_end(a);
	Con_Print(strstr(fmt, "program link log") ? b : fmt);
}
void Log_Printf(const char *file, const char *fmt, ...) 
{
	char b[MAX_INPUTLINE];
	va_list a;
	va_start(a, fmt);
	vsnprintf(b, sizeof(b), fmt, a);
	va_end(a);
	glstate_log(!strcmp(file, "ddstexturefailures.log") ? "log file" : "other log file", glstate_hash(1, b, strlen(b)));
}
int dpsnprintf(char *b, size_t size, const char *fmt, ...) { int n; va_list a; va_start(a, fmt); n = vsnprintf(b, size, fmt, a); va_end(a); return n; }
static _Noreturn void error(const char *fmt, va_list a)
{
	char b[4096];
	vsnprintf(b, sizeof(b), fmt, a);
	if (getenv("GLSTATE_PRINT")) fprintf(stderr, "%i: %s\n", (int)(cur - sides), b);
	Con_Print(b);
	longjmp(glstate_jmp, 1);
}
void Sys_Error(const char *fmt, ...) { va_list a; va_start(a, fmt); error(fmt, a); }
void Host_Error(const char *fmt, ...) { va_list a; va_start(a, fmt); error(fmt, a); }

// the block and the size in front and a guard behind; aligned, so that both sides copy equally fast
void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t alignment, const char *file, int line)
{
	unsigned char *block, *p;
	if (old || size > 1u << 30) abort();
	block = (unsigned char *)calloc(1, size + 96);
	p = (unsigned char *)(((size_t)block + 16 + 63) & ~(size_t)63);
	((void **)p)[-2] = block;
	((size_t *)p)[-1] = size;
	memset(p + size, 0xEE, 16);
	cur->live++;
	return p;
}
void _Mem_Free(void *data, const char *file, int line)
{
	unsigned char *p = (unsigned char *)data;
	size_t size = ((size_t *)p)[-1];
	int i;
	for (i = 0;i < 16;i++)
		if (p[size + i] != 0xEE)
		{
			fprintf(stderr, "side %i wrote behind the memory of %s:%i\n", (int)(cur - sides), file, line);
			abort();
		}
	cur->live--;
	free(((void **)p)[-2]);
}
mempool_t *_Mem_AllocPool(const char *name, unsigned flags, mempool_t *parent, const char *file, int line) { return (mempool_t *)calloc(1, 16); }
void _Mem_FreePool(mempool_t **pool, const char *file, int line) { free(*pool); *pool = NULL; }

// records are not used again before the array is gone: the original keeps comparing the addresses of dead buffers
void Mem_ExpandableArray_NewArray(memexpandablearray_t *l, mempool_t *pool, size_t recordsize, int num)
{
	memset(l, 0, sizeof(*l));
	l->recordsize = recordsize;
	l->maxarrays = 1 << 17;
	l->arrays = (memexpandablearray_array_t *)calloc(l->maxarrays, sizeof(void *));
}
void Mem_ExpandableArray_FreeArray(memexpandablearray_t *l)
{
	size_t i;
	for (i = 0;i < l->numarrays;i++)
		free(((void **)l->arrays)[i]);
	free(l->arrays);
	memset(l, 0, sizeof(*l));
}
void *Mem_ExpandableArray_AllocRecord(memexpandablearray_t *l)
{
	if (l->numarrays == l->maxarrays) abort();
	return ((void **)l->arrays)[l->numarrays++] = calloc(1, l->recordsize);
}
static void *deadrecords[4096];
static int numdeadrecords;
void Mem_ExpandableArray_FreeRecord(memexpandablearray_t *l, void *record)
{
	size_t i;
	for (i = l->numarrays;i-- > 0;)
		if (((void **)l->arrays)[i] == record)
		{
			((void **)l->arrays)[i] = NULL;
			if (i == l->numarrays - 1 && !bookkeeping)
				l->numarrays--;
			memset(record, 0xDD, l->recordsize);
			// kept for a while, so that malloc doesn't use the address again either
			free(deadrecords[numdeadrecords]);
			deadrecords[numdeadrecords] = record;
			numdeadrecords = (numdeadrecords + 1) % 4096;
			return;
		}
	abort();
}
size_t Mem_ExpandableArray_IndexRange(const memexpandablearray_t *l) { return l->numarrays; }
void *Mem_ExpandableArray_RecordAtIndex(const memexpandablearray_t *l, size_t i) { return ((void **)l->arrays)[i]; }

size_t dp__strlcpy(char *dst, const char *src, size_t size, const char *func, unsigned line)
{
	size_t n = strlen(src);
	if (n >= size) n = size - 1;
	memcpy(dst, src, n);
	dst[n] = 0;
	return n;
}
void Cvar_SetValueQuick(cvar_t *var, float value) { var->value = value; var->integer = (int)value; }
void Cvar_RegisterVariable(cvar_t *var) { }
void Cmd_AddCommand(unsigned flags, const char *name, xcommand_t f, const char *description) { }
qbool JPEG_OpenLibrary(void) { return true; }
void JPEG_CloseLibrary(void) { }
qbool PNG_OpenLibrary(void) { return true; }
void CL_KeepaliveMessage(qbool readmessages) { if (bookkeeping) glstate_log("keepalive", readmessages); }
void R_EntityMatrix(const matrix4x4_t *matrix) { }
int BuffLittleLong(const unsigned char *b) { return b[0] | b[1] << 8 | b[2] << 16 | (unsigned int)b[3] << 24; }
void StoreLittleLong(unsigned char *b, unsigned int i) { b[0] = i; b[1] = i >> 8; b[2] = i >> 16; b[3] = i >> 24; }

static unsigned char *filedata;
static int filesize;
void glstate_setfile(const unsigned char *data, int size)
{
	filedata = (unsigned char *)realloc(filedata, size + 1);
	memcpy(filedata, data, size);
	filesize = size;
}
unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet, fs_offset_t *size)
{
	unsigned char *p;
	if (!filesize) return NULL;
	p = (unsigned char *)Mem_Alloc(pool, filesize + 1); // zero at the end
	memcpy(p, filedata, filesize);
	*size = filesize;
	return p;
}
qbool FS_WriteFile(const char *name, const void *data, fs_offset_t size)
{
	event_t *e = newevent("write file");
	e->fields[0] = glstate_hash(1, data, 128);
	e->fields[1] = glstate_hash(1, (const unsigned char *)data + 128, size - 128);
	e->fields[2] = size;
	if (glstate_fail.write) return false;
	glstate_setfile((const unsigned char *)data, (int)size);
	return true;
}

// ---- for the tests ----

/// a new GL context
void glstate_newcontext(void)
{
	gl_t *g = &cur->gl;
	int i;
	if (g->textures)
		for (i = 0;i < FAKETEXTURES;i++)
			freetexture(g->textures + i);
	free(g->textures);
	for (i = 0;i < FAKEBUFFERS;i++)
		free(g->buffers[i].data);
	memset(g, 0, sizeof(*g));
	g->textures = (texture_t_ *)calloc(FAKETEXTURES, sizeof(texture_t_));
	g->blendfunc[0] = g->blendfunc[2] = GL_ONE;
	g->depthrange[1] = 1;
	g->depthmask = true;
	g->colormask = 15;
	g->stencilmask = -1;
	g->depthfunc = GL_LESS;
	g->cullface = GL_BACK;
	Vector4Set(g->viewport, 0, 0, 1920, 1080);
	Vector4Set(g->scissor, 0, 0, 1920, 1080);
}

void glstate_enter(int side, uint64_t seed)
{
	cur = sides + side;
	if (!cur->events) cur->events = (event_t *)malloc(MAXEVENTS * sizeof(event_t));
	cur->numevents = 0;
	cur->rng = seed * 0x9E3779B97F4A7C15ull | 1;
	memset(cur->calls, 0, sizeof(cur->calls));
	cur->live = 0;
	currentop = -1;
	filesize = 0;
	memset(&glstate_fail, 0, sizeof(glstate_fail));
	glstate_newcontext();
}

int glstate_live(void) { return cur->live; }

/// contents of a texture and the hint etc.
void glstate_logcontext(void)
{
	int i;
	gl_t *g = &cur->gl;
	event_t *e = newevent("end");
	effective(e, true);
	e->fields[1] = glstate_hash(1, g->scissor, 16);
	for (i = 0;i < FAKETEXTURES;i++)
		if (g->textures[i].alive)
			glstate_log("texture", texturehash(g->textures + i));
	for (i = 0;i < FAKEBUFFERS;i++)
		if (g->buffers[i].alive)
			glstate_log("buffer", glstate_hash(i, g->buffers[i].data, g->buffers[i].size));
	glstate_log("unused bindings", g->readfbo * 1000 + g->packbuffer);
	glstate_log("hint", g->hint);
	glstate_log("alignment", g->unpack * 10 + g->pack);
}

/// makes the random pixels of a run
void glstate_makedata(uint64_t seed)
{
	size_t i;
	uint64_t h = seed;
	for (i = 0;i < sizeof(glstate_data);i++)
		glstate_data[i] = (unsigned char)((h = h * 6364136223846793005ull + 1442695040888963407ull) >> 56);
	// opaque from the middle on
	for (i = GLSTATE_DATASIZE / 2 + 3;i < GLSTATE_DATASIZE;i += 4)
		glstate_data[i] = 255;
	for (i = 0;i < 256;i++)
	{
		glstate_palette[0][i] = (unsigned int)((h = h * 6364136223846793005ull + 1442695040888963407ull) >> 32);
		glstate_palette[1][i] = glstate_palette[0][i] | 0xFF000000;
		if (seed & 1) glstate_palette[0][i] |= i == 17 ? 0 : 0xFF000000;
	}
}

/// 0 if both sides did the same
int glstate_compare(uint64_t seed)
{
	static const char *const fields[10] = {"viewport or value", "scissor", "blend", "depth", "raster state", "texture bindings", "textures", "arrays", "color", "call"};
	int i, j, n = min(sides[0].numevents, sides[1].numevents);
	for (i = 0;i < n;i++)
	{
		event_t *a = sides[0].events + i, *b = sides[1].events + i;
		if (strcmp(a->what, b->what))
		{
			fprintf(stderr, "seed %i event %i: C %s (op %i), Rust %s (op %i)\n", (int)seed, i, a->what, a->op, b->what, b->op);
			return 1;
		}
		for (j = 0;j < 10;j++)
			if (a->fields[j] != b->fields[j])
			{
				fprintf(stderr, "seed %i event %i (%s, op %i): %s differs: %llx, Rust %llx\n", (int)seed, i, a->what, a->op, fields[j], (long long)a->fields[j], (long long)b->fields[j]);
				return 1;
			}
	}
	if (sides[0].numevents != sides[1].numevents)
	{
		fprintf(stderr, "seed %i: %i events, Rust %i\n", (int)seed, sides[0].numevents, sides[1].numevents);
		return 1;
	}
	return 0;
}

int glstate_numevents(const char *what)
{
	int i, n = 0;
	for (i = 0;i < cur->numevents;i++)
		n += !strcmp(cur->events[i].what, what);
	return n;
}

unsigned int glstate_totalcalls(int side)
{
	int i;
	unsigned int n = 0;
	for (i = 0;i < numcallnames;i++)
		n += sides[side].calls[i];
	return n;
}

void glstate_printcalls(const char *title)
{
	int i;
	printf("%s: GL calls, C -> Rust\n", title);
	for (i = 0;i < numcallnames;i++)
		if (sides[0].calls[i] || sides[1].calls[i])
			printf("  %-36s %6u -> %6u\n", callnames[i], sides[0].calls[i], sides[1].calls[i]);
	printf("  %-36s %6u -> %6u\n", "all", glstate_totalcalls(0), glstate_totalcalls(1));
}

double glstate_seconds(void)
{
	struct timespec t;
	clock_gettime(CLOCK_MONOTONIC, &t);
	return t.tv_sec + t.tv_nsec * 1e-9;
}
