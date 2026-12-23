// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// The engine around the functions of model_shared.c in tests/q3shader_diff.rs. Included by both compilations of
// difftest/q3shader.rs; the one with Q3T_ORIGINAL defines what they share.
#include <stdarg.h>
#include <stdio.h>
#undef snprintf
#undef vsnprintf
#undef strlcpy

// exported names get the prefix of the side
#define Mod_FreeQ3Shaders SIDE(Mod_FreeQ3Shaders)
#define Mod_LoadQ3Shaders SIDE(Mod_LoadQ3Shaders)
#define Mod_LookupQ3Shader SIDE(Mod_LookupQ3Shader)
#define Mod_CreateShaderPass SIDE(Mod_CreateShaderPass)
#define Mod_CreateShaderPassFromQ3ShaderLayer SIDE(Mod_CreateShaderPassFromQ3ShaderLayer)
#define Mod_LoadTextureFromQ3Shader SIDE(Mod_LoadTextureFromQ3Shader)
#define Mod_LoadSkinFiles SIDE(Mod_LoadSkinFiles)
#define dp__strlcpy q3t_strlcpy
#define Mem_ExpandableArray_NewArray q3t_newarray
#define Mem_ExpandableArray_AllocRecord q3t_allocrecord
#define Matrix4x4_ToArray12FloatGL q3t_toarray
#define Matrix4x4_FromOriginQuat q3t_fromoriginquat
#define Matrix4x4_FromBonePose7s q3t_frombonepose
#define AnglesFromVectors q3t_anglesfromvectors
#define dpsnprintf snprintf

// the tokenisers and the checksum: the original C of the msg part, or the Rust with its own com_token
#ifdef Q3T_ORIGINAL
extern char C_com_token[MAX_INPUTLINE];
extern unsigned C_com_token_len;
qbool C_COM_ParseToken_QuakeC(const char **datapointer, qbool returnnewline);
qbool C_COM_ParseToken_Simple(const char **datapointer, qbool returnnewline, qbool parsebackslash, qbool parsecomments);
unsigned short C_CRC_Block_CaseInsensitive(const unsigned char *data, size_t size);
#define com_token C_com_token
#define com_token_len C_com_token_len
#define COM_ParseToken_QuakeC C_COM_ParseToken_QuakeC
#define COM_ParseToken_Simple C_COM_ParseToken_Simple
#define CRC_Block_CaseInsensitive C_CRC_Block_CaseInsensitive
#else
#define com_token R_q3_com_token
#define com_token_len R_q3_com_token_len
char com_token[MAX_INPUTLINE];
unsigned com_token_len;
#endif

typedef struct q3t_file_s { const char *name; const char *text; size_t size; } q3t_file_t;
typedef struct q3t_block_s { struct q3t_block_s *next; void *pad; } q3t_block_t;

#ifdef Q3T_ORIGINAL
#define Q3T(decl) decl
#else
#define Q3T(decl) extern decl
#endif
Q3T(q3t_file_t *q3t_files);
Q3T(int q3t_numfiles);
Q3T(int q3t_quiet); // the fakes of the engine print nothing
Q3T(cvar_t q3t_cvars[16]);
Q3T(model_t *q3t_loadmodel);
Q3T(client_static_t q3t_cls);
Q3T(char *q3t_written);
Q3T(size_t q3t_numwritten);
Q3T(skinframe_t q3t_skinframes[8]);
void *q3t_loadfile(const char *name);
fssearch_t *q3t_search(void);
float q3t_cvar(const char *name);
skinframe_t *q3t_loadexternal(const char *name, int textureflags, qbool complain, qbool fallbacknotexture);
skinframe_t *q3t_loadmissing(void);
rtexture_t *q3t_getcubemap(const char *name);
int q3t_q2supercontents(int nativecontents);
qbool q3t_writefile(const char *filename, const void *data, fs_offset_t len);

#define developer_insane q3t_cvars[0]
#define developer_loading q3t_cvars[1]
#define developer_extra q3t_cvars[2]
#define mod_q3shader_default_offsetmapping q3t_cvars[3]
#define mod_q3shader_default_offsetmapping_scale q3t_cvars[4]
#define mod_q3shader_default_offsetmapping_bias q3t_cvars[5]
#define mod_q3shader_default_polygonoffset q3t_cvars[6]
#define mod_q3shader_default_polygonfactor q3t_cvars[7]
#define mod_q3shader_force_addalpha q3t_cvars[8]
#define mod_q3shader_force_terrain_alphaflag q3t_cvars[9]
#define mod_noshader_default_offsetmapping q3t_cvars[10]
#define mod_q3shader_default_refractive_index q3t_cvars[11]
#define mod_obj_orientation q3t_cvars[12]
#define loadmodel q3t_loadmodel
#define cls q3t_cls
#define FS_LoadFile(name, pool, quiet, size) q3t_loadfile(name)
#define FS_Search(pattern, caseinsensitive, quiet, pack) q3t_search()
#define FS_FreeSearch free
#define FS_WriteFile q3t_writefile
#define Cvar_VariableValue(cvars, name, flags) q3t_cvar(name)
#define R_SkinFrame_LoadExternal q3t_loadexternal
#define R_SkinFrame_LoadMissing q3t_loadmissing
#define R_GetCubemap q3t_getcubemap
#define Mod_Q2BSP_SuperContentsFromNativeContents q3t_q2supercontents

// zeroed memory in two pools: the shaders', and one for everything else (whose pool pointer is null here)
static q3t_block_t q3t_pool, q3t_other;
static void *q3t_alloc(void *pool, size_t size)
{
	q3t_block_t *b = (q3t_block_t *)calloc(1, sizeof(q3t_block_t) + size), *p = pool ? &q3t_pool : &q3t_other;
	b->next = p->next;
	p->next = b;
	return b + 1;
}
static char *q3t_strdup(void *pool, const char *s) { size_t n = strlen(s) + 1; return (char *)memcpy(q3t_alloc(pool, n), s, n); }
static void q3t_free(q3t_block_t *pool)
{
	while (pool->next)
	{
		q3t_block_t *b = pool->next;
		pool->next = b->next;
		free(b);
	}
}
static void q3t_freepool(mempool_t **pool) { q3t_free(&q3t_pool); *pool = NULL; }
#define tempmempool ((mempool_t *)&q3t_pool)
#undef Mem_Alloc
#undef Mem_Free
#undef Mem_strdup
#undef Mem_AllocPool
#undef Mem_FreePool
#undef Z_Malloc
#undef Z_Free
#define Mem_Alloc(pool, size) q3t_alloc(pool, size)
#define Mem_Free(p) ((void)(p))
#define Mem_strdup(pool, s) q3t_strdup(pool, s)
#define Mem_AllocPool(name, flags, parent) ((mempool_t *)&q3t_pool)
#define Mem_FreePool q3t_freepool
#define Z_Malloc(size) calloc(1, size)
#define Z_Free free

static char *q3t_va(char *buf, size_t size, const char *format, ...)
{
	va_list a;
	va_start(a, format);
	vsnprintf(buf, size, format, a);
	va_end(a);
	return buf;
}
#define va q3t_va

#ifdef Q3T_ORIGINAL
void *q3t_loadfile(const char *name)
{
	int i;
	for (i = 0; i < q3t_numfiles; i++)
		if (!strcmp(q3t_files[i].name, name))
			return memcpy(calloc(1, q3t_files[i].size + 16), q3t_files[i].text, q3t_files[i].size);
	return NULL;
}
fssearch_t *q3t_search(void)
{
	int i, n = 0;
	fssearch_t *s = (fssearch_t *)calloc(1, sizeof(*s) + (q3t_numfiles + 1) * sizeof(char *));
	s->filenames = (char **)(s + 1);
	for (i = 0; i < q3t_numfiles; i++)
		if (strstr(q3t_files[i].name, ".shader"))
			s->filenames[n++] = (char *)q3t_files[i].name;
	s->numfilenames = n;
	if (n)
		return s;
	free(s);
	return NULL;
}
// a name is a letter and the value
float q3t_cvar(const char *name) { return name[0] ? atof(name + 1) : 0; }
skinframe_t *q3t_loadexternal(const char *name, int textureflags, qbool complain, qbool fallbacknotexture)
{
	unsigned h = 0;
	const char *p;
	for (p = name; *p; p++)
		h = h * 31 + *p;
	if (!q3t_quiet) Con_Printf("load %s %x %i %i\n", name, textureflags, complain, fallbacknotexture);
	return h % 5 ? q3t_skinframes + h % 7 : NULL;
}
skinframe_t *q3t_loadmissing(void) { if (!q3t_quiet) Con_Printf("missing\n"); return q3t_skinframes + 7; }
rtexture_t *q3t_getcubemap(const char *name) { if (!q3t_quiet) Con_Printf("cubemap %s\n", name); return (rtexture_t *)(strlen(name) + 1); }
int q3t_q2supercontents(int nativecontents) { if (!q3t_quiet) Con_Printf("q2 %i\n", nativecontents); return nativecontents * 3; }
qbool q3t_writefile(const char *filename, const void *data, fs_offset_t len)
{
	size_t n = strlen(filename) + 1;
	q3t_written = (char *)realloc(q3t_written, q3t_numwritten + n + len);
	memcpy(q3t_written + q3t_numwritten, filename, n);
	memcpy(q3t_written + q3t_numwritten + n, data, len);
	q3t_numwritten += n + len;
	return true;
}
// raw deflate data of pk3 files
#include <zlib.h>
long q3t_inflate(const unsigned char *in, size_t n, unsigned char *out, size_t max)
{
	z_stream s;
	memset(&s, 0, sizeof(s));
	if (inflateInit2(&s, -MAX_WBITS) != Z_OK)
		return -1;
	s.next_in = (unsigned char *)in;
	s.avail_in = n;
	s.next_out = out;
	s.avail_out = max;
	inflate(&s, Z_FINISH);
	n = s.total_out;
	inflateEnd(&s);
	return n;
}
void q3t_setcvar(int i, float value) { q3t_cvars[i].value = value; q3t_cvars[i].integer = (int)value; }
void q3t_setup(model_t *mod, qbool dedicated)
{
	int i;
	q3t_loadmodel = mod;
	q3t_cls.state = dedicated ? ca_dedicated : ca_connected;
	for (i = 0; i < 8; i++)
		q3t_skinframes[i].hasalpha = i & 1;
}
// every shader the original has
#define Q3T_TABLE \
int C_q3_shaders(shader_t **out, int max) \
{ \
	int i, n = 0; \
	for (i = 0; i < Q3SHADER_HASH_SIZE; i++) \
	{ \
		q3shader_hash_entry_t *e = q3shader_data->hash + i; \
		if (!e->shader.name[0]) \
			continue; \
		for (; e && n < max; e = e->chain) \
			out[n++] = &e->shader; \
	} \
	return n; \
}
#else
#define Q3T_TABLE void *R_q3_table(void) { return q3shader_data; }
#endif

#define Q3T_EXPORTS \
Q3T_TABLE \
void SIDE(freeother)(void) { q3t_free(&q3t_other); } \
int SIDE(parsegroups)(const char *buf, void *cb, void *pass) { return Mod_FrameGroupify_ParseGroups(buf, (mod_framegroupify_parsegroups_t)cb, pass); } \
void SIDE(framegroupify)(model_t *mod, const char *buf) { Mod_FrameGroupify(mod, buf); } \
void SIDE(obj)(model_t *mod, const char *a, const char *b, const char *c) { Mod_Decompile_OBJ(mod, a, b, c); } \
void SIDE(smd)(model_t *mod, const char *a, int first, int num, qbool tris) { Mod_Decompile_SMD(mod, a, first, num, tris); }
