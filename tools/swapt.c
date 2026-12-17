#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
static double T[400000];static int n,armed=1;
static void out(void){FILE*f=fopen(getenv("SWAPT"),"w");if(!f)return;for(int i=0;i<n;i++)fprintf(f,"%.7f\n",T[i]);fclose(f);}
void SDL_GL_SwapWindow(void*w){static void(*r)(void*);if(!r){r=dlsym(RTLD_NEXT,"SDL_GL_SwapWindow");atexit(out);}r(w);armed=1;}
int SDL_PollEvent(void*e){static int(*r)(void*);if(!r)r=dlsym(RTLD_NEXT,"SDL_PollEvent");if(armed){armed=0;struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);if(n<400000)T[n++]=t.tv_sec+t.tv_nsec*1e-9;}return r(e);}
