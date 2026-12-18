// samp out.txt cmd... : samples user IPs (with callchain) of child tree; "K addr" after a sample is the word at
// the stack pointer, the return address of a leaf function that keeps no frame pointer (memcpy & co)
#define _GNU_SOURCE
#include <linux/perf_event.h>
#include <sys/syscall.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <poll.h>
#include <unistd.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
#include <time.h>
#define PG 4096
#define N 256
int main(int c,char**v){int nc=sysconf(_SC_NPROCESSORS_ONLN);int go[2];pipe(go);pid_t p=fork();if(!p){char x;close(go[1]);read(go[0],&x,1);execvp(v[2],v+2);_exit(127);}
int fd[64];char*m[64];struct perf_event_attr a;memset(&a,0,sizeof a);a.size=sizeof a;a.type=PERF_TYPE_HARDWARE;a.config=PERF_COUNT_HW_CPU_CYCLES;a.freq=1;a.sample_freq=2500;a.sample_type=PERF_SAMPLE_IP|PERF_SAMPLE_TID|PERF_SAMPLE_TIME|PERF_SAMPLE_CALLCHAIN|PERF_SAMPLE_STACK_USER;a.sample_stack_user=8;a.exclude_callchain_kernel=1;a.exclude_kernel=1;a.exclude_hv=1;a.inherit=1;a.mmap=1;a.disabled=1;a.enable_on_exec=1;a.use_clockid=1;a.clockid=CLOCK_MONOTONIC;
FILE*o=fopen(v[1],"w");struct pollfd pf[64];
for(int i=0;i<nc;i++){fd[i]=syscall(SYS_perf_event_open,&a,p,i,-1,0);if(fd[i]<0){perror("open");return 1;}m[i]=mmap(0,(N+1)*PG,PROT_READ|PROT_WRITE,MAP_SHARED,fd[i],0);if(m[i]==MAP_FAILED){perror("mmap");kill(p,9);return 1;}pf[i].fd=fd[i];pf[i].events=POLLIN;}
write(go[1],"x",1);int done=0,s;while(1){poll(pf,nc,50);for(int i=0;i<nc;i++){struct perf_event_mmap_page*h=(void*)m[i];uint64_t head=__atomic_load_n(&h->data_head,__ATOMIC_ACQUIRE),t=h->data_tail;char*d=m[i]+PG;static char b[70000];while(t<head){for(int k=0;k<8;k++)b[k]=d[(t+k)%(N*PG)];struct perf_event_header*e=(void*)b;int sz=e->size;for(int k=8;k<sz;k++)b[k]=d[(t+k)%(N*PG)];
if(e->type==PERF_RECORD_SAMPLE){uint64_t*q=(void*)(b+8);uint32_t*id=(void*)(q+1);uint64_t n=q[3];fprintf(o,"S %u %lu %lx",id[1],q[2],q[0]);for(uint64_t k=0;k<n&&k<14;k++)if(q[4+k]<0xffffffffffff0000ull)fprintf(o," %lx",q[4+k]);fputc('\n',o);uint64_t*st=q+4+n;if(st[0]>=8&&st[2]>=8)fprintf(o,"K %lx\n",st[1]);}
else if(e->type==PERF_RECORD_MMAP){uint32_t*id=(void*)(b+8);uint64_t*q=(void*)(id+2);fprintf(o,"M %lx %lx %lx %s\n",q[0],q[1],q[2],(char*)(q+3));}
else if(e->type==PERF_RECORD_LOST)fprintf(o,"L\n");
t+=sz;}__atomic_store_n(&h->data_tail,t,__ATOMIC_RELEASE);}
if(done)break;if(waitpid(p,&s,WNOHANG)==p)done=1;}fclose(o);return 0;}
