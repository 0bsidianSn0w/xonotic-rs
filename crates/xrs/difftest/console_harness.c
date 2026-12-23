/*
Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
*/
// The engine around console.c for tests/console_diff.rs; compiled twice, see console.rs. Everything that leaves the
// console (terminal, log, network, sounds, drawing calls with the bits of their coordinates) goes to one log per copy.

#undef strcpy
#undef strcat
#undef strncpy
#undef sprintf

static char con_out[1 << 22];
static int con_outlen, con_quiet;
static void con_put(const void *s, size_t n)
{
	if (con_quiet)
		return;
	if (n > sizeof(con_out) - con_outlen)
		n = sizeof(con_out) - con_outlen;
	memcpy(con_out + con_outlen, s, n);
	con_outlen += n;
}
static void con_putf(const char *f, ...)
{
	static char b[1 << 16];
	va_list a;
	int n;
	if (con_quiet)
		return;
	va_start(a, f);
	n = (vsnprintf)(b, sizeof(b), f, a);
	va_end(a);
	con_put(b, min(n, (int)sizeof(b) - 1));
}
static unsigned con_bits(float f) { unsigned u; memcpy(&u, &f, 4); return u; }

// now and then something the console calls prints itself
static int con_recurse, con_calls;
static void con_maybe_print(const char *what)
{
	static int depth;
	if (!con_recurse || depth || ++con_calls % con_recurse)
		return;
	++depth;
	Con_Printf(con_calls & 1 ? "^1%s failed\nagain\n" : "%s: no newline", what);
	--depth;
}

client_state_t cl;
client_static_t cls;
host_static_t host;
sys_t sys;
viddef_t vid;
gamemode_t gamemode;
dp_fonts_t dp_fonts;
keydest_t key_dest;
int key_consoleactive, key_linepos, chat_bufferpos;
signed char chat_mode;
qbool key_insert, r_draw2d_force;
char key_line[MAX_INPUTLINE], chat_buffer[MAX_INPUTLINE];
char com_token[MAX_INPUTLINE];
unsigned com_token_len;
char engineversion[128] = "engine";
mempool_t *tempmempool, *zonemempool;
unsigned xrs_font_generation;
cvar_t developer, developer_extra, timestamps, timeformat = {.string = "[%H] "}, r_textcontrast, r_textbrightness, vid_conwidth, vid_conheight;
cvar_t scr_conalpha, scr_conalphafactor, scr_conalpha2factor, scr_conalpha3factor, scr_conbrightness, scr_conscroll_x, scr_conscroll_y, scr_conscroll2_x, scr_conscroll2_y, scr_conscroll3_x, scr_conscroll3_y;
cvar_t r_font_size_snapping, r_font_kerning, r_font_disable_incmaps;
const vec4_t con_colors[10] = {{0,0,0,1}, {1,0,0,1}, {0,1,0,1}, {1,1,0,1}, {0.05f,0.15f,1,1}, {0,1,1,1}, {1,0,1,1}, {1,1,1,1}, {1,1,1,0.5f}, {0.5f,0.5f,0.5f,1}};
#define string_colors con_colors

void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t align, const char *file, int line) { return calloc(1, size + 1); }
void _Mem_Free(void *p, const char *file, int line) { free(p); }
qbool Thread_HasThreads(void) { return false; }
void *_Thread_CreateMutex(const char *f, int l) { return NULL; }
void _Thread_DestroyMutex(void *m, const char *f, int l) { }
int _Thread_LockMutex(void *m, const char *f, int l) { return 0; }
int _Thread_UnlockMutex(void *m, const char *f, int l) { return 0; }

void Sys_Print(const char *text, size_t n) { con_put("T[", 2); con_put(text, n); con_put("]\n", 2); }
void Sys_Printf(const char *f, ...) { char b[1000]; va_list a; va_start(a, f); (vsnprintf)(b, sizeof(b), f, a); va_end(a); Sys_Print(b, strlen(b)); }
size_t Sys_TimeString(char buf[], size_t size, const char *format)
{
	size_t n = strlen(format);
	con_putf("time %d\n", (int)size);
	if (n >= size) { buf[0] = 0; return 0; }
	memcpy(buf, format, n + 1);
	return n;
}
int Sys_CheckParm(const char *p) { return 0; }
qbool S_LocalSound(const char *s) { con_putf("sound %s\n", s); con_maybe_print(s); return true; }

qbool NetConn_HaveClientPorts(void) { return true; }
qbool NetConn_HaveServerPorts(void) { return true; }
void NetConn_CloseServerPorts(void) { }
void NetConn_OpenServerPorts(int o) { }
lhnetsocket_t *NetConn_ChooseClientSocketForAddress(lhnetaddress_t *a) { return (lhnetsocket_t *)1; }
lhnetsocket_t *NetConn_ChooseServerSocketForAddress(lhnetaddress_t *a) { return NULL; }
int NetConn_Write(lhnetsocket_t *s, const void *data, int n, const lhnetaddress_t *a) { con_putf("net %d ", n); con_put(data, n); con_put("\n", 1); con_maybe_print("net"); return n; }
int NetConn_WriteString(lhnetsocket_t *s, const char *string, const lhnetaddress_t *a) { return NetConn_Write(s, string, strlen(string), a); }
int LHNETADDRESS_FromString(lhnetaddress_t *a, const char *s, int port) { return 1; }

static int con_file;
static char con_mapdata[64][2048];
static int con_mapsize[64], con_nmaps;
static char con_mapname[64][128], con_mapent[64][2048];
qfile_t *FS_OpenRealFile(const char *path, const char *mode, qbool quiet) { con_putf("open %s\n", path); return (qfile_t *)&con_file; }
int FS_Close(qfile_t *f) { con_putf("close\n"); return 0; }
fs_offset_t FS_Write(qfile_t *f, const void *data, size_t n) { con_putf("write %d ", (int)n); con_put(data, n); con_put("\n", 1); return n; }
int FS_Print(qfile_t *f, const char *s) { if (!strncmp(s, "======", 6)) s = "====\n"; con_putf("file "); con_put(s, strlen(s)); con_maybe_print("file"); return 0; }
int FS_VPrintf(qfile_t *f, const char *format, va_list a) { return 0; }
int FS_FileType(const char *n) { return FS_FILETYPE_NONE; }
static int con_pos;
qfile_t *FS_OpenVirtualFile(const char *path, qbool quiet)
{
	con_pos = 0;
	for (int i = 0; i < con_nmaps; i++)
		if (!strcmp(path, con_mapname[i]))
			return con_mapsize[i] < 0 ? NULL : (qfile_t *)&con_mapdata[i];
	return NULL;
}
fs_offset_t FS_Read(qfile_t *f, void *to, size_t n)
{
	int i = ((char *)f - con_mapdata[0]) / sizeof(con_mapdata[0]), left = max(con_mapsize[i] - con_pos, 0);
	n = min(n, (size_t)left);
	memcpy(to, con_mapdata[i] + con_pos, n);
	con_pos += n;
	return n;
}
int FS_Seek(qfile_t *f, fs_offset_t ofs, int whence) { con_pos = bound(0, ofs, 2048); return 0; }
unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet, fs_offset_t *size)
{
	for (int i = 0; i < con_nmaps; i++)
		if (con_mapent[i][0] && !strncmp(path, con_mapname[i], strlen(con_mapname[i]) - 4))
			return (unsigned char *)strdup(con_mapent[i]);
	return NULL;
}
fssearch_t *FS_Search(const char *pattern, int nocase, int quiet, const char *pack)
{
	fssearch_t *s;
	int n = strlen(pattern) - 5; // *.bsp
	con_putf("search %s\n", pattern);
	s = calloc(1, sizeof(*s));
	s->filenames = calloc(con_nmaps + 1, sizeof(char *));
	for (int i = 0; i < con_nmaps; i++)
		if (!strncmp(con_mapname[i], pattern, n))
			strcpy(s->filenames[s->numfilenames++] = calloc(1, 1024), con_mapname[i]);
	if (!s->numfilenames)
	{
		free(s->filenames);
		free(s);
		return NULL;
	}
	return s;
}
void FS_FreeSearch(fssearch_t *s) { for (int i = 0; i < s->numfilenames; i++) free(s->filenames[i]); free(s->filenames); free(s); }
void stringlistinit(stringlist_t *l) { memset(l, 0, sizeof(*l)); }
void stringlistfreecontents(stringlist_t *l) { }
void stringlistappend(stringlist_t *l, const char *t) { }
void stringlistsort(stringlist_t *l, qbool uniq) { }

void Cvar_RegisterVariable(cvar_t *v) { }
void Cvar_RegisterCallback(cvar_t *v, void (*f)(cvar_t *)) { }
void Cvar_SetQuick(cvar_t *v, const char *s) { }
void Cvar_SetValueQuick(cvar_t *v, float f) { v->value = f; v->integer = (int)f; con_putf("set %g\n", f); }
const char *Cvar_VariableString(cvar_state_t *c, const char *name, unsigned f) { return ""; }
void Cmd_AddCommand(unsigned flags, const char *name, xcommand_t f, const char *d) { }

// three lists of names to complete: commands, cvars, aliases
static const char *con_lists[3][64];
static int con_listcount(int k, const char *p) { int n = 0; for (const char **l = con_lists[k]; *l; l++) n += !strncmp(*l, p, strlen(p)); return n; }
static const char **con_listbuild(int k, const char *p) { const char **b = calloc(65, sizeof(char *)); int n = 0; for (const char **l = con_lists[k]; *l; l++) if (!strncmp(*l, p, strlen(p))) b[n++] = *l; return b; }
int Cmd_CompleteCountPossible(cmd_state_t *c, const char *p) { return con_listcount(0, p); }
int Cvar_CompleteCountPossible(cvar_state_t *c, const char *p, unsigned f) { return con_listcount(1, p); }
int Cmd_CompleteAliasCountPossible(cmd_state_t *c, const char *p) { return con_listcount(2, p); }
const char **Cmd_CompleteBuildList(cmd_state_t *c, const char *p) { return con_listbuild(0, p); }
const char **Cvar_CompleteBuildList(cvar_state_t *c, const char *p, unsigned f) { return con_listbuild(1, p); }
const char **Cmd_CompleteAliasBuildList(cmd_state_t *c, const char *p) { return con_listbuild(2, p); }
void Cmd_CompleteCommandPrint(cmd_state_t *c, const char *p) { con_putf("commands\n"); }
void Cvar_CompleteCvarPrint(cvar_state_t *c, const char *p, unsigned f) { con_putf("cvars\n"); }
void Cmd_CompleteAliasPrint(cmd_state_t *c, const char *p) { con_putf("aliases\n"); }

cachepic_t *Draw_CachePic_Flags(const char *path, unsigned flags) { return NULL; }
qbool Draw_IsPicLoaded(cachepic_t *pic) { return false; }
void DrawQ_Fill(float x, float y, float w, float h, float r, float g, float b, float a, int flags) { con_putf("fill\n"); }
void DrawQ_SuperPic(float x, float y, cachepic_t *pic, float width, float height, float s1, float t1, float r1, float g1, float b1, float a1, float s2, float t2, float r2, float g2, float b2, float a2, float s3, float t3, float r3, float g3, float b3, float a3, float s4, float t4, float r4, float g4, float b4, float a4, int flags) { }

float C_DrawQ_TextWidth_UntilWidth_TrackColors_Scale(const char *text, size_t *maxlen, float w, float h, float sw, float sh, int *outcolor, qbool ignorecolorcodes, const dp_font_t *fnt, float maxwidth);
float DrawQ_TextWidth_UntilWidth_TrackColors(const char *text, size_t *maxlen, float w, float h, int *outcolor, qbool ignore, const dp_font_t *fnt, float maxwidth) { return C_DrawQ_TextWidth_UntilWidth_TrackColors_Scale(text, maxlen, w, h, 1, 1, outcolor, ignore, fnt, maxwidth); }
float DrawQ_TextWidth_UntilWidth(const char *text, size_t *maxlen, float w, float h, qbool ignore, const dp_font_t *fnt, float maxwidth) { return DrawQ_TextWidth_UntilWidth_TrackColors(text, maxlen, w, h, NULL, ignore, fnt, maxwidth); }
float DrawQ_TextWidth(const char *text, size_t maxlen, float w, float h, qbool ignore, const dp_font_t *fnt) { return DrawQ_TextWidth_UntilWidth(text, &maxlen, w, h, ignore, fnt, 1000000000); }
int C_COM_Wordwrap(const char *string, size_t length, float continuationWidth, float maxWidth, COM_WordWidthFunc_t wordWidth, void *passthroughCW, COM_LineProcessorFunc processLine, void *passthroughPL);
int COM_Wordwrap(const char *string, size_t length, float continuationWidth, float maxWidth, COM_WordWidthFunc_t wordWidth, void *passthroughCW, COM_LineProcessorFunc processLine, void *passthroughPL) { return C_COM_Wordwrap(string, length, continuationWidth, maxWidth, wordWidth, passthroughCW, processLine, passthroughPL); }

float DrawQ_String(float x, float y, const char *text, size_t maxlen, float w, float h, float r, float g, float b, float a, int flags, int *outcolor, qbool ignore, const dp_font_t *fnt)
{
	size_t n = strnlen(text, maxlen ? maxlen : 1 << 30);
	if (con_quiet)
		return x + n * w;
	con_putf("draw %08x %08x %d %08x %08x %g %g %g %g %d %d %d %d \"", con_bits(x), con_bits(y), (int)maxlen, con_bits(w), con_bits(h), r, g, b, a, flags, outcolor ? *outcolor : -99, ignore, (int)(fnt - dp_fonts.f));
	con_put(text, n);
	con_put("\"\n", 2);
	x += DrawQ_TextWidth_UntilWidth_TrackColors(text, &maxlen, w, h, outcolor, ignore, fnt, 1000000000);
	con_maybe_print("draw");
	return x;
}

//==== what the test calls

typedef struct con_config_s
{
	double time, realtime;
	float textsize, notify, notifytime, notifysize, notifyalign, chattime, chatsize, chatwidth, chatrect_x, chatrect_y, conwidth, conheight, brightness, contrast, snapping;
	int chat, chatpos, chatrect, align_set, transfusion, developer, developer_extra, colortranslation, special, timestamps, terminal, dedicated, chatsound, teamsound, rcon, udp, logfile, stripcolors, recurse, utf8, vidwidth, vidheight, kerning, incmaps, generation, nickflags;
	dp_font_t *fonts;
	const char *timeformat;
}
con_config_t;

static void con_set(cvar_t *v, float f) { v->value = f; v->integer = (int)f; }
void con_test_config(const con_config_t *c)
{
	cl.time = c->time;
	host.realtime = c->realtime;
	con_set(&con_textsize, c->textsize);
	con_set(&con_notify, c->notify);
	con_set(&con_notifytime, c->notifytime);
	con_set(&con_notifysize, c->notifysize);
	con_set(&con_notifyalign, c->notifyalign);
	con_notifyalign.string = c->align_set ? "x" : "";
	con_set(&con_chattime, c->chattime);
	con_set(&con_chatsize, c->chatsize);
	con_set(&con_chatwidth, c->chatwidth);
	con_set(&con_chatrect_x, c->chatrect_x);
	con_set(&con_chatrect_y, c->chatrect_y);
	con_set(&vid_conwidth, c->conwidth);
	con_set(&vid_conheight, c->conheight);
	con_set(&r_textbrightness, c->brightness);
	con_set(&r_textcontrast, c->contrast);
	con_set(&r_font_size_snapping, c->snapping);
	con_set(&con_chat, c->chat);
	con_set(&con_chatpos, c->chatpos);
	con_set(&con_chatrect, c->chatrect);
	gamemode = c->transfusion ? GAME_TRANSFUSION : GAME_XONOTIC;
	con_set(&developer, c->developer);
	con_set(&developer_extra, c->developer_extra);
	con_set(&sys_colortranslation, c->colortranslation);
	con_set(&sys_specialcharactertranslation, c->special);
	con_set(&timestamps, c->timestamps);
	timeformat.string = c->timeformat;
	sys.outfd = c->terminal ? 1 : -1;
	cls.state = c->dedicated ? ca_dedicated : ca_connected;
	con_set(&con_chatsound, c->chatsound);
	con_set(&con_chatsound_team_mask, 40);
	con_chatsound_file.string = "talk.wav";
	con_chatsound_team_file.string = "talk2.wav";
	cl.foundteamchatsound = c->teamsound;
	rcon_redirect_sock = c->rcon ? (lhnetsocket_t *)1 : NULL;
	rcon_redirect_dest = c->rcon ? (lhnetaddress_t *)1 : NULL;
	log_dest_udp.string = c->udp ? "1.2.3.4 5.6.7.8" : "";
	log_file.string = c->logfile ? "log" : "";
	con_set(&log_file_stripcolors, c->stripcolors);
	condump_stripcolors.integer = c->stripcolors;
	con_recurse = c->recurse;
	vid.mode.width = c->vidwidth;
	vid.mode.height = c->vidheight;
	con_set(&r_font_kerning, c->kerning);
	con_set(&r_font_disable_incmaps, c->incmaps);
	xrs_font_generation = c->generation;
	con_set(&con_nickcompletion, 1);
	con_set(&con_nickcompletion_flags, c->nickflags);
	dp_fonts.f = c->fonts;
	dp_fonts.maxsize = 8;
	scr_conalpha.value = scr_conalphafactor.value = 1;
	con_set(&developer, c->developer);
}
void con_test_buffer(int textsize, int maxlines)
{
	free(con.text);
	free(con.lines);
	ConBuffer_Init(&con, textsize, maxlines, NULL);
	con_initialized = true;
	con_linewidth = 80;
}
void con_test_quiet(int q) { con_quiet = q; }
void con_test_print(unsigned mask, const char *s) { Con_MaskPrint(mask, s); }
void con_test_center(int width, const char *s) { Con_CenterPrintf(width, "%s", s); }
void con_test_centerprint(const char *s) { Con_CenterPrint(s); }
void con_test_linewidth(int w) { con_linewidth = w; }
void con_test_flushlog(void) { Log_DestBuffer_Flush(); }
void con_test_dump(void)
{
	cmd_state_t cmd;
	memset(&cmd, 0, sizeof(cmd));
	cmd.argc = 2;
	cmd.argv[0] = "condump";
	cmd.argv[1] = "file";
	Con_ConDump_f(&cmd);
}
void con_test_clear(void) { ConBuffer_Clear(&con); }
void con_test_addline(const char *s, int len, unsigned mask) { ConBuffer_AddLine(&con, s, len, mask); }
int con_test_findprev(unsigned must, unsigned mustnot, int start) { return ConBuffer_FindPrevLine(&con, must, mustnot, start); }
void con_test_clearnotify(void) { Con_ClearNotify(); }
// everything the buffer holds; not the serial numbers, which only one copy has
void con_test_state(void)
{
	con_putf("con %d %d %d\n", con.lines_first, con.lines_count, con_backscroll);
	for (int i = 0; i < con.lines_count; i++)
	{
		con_lineinfo_t *l = &CONBUFFER_LINES(&con, i);
		con_putf("line %d %d %u %a %d ", (int)(l->start - con.text), (int)l->len, l->mask, l->addtime, l->height);
		con_put(l->start, l->len);
	}
	con_put(con.text, con.textsize);
}
void con_test_drawnotify(int input) { key_dest = input ? key_message : key_game; Con_DrawNotify(); con_putf("input %d\n", chat_bufferpos); }
void con_test_drawconsole(int lines, int backscroll) { if (backscroll >= 0) con_backscroll = backscroll; key_consoleactive = 1; Con_DrawConsole(lines, false); con_putf("back %d\n", con_backscroll); }
void con_test_resize(void) { Con_CheckResize(); }
void con_test_input(int chat, const char *s, int pos, int insert, int mode)
{
	strcpy(chat ? chat_buffer : key_line, s);
	*(chat ? &chat_bufferpos : &key_linepos) = pos;
	key_insert = insert;
	chat_mode = mode;
}
void con_test_drawinput(int chat, float x, float y, float size) { key_consoleactive = 1; Con_DrawInput(!chat, x, y, size); }
void con_test_list(int k, int i, const char *s) { con_lists[k][i] = s; }
void con_test_players(int n, const char *const *names)
{
	static scoreboard_t scores[MAX_SCOREBOARD];
	cl.scores = scores;
	cl.maxclients = n;
	for (int i = 0; i < n; i++)
		dp_strlcpy(scores[i].name, names[i], sizeof(scores[i].name));
}
int con_test_complete(int chat)
{
	cmd_state_t cmd;
	int r;
	memset(&cmd, 0, sizeof(cmd));
	r = Con_CompleteCommandLine(&cmd, !chat);
	con_putf("complete %d ", r);
	con_put(chat ? chat_buffer : key_line, MAX_INPUTLINE);
	return r;
}
void con_test_maps(int n) { con_nmaps = n; }
void con_test_map(int i, const char *name, const void *data, int size, const char *ent)
{
	dp_strlcpy(con_mapname[i], name, sizeof(con_mapname[i]));
	memset(con_mapdata[i], 0, sizeof(con_mapdata[i]));
	con_mapsize[i] = size;
	if (size > 0)
		memcpy(con_mapdata[i], data, size);
	dp_strlcpy(con_mapent[i], ent, sizeof(con_mapent[i]));
}
void con_test_getmaplist(const char *s)
{
	char name[64];
	memset(name, '#', sizeof(name));
	con_putf("maplist %d ", GetMapList(s, name, sizeof(name)));
	con_put(name, sizeof(name));
}
const char *con_test_log(int *n) { *n = con_outlen; con_outlen = 0; return con_out; }
