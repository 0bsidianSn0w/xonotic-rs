// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
// Before the two versions of csprogs.c and mvm_cmds.c for tests/csqc_diff.rs (see csqc.rs): the state of each side
// under the engine's names, and the functions they call, which log what they get.
#include <setjmp.h>
#include "quakedef.h"
#include "prvm_cmds.h"
#include "csprogs.h"
#include "menu.h"
#include "sbar.h"
#include "cl_collision.h"
#undef vsnprintf
#undef snprintf
#undef strcpy

static int csq_side; // which side runs
static jmp_buf csq_jump;
static struct { char text[1 << 20]; size_t len; } csq_log[2];
static void csq_logv(const char *fmt, va_list va)
{
	int s = csq_side; size_t room = sizeof(csq_log[s].text) - csq_log[s].len;
	int n = vsnprintf(csq_log[s].text + csq_log[s].len, room, fmt, va);
	if (n > 0) csq_log[s].len += (size_t)n < room ? (size_t)n : room - 1;
}
static void csq_print(const char *fmt, ...) { va_list va; va_start(va, fmt); csq_logv(fmt, va); va_end(va); }
static void csq_text(const char *text) { csq_print("print \"%s\"\n", text); }
static void csq_warning(prvm_prog_t *prog, const char *fmt, ...) { va_list va; csq_print("warning:"); va_start(va, fmt); csq_logv(fmt, va); va_end(va); }
static void csq_error(const char *fmt, ...) { va_list va; csq_print("error:"); va_start(va, fmt); csq_logv(fmt, va); va_end(va); longjmp(csq_jump, 1); }
/// words by their bits, any NaN is the same
static void csq_words(const char *what, const void *p, int n)
{
	int i; const unsigned *w = p;
	csq_print("%s", what);
	for (i = 0;i < n;i++) csq_print(" %x", (w[i] & 0x7fffffff) > 0x7f800000 ? 0x7fc00000 : w[i]);
	csq_print("\n");
}
/// what the Rust uses under the engine's name. The line in the warning of a text that was cut differs.
void Con_Printf(const char *fmt, ...) { va_list va; if (strstr(fmt, "truncated")) { csq_print("cut\n"); return; } va_start(va, fmt); csq_logv(fmt, va); va_end(va); }
unsigned char *SZ_GetSpace(sizebuf_t *sb, int length)
{
	unsigned char *data;
	if (sb->cursize + length > sb->maxsize) csq_error("message full\n");
	data = sb->data + sb->cursize; sb->cursize += length; return data;
}

static client_state_t csq_cl[2]; static sizebuf_t csq_message[2]; static host_static_t csq_host; static viddef_t csq_vid;
static prvm_prog_t csq_progs[2][PRVM_PROG_MAX]; static cvar_t csq_crc[2], csq_size[2];
static serverlist_mask_t csq_and[2][SERVERLIST_ANDMASKCOUNT], csq_or[2][SERVERLIST_ORMASKCOUNT];
#define SIDE csq_side
#define cl csq_cl[SIDE]
#define cl_message csq_message[SIDE]
#define prvm_prog_list csq_progs[SIDE]
#define csqc_progcrc csq_crc[SIDE]
#define csqc_progsize csq_size[SIDE]
#define serverlist_andmasks csq_and[SIDE]
#define serverlist_ormasks csq_or[SIDE]
#define host csq_host
#define vid csq_vid
// the engine's names, but variables of this file; both sides only read them
#define vid_conwidth csq_conwidth
#define vid_conheight csq_conheight
#define csqc_lowres csq_lowres
#define cl_deathscoreboard csq_deathscoreboard
#define key_dest csq_key_dest
#define gamename csq_gamename
#define prvm_badvalue csq_badvalue
#define serverlist_cache csq_cache
#define serverlist_viewlist csq_viewlist
#define serverlist_viewcount csq_viewcount
#define serverlist_cachecount csq_cachecount
#define serverlist_callbackentry csq_callbackentry
#define serverlist_sortbyfield csq_sortbyfield
#define serverlist_sortflags csq_sortflags
#define masterquerycount csq_masterquerycount
#define masterreplycount csq_masterreplycount
#define serverquerycount csq_serverquerycount
#define serverreplycount csq_serverreplycount
#define video_resolutions csq_resolutions
#define video_resolutions_count csq_resolutions_count
#define video_resolutions_hardcoded csq_hardcoded
#define video_resolutions_hardcoded_count csq_hardcoded_count
#define fs_all_gamedirs csq_gamedirs
#define fs_all_gamedirs_count csq_gamedirs_count
qbool sb_showscores; // (also the name of a global of the program)
#define CSQC_RETURNVAL prog->globals.fp[OFS_RETURN]
static cvar_t vid_conwidth, vid_conheight, csqc_lowres, cl_deathscoreboard;
static keydest_t key_dest;  static const char *gamename; static prvm_eval_t prvm_badvalue;
static serverlist_entry_t *serverlist_cache; static uint16_t serverlist_viewlist[SERVERLIST_VIEWLISTSIZE]; static const serverlist_entry_t *serverlist_callbackentry;
static unsigned serverlist_viewcount, serverlist_cachecount, serverlist_sortflags, masterquerycount, masterreplycount, serverquerycount, serverreplycount;
static serverlist_infofield_t serverlist_sortbyfield;
static video_resolution_t *video_resolutions, video_resolutions_hardcoded[4]; static int video_resolutions_count, video_resolutions_hardcoded_count = 3;
static gamedir_t fs_all_gamedirs[3]; static int fs_all_gamedirs_count = 3;

// strings are numbers in this table, temporary ones are counted
static const char *const csq_strings[] = {"", "ping", "name", "isfavorite", "cname", "game", "mod", "map", "maxplayers", "numplayers", "protocol", "numbots", "numhumans", "freeslots", "qcstatus", "players", "category", "pin", "pings", "Ping", " x", NULL};
enum { STRINGS = sizeof(csq_strings) / sizeof(*csq_strings) };
static char csq_long[4000];
#undef PRVM_GetString
#undef PRVM_SetTempString
#undef PRVM_SetEngineString
#undef dp_strlcpy
#undef MSG_WriteByte
#undef MSG_WriteString
#define PRVM_GetString csq_getstring
#define PRVM_SetTempString csq_settempstring
#define PRVM_SetEngineString csq_setenginestring
static const char *csq_getstring(prvm_prog_t *prog, int n) { const char *s = csq_strings[(unsigned)n % STRINGS]; return s ? s : csq_long; }
static int csq_settempstring(prvm_prog_t *prog, const char *s, size_t len)
{
	csq_print("tempstring %i at %i \"", (int)len, prog->tempstringsbuf.cursize);
	csq_print("%.*s\"\n", (int)len, s);
	prog->tempstringsbuf.cursize += (int)len + 1;
	return 0x10000 + (int)len;
}
static int csq_setenginestring(prvm_prog_t *prog, const char *s) { csq_print("enginestring \"%s\"\n", s); return 0x20000 + (int)strlen(s); }
#define dp_strlcpy(dst, src, size) csq_strlcpy(dst, src, size)
static size_t csq_strlcpy(char *dst, const char *src, size_t size)
{
	size_t n = strnlen(src, size);
	if (n == size) { n = size - 1; csq_print("cut\n"); }
	memcpy(dst, src, n); dst[n] = 0; return n;
}
#define PRVM_EDICT_NUM_ERROR csq_edict_error
static unsigned csq_edict_error(prvm_prog_t *prog, unsigned n, const char *file, int line) { csq_error("bad edict %u\n", n); return 0; }
#define dpsnprintf csq_snprintf
static int csq_snprintf(char *b, size_t size, const char *fmt, ...) { int n; va_list va; va_start(va, fmt); n = vsnprintf(b, size, fmt, va); va_end(va); return n < (int)size ? n : -1; }
#define va csq_va
static char *csq_va(char *b, size_t size, const char *fmt, ...) { va_list ap; va_start(ap, fmt); vsnprintf(b, size, fmt, ap); va_end(ap); return b; }
#define MSG_WriteByte(sb, c) (*SZ_GetSpace(sb, 1) = (unsigned char)(c))
#define MSG_WriteShort csq_writeshort
#define MSG_WriteLong csq_writelong
#define MSG_WriteString csq_writestring
#define SZ_Clear(sb) ((sb)->cursize = 0)
#define SZ_Write csq_write
static void csq_writeshort(sizebuf_t *sb, int c) { unsigned char *b = SZ_GetSpace(sb, 2); b[0] = c & 255; b[1] = c >> 8 & 255; }
static void csq_writelong(sizebuf_t *sb, int c) { unsigned char *b = SZ_GetSpace(sb, 4); b[0] = c & 255; b[1] = c >> 8 & 255; b[2] = c >> 16 & 255; b[3] = c >> 24; }
static void csq_write(sizebuf_t *sb, const unsigned char *data, int n) { memcpy(SZ_GetSpace(sb, n), data, n); }
static void csq_writestring(sizebuf_t *sb, const char *s) { csq_write(sb, (const unsigned char *)(s ? s : ""), s ? (int)strlen(s) + 1 : 1); }

#define Con_Print csq_text
#define VM_Warning csq_warning
#define VM_CheckEmptyString csq_checkempty
static void csq_checkempty(prvm_prog_t *prog, const char *s) { if (ISWHITESPACE(s[0])) prog->error_cmd("%s: Bad string", prog->name); }
#define VM_ClearTraceGlobals csq_cleartrace
static void csq_cleartrace(prvm_prog_t *prog) { csq_print("clear trace globals\n"); }
#define PRVM_GarbageCollection csq_garbage
static void csq_garbage(prvm_prog_t *prog) { csq_words("garbage collection, time", prog->globals.fp + prog->globaloffsets.time, 1); }
#define CSQC_SetGlobals csq_setglobals
static void csq_setglobals(double t) { csq_print("set globals %a\n", t); }
#define Cmd_ExecuteString csq_executestring
static void csq_executestring(cmd_state_t *cmd, const char *s, size_t len, cmd_source_t source, qbool lock) { csq_print("execute \"%s\" %i, flags %x %x\n", s, (int)len, csqc_progcrc.flags, csqc_progsize.flags); csqc_progcrc.integer++; }
#undef Cbuf_AddText
#define Cbuf_AddText csq_addtext
static void csq_addtext(cmd_state_t *cmd, const char *s) { csq_print("add \"%s\"\n", s); }
#define cmd_local NULL
#define SCR_CenterPrint csq_center
static void csq_center(const char *s) { csq_print("center \"%s\"\n", s); }
#define Sbar_DeathmatchOverlay csq_overlay
static void csq_overlay(void) { csq_print("overlay\n"); }
#define R_TimeReport csq_timereport
static void csq_timereport(const char *s) { csq_print("time report %s\n", s); }
static int csq_edict(const prvm_edict_t *ed) { return (int)(ed - prvm_prog_list[PRVM_PROG_CLIENT].edicts); }
#define CL_LinkEdict csq_link
static void csq_link(prvm_edict_t *ed) { csq_print("link %i\n", csq_edict(ed)); }
#define World_UnlinkEdict csq_unlink
static void csq_unlink(prvm_edict_t *ed) { csq_words("unlink, field", ed->fields.fp + 5, 1); csq_print("%i\n", csq_edict(ed)); }
#define VM_RemoveEdictSkeleton csq_removeskeleton
static void csq_removeskeleton(prvm_prog_t *prog, prvm_edict_t *ed) { csq_words("remove skeleton, field", ed->fields.fp + 5, 1); csq_print("%i\n", csq_edict(ed)); }
#define CL_ExpandCSQCRenderEntities csq_expand
static void csq_expand(int n) { csq_print("expand %i\n", n); }
#define R_DecalSystem_Reset csq_resetdecals
static void csq_resetdecals(decalsystem_t *d) { csq_print("reset decals %i\n", (int)((char *)d - (char *)cl.csqcrenderentities)); }
static model_t csq_models[3];
#define CL_GetModelFromEdict csq_getmodel
static model_t *csq_getmodel(prvm_edict_t *ed) { int i = csq_edict(ed) % 4; return i ? csq_models + i - 1 : NULL; }
#define CL_GetTagMatrix csq_tagmatrix
static int csq_tagmatrix(prvm_prog_t *prog, matrix4x4_t *out, prvm_edict_t *ed, int tag, prvm_vec_t *shading)
{
	int i, n = csq_edict(ed);
	csq_print("tag matrix %i %i %i\n", n, tag, shading != NULL);
	if (n % 3 == 2) return 1;
	for (i = 0;i < 16;i++) ((float *)out)[i] = i + n * 0.5f;
	return 0;
}
#define VID_GetDesktopMode csq_desktopmode
static vid_mode_t csq_desktopmode(void) { vid_mode_t m = {1920, 1080, 32, 60, 5, 6}; return m; }
