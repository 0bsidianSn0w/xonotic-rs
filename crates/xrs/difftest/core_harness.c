// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// Behind fs.c, filematch.c and wad.c: an engine that only logs, and the functions tests/core_diff.rs calls, as a table.
// difftest/core.rs compiles all of it twice, as the original C (coreref_*) and with the Rust port (corexrs_*). Both sides
// print into the log of the collision reference and allocate from the counter of difftest/fsys.rs, as the port does.

extern long C_fsys_live;

void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t alignment, const char *filename, int fileline)
{
	if (old) abort();
	if (!size)
		return NULL;
	C_fsys_live++;
	return (calloc)(1, size);
}
void _Mem_Free(void *data, const char *filename, int fileline)
{
	// (the engine tells developers the line in the C, which the port doesn't have)
	if (!data)
		return;
	C_fsys_live--;
	(free)(data);
}
char *_Mem_strdup(mempool_t *pool, const char *s, const char *filename, int fileline)
{
	size_t n = strlen(s) + 1;
	return (char *)memcpy(_Mem_Alloc(pool, NULL, n, 16, "", 0), s, n);
}
mempool_t *_Mem_AllocPool(const char *name, unsigned flags, mempool_t *parent, const char *filename, int fileline) { return NULL; }
void _Mem_FreePool(mempool_t **pool, const char *filename, int fileline) {}
mempool_t *tempmempool, *zonemempool;

client_static_t cls;
server_t sv;
sys_t sys;
gamemode_t gamemode, com_startupgamegroup;
char com_modname[MAX_OSPATH];
const char *gamedirname1, *gamedirname2, *gamescreenshotname = "shot", *gameuserdirname = "user";
int con_linewidth;
int image_width, image_height;
cmd_state_t *cmd_local;
cvar_t developer_extra, developer_loading, developer_loadfile, registered;

void Sys_Print(const char *s, size_t n) { Con_Printf("[terminal %s]", s); }
void Con_Print(const char *s) { Con_Printf("%s", s); }
void Host_Error(const char *f, ...) { fprintf(stderr, "Host_Error: %s\n", f); abort(); }
void Sys_Error(const char *f, ...) { fprintf(stderr, "Sys_Error: %s\n", f); abort(); }
static const char *h_parm;
int Sys_CheckParm(const char *parm) { return h_parm && !strcmp(parm, h_parm); }
void Cmd_AddCommand(unsigned flags, const char *name, xcommand_t function, const char *description) {}
void Cvar_RegisterVariable(cvar_t *v) {}
void Cvar_SetQuick(cvar_t *v, const char *s) { Con_Printf("[%s = %s]", v->name ? v->name : "?", s); }
void Cvar_SetValueQuick(cvar_t *v, float f) { v->integer = (int)f; Con_Printf("[value %f]", f); }
void COM_InitGameType(void) {}
addgamedirs_t COM_ChangeGameTypeForGameDirs(unsigned n, const char *dirs[], qbool failmissing, qbool init)
{
	return FS_SetGameDirs(n, dirs, failmissing, !init);
}
void Host_SaveConfig(const char *file) { Con_Printf("[save %s]", file); }
void CL_Disconnect(void) { Con_Printf("[disconnect]"); }
void S_UnloadAllSounds_f(cmd_state_t *cmd) { Con_Printf("[sounds]"); }
void Cbuf_InsertText(cmd_state_t *cmd, const char *text) { Con_Printf("[insert %s]", text); }
qbool Thread_HasThreads(void) { return false; }
void *_Thread_CreateMutex(const char *f, int l) { return NULL; }
void _Thread_DestroyMutex(void *m, const char *f, int l) {}
int _Thread_LockMutex(void *m, const char *f, int l) { Con_Printf("("); return 0; }
int _Thread_UnlockMutex(void *m, const char *f, int l) { Con_Printf(")"); return 0; }

// ---- what the test calls

static void H_Init(const char *base, const char *user, const char *game1, const char *game2)
{
	fs_mutex = &fs_mutex;
	// (wad.c sees by it whether its list exists)
	cls.permanentmempool = (mempool_t *)&cls;
	strcpy(fs_basedir, base);
	strcpy(fs_userdir, user);
	gamedirname1 = game1;
	gamedirname2 = game2;
	fs_numgamedirs = 0;
	*fs_gamedir = 0;
	registered.integer = 0;
	gamemode = GAME_NORMAL;
	scr_screenshot_name.name = "scr_screenshot_name";
}
static void H_Set(int extra, int loading, int loadfile, int mark, int unload, int linewidth, const char *parm)
{
	developer_extra.integer = extra;
	developer_loading.integer = loading;
	developer_loadfile.integer = loadfile;
	fs_empty_files_in_pack_mark_deletions.integer = mark;
	fs_unload_dlcache.integer = unload;
	con_linewidth = linewidth;
	h_parm = parm;
}
static void H_SelfPack(const char *path)
{
	fs_selfpack = FS_LoadPackPK3FromFD(path, open(path, O_RDONLY), false);
}
static void H_Shutdown(void)
{
	W_UnloadAll();
	FS_ClearSearchPath();
	if (fs_selfpack)
	{
		close(fs_selfpack->handle);
		if (fs_selfpack->files)
			Mem_Free(fs_selfpack->files);
		Mem_Free(fs_selfpack);
		fs_selfpack = NULL;
	}
	if (fs_all_gamedirs)
		Mem_Free(fs_all_gamedirs);
	fs_all_gamedirs = NULL;
	fs_all_gamedirs_count = 0;
}
static void H_Command(int which, int argc, const char **argv)
{
	static void (*const commands[])(cmd_state_t *) = {FS_Path_f, FS_Dir_f, FS_Ls_f, FS_Which_f, FS_GameDir_f, FS_Rescan_f};
	static cmd_state_t cmd;
	int i;
	cmd.argc = argc;
	for (i = 0; i < argc; i++)
		cmd.argv[i] = argv[i];
	commands[which](&cmd);
}
static int H_SetGameDirs(int n, const char **dirs, qbool failmissing, qbool abortonfail) { return FS_SetGameDirs(n, dirs, failmissing, abortonfail); }
static const char *H_GameDirs(int i) { return i < fs_numgamedirs ? fs_gamedirs[i] : NULL; }
static const char *H_AllGameDirs(int i, int description) { return i < fs_all_gamedirs_count ? description ? fs_all_gamedirs[i].description : fs_all_gamedirs[i].name : NULL; }
static qbool H_Missing(const char *p) { return p == fs_checkgamedir_missing; }
static const char *H_GameDir(void) { return fs_gamedir; }
static unsigned char *H_ConvertWAD3(unsigned char *data, int size)
{
	sizebuf_t sb;
	MSG_InitReadBuffer(&sb, data, size);
	return W_ConvertWAD3TextureBGRA(&sb);
}
static void H_ImageSize(int *w, int *h, qbool set)
{
	if (set) { image_width = *w; image_height = *h; }
	else { *w = image_width; *h = image_height; }
}
static void H_Free(void *p) { Mem_Free(p); }
static qfile_t *H_FileFromData(const unsigned char *data, size_t size) { return FS_FileFromData(data, size, true); }

const void *const *Core_H_Api(void)
{
	// in the order of struct Api in tests/core_diff.rs
	static const void *const api[] = {
		H_Init, H_Set, H_SelfPack, H_Shutdown, H_Command, H_SetGameDirs, H_GameDirs, H_AllGameDirs, H_Missing, H_GameDir,
		H_ConvertWAD3, H_ImageSize, H_Free, H_FileFromData,
		FS_Rescan, FS_AddPack, FS_UnloadPacks_dlcache, FS_CheckGameDir, FS_SysOpen, FS_OpenRealFile, FS_OpenVirtualFile,
		FS_Close, FS_RemoveOnClose, FS_Read, FS_Write, FS_Getc, FS_UnGetc, FS_Seek, FS_Tell, FS_FileSize, FS_Print,
		FS_LoadFile, FS_SysLoadFile, FS_WriteFileInBlocks, FS_FileType, FS_FileExists, FS_WhichPack, FS_CRCFile, FS_Deflate,
		FS_Inflate, FS_SanitizePath, FS_CreatePath, FS_CheckNastyPath,
		W_UnloadAll, W_GetLumpName, W_LoadTextureWadFile, W_GetTextureBGRA,
	};
	return api;
}
