#include <stdlib.h>
#include <linux/perf_event.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
static int op(uint64_t c){struct perf_event_attr a;memset(&a,0,sizeof a);a.size=sizeof a;a.type=PERF_TYPE_HARDWARE;a.config=c;a.disabled=1;a.enable_on_exec=1;a.inherit=1;a.exclude_kernel=1;a.exclude_hv=1;return syscall(SYS_perf_event_open,&a,0,-1,-1,0);}
int main(int c,char**v){int f[3]={op(PERF_COUNT_HW_INSTRUCTIONS),op(PERF_COUNT_HW_CPU_CYCLES),op(PERF_COUNT_HW_CACHE_MISSES)};uint64_t r[3]={0};
pid_t p=fork();if(!p){execvp(v[1],v+1);_exit(127);}int s;waitpid(p,&s,0);for(int i=0;i<3;i++)if(read(f[i],r+i,8)<0)r[i]=0;
FILE*o=fopen(getenv("PSTAT_OUT")?getenv("PSTAT_OUT"):"pstat.out","w");fprintf(o,"%.3f Ginstr %.3f Gcyc %.2f Mmiss\n",r[0]/1e9,r[1]/1e9,r[2]/1e6);fclose(o);return WEXITSTATUS(s);}
