#!/usr/bin/env python3
"""Genera difftest32.c: como gen.py, para codigo de 32 bits (JIT32 e interprete clasico).

Se compila con gcc -m32 y se ejecuta de forma nativa, en un nucleo de 64 bits de v64 (modo
compatibilidad) y en uno de 32. Cada prueba repite lo suficiente para que el JIT la compile."""
CF, PF, AF, ZF, SF, OF = 1, 4, 0x10, 0x40, 0x80, 0x800
AR, LO, SH, MU = CF|PF|AF|ZF|SF|OF, CF|PF|ZF|SF|OF, CF|PF|ZF|SF, CF|OF
T = []
def t(name, body): T.append((name.replace(" ", "_"), body))
def rr(name, asm, fl):  # eax, ecx, edx de entrada; eax, edx de salida
    t(name, f'uint32_t a=R(i),c=R(i+3),d=R(i+5),f; __asm__ volatile("{asm}; pushfl; popl %2":"+a"(a),"+d"(d),"=&r"(f),"+c"(c)::"cc","memory"); M(a);M(d);M(c);M(f&{fl:#x});')
S = {32: ("l", "eax", "ecx"), 16: ("w", "ax", "cx"), 8: ("b", "al", "cl")}
for z, (s, a, c) in S.items():
    for op in "add sub and or xor cmp test".split(): rr(op+s, f"{op}{s} %%{c}, %%{a}", LO if op in ("and","or","xor","test") else AR)
    for op in "adc sbb".split():
        rr(op+s, f"stc; {op}{s} %%{c}, %%{a}", AR); rr(op+s+"_nc", f"clc; {op}{s} %%{c}, %%{a}", AR)
    for op in "inc dec neg not".split(): rr(op+s, f"stc; {op}{s} %%{a}" if op != "not" else f"cmp %%ecx, %%eax; not{s} %%{a}", AR)
    for op in "shl shr sar".split(): rr(op+s, f"and $7, %%ecx; or $1, %%ecx; {op}{s} %%cl, %%{a}", SH)
    for op in "rol ror rcl rcr".split(): rr(op+s, f"and $7, %%ecx; or $1, %%ecx; stc; {op}{s} %%cl, %%{a}", CF)
    rr("mul"+s, f"mul{s} %%{c}", MU); rr("imul"+s, f"imul{s} %%{c}", MU)
    rr("xadd"+s, f"xadd{s} %%{c}, %%{a}", AR); rr("cmpxchg"+s, f"cmpxchg{s} %%{c}, %%{a}", ZF)
for op in "imul bsf bsr bt bts btr btc".split():
    rr(op+"l_rr", f"or $1, %%ecx; {op}l %%ecx, %%eax", {"imul":MU,"bsf":ZF,"bsr":ZF}.get(op, CF))
rr("shld", "shldl $5, %%ecx, %%eax", SH); rr("shrd", "shrdl $9, %%ecx, %%eax", SH); rr("bswap", "bswap %%eax", 0); rr("popcnt", "popcntl %%ecx, %%eax", LO)
rr("divl", "or $1, %%ecx; xor %%edx, %%edx; divl %%ecx", 0); rr("idivl", "or $3, %%ecx; cltd; shr $1, %%eax; xor %%edx, %%edx; idivl %%ecx", 0)
for op in "cbtw cwtl cwtd cltd xlatb_no lahf cld".split()[:4] + ["lahf"]: rr(op, op, 0 if op != "lahf" else 0) if op != "lahf" else rr("lahf", "cmp %%ecx, %%eax; lahf; and $0xD5FF, %%eax", 0)
for op in "daa das aaa aas".split(): rr(op, f"add %%cl, %%al; {op}; ", CF|AF if op[1]=="a" and op!="daa" else CF)
rr("aam", "aam; and $0xFFFF, %%eax", 0); rr("aad", "aad; and $0xFFFF, %%eax", 0)
for cc in "e ne b ae l ge le g s ns o p a be".split():
    rr("cmov"+cc, f"cmp %%ecx, %%eax; cmov{cc} %%edx, %%eax", 0); rr("set"+cc, f"cmp %%ecx, %%eax; set{cc} %%al", 0)
rr("pusha", "pusha; addl $7, (%%esp); addl $9, 28(%%esp); popa", 0); rr("enter", "push %%ebp; enter $16, $0; mov %%eax, -4(%%ebp); mov -4(%%ebp), %%edx; leave; pop %%ebp", 0)
rr("lea", "lea 13(%%eax,%%ecx,4), %%edx; lea -5(,%%eax,8), %%eax", 0); rr("xchg", "xchg %%al, %%ah; xchg %%ecx, %%eax", 0)
rr("cmpxchg8b", "push %%ebx; mov %%ecx, %%ebx; sub $8, %%esp; mov %%eax, (%%esp); mov %%edx, 4(%%esp); lock cmpxchg8b (%%esp); pop %%eax; pop %%edx; pop %%ebx", ZF)
t("rep_movs", 'static uint8_t p[300],q[300]; for(int k=0;k<300;k++)p[k]=k*i; void*s=p+i%7,*d=q+i%5; uint32_t n=i%60; __asm__ volatile("rep movsl":"+S"(s),"+D"(d),"+c"(n)::"memory"); n=i%31; __asm__ volatile("rep stosb":"+D"(d),"+c"(n):"a"(i):"memory"); for(int k=0;k<300;k+=4)M(*(uint32_t*)(q+k));')
t("rep_scas", 'static uint8_t p[300]; for(int k=0;k<299;k++)p[k]=1+k*i%250; p[299]=0; uint8_t*d=p; uint32_t n=300; __asm__ volatile("repne scasb":"+D"(d),"+c"(n):"a"(1+i%250):"cc"); M(d-p);M(n);')
X = "addps subps mulps divps minps maxps sqrtps addss mulss divss sqrtss andps orps xorps andnps unpcklps unpckhps addpd subpd mulpd divpd sqrtpd addsd subsd mulsd divsd paddb paddw paddd paddq psubb psubw psubd psubq pmullw pmulhw pmuludq pand por pxor pandn pcmpeqb pcmpeqw pcmpeqd pcmpgtb pcmpgtw pcmpgtd packsswb packssdw packuswb punpcklbw punpcklwd punpckldq punpcklqdq punpckhbw punpckhqdq psadbw pmaddwd pavgb paddsb paddusw psubsw pminub pmaxsw psllw pslld psllq psrlw psrld psrlq psraw psrad cvtps2dq cvttps2dq cvtdq2ps cvtps2pd cvtpd2ps cvtsd2ss cvtss2sd movhlps movlhps".split()
for op in X:
    ff = "pd" in op[-2:] or "sd" in op[-2:]
    fill = "F" if op[0] != "p" else "V"
    pre = "and $15, %%eax; movd %%eax, %%xmm1; " if op[:4] in ("psll", "psrl", "psra") else ""
    t(op, f'uint32_t x[4],y[4],r[4]; {fill}{"D" if ff and fill=="F" else ""}(x,i); {fill}{"D" if ff and fill=="F" else ""}(y,i+3); __asm__ volatile("movups %1,%%xmm0; movups %2,%%xmm1; {pre}{op} %%xmm1,%%xmm0; movups %%xmm0,%0":"=m"(r):"m"(x),"m"(y),"a"(i):"xmm0","xmm1","cc"); for(int k=0;k<4;k++)M(r[k]);')
for op, im in [("shufps", 0x1B), ("pshufd", 0x4E), ("pshuflw", 0xB1), ("pshufhw", 0x27), ("cmpltps", None), ("cmpeqps", None), ("cmpnlesd", None)]:
    a = f"${im}, " if im is not None else ""
    t(op, f'uint32_t x[4],y[4],r[4]; F(x,i); F(y,i+3); __asm__ volatile("movups %1,%%xmm0; movups %2,%%xmm1; {op} {a}%%xmm1,%%xmm0; movups %%xmm0,%0":"=m"(r):"m"(x),"m"(y):"xmm0","xmm1"); for(int k=0;k<4;k++)M(r[k]);')
for op in "ucomisd comisd".split(): t(op, f'uint32_t x[4],y[4],f; FD(x,i); FD(y,i+3); __asm__ volatile("movups %1,%%xmm0; {op} %2,%%xmm0; pushfl; pop %0":"=r"(f):"m"(x),"m"(y):"xmm0","cc"); M(f&0x45);')
for op in "faddp fsubp fsubrp fmulp fdivp fdivrp".split():
    t(op, f'uint32_t x[4],y[4]; double r; FD(x,i); FD(y,i+3); __asm__ volatile("fldl %1; fldl %2; {op}; fstpl %0":"=m"(r):"m"(x),"m"(y)); MD(r);')
for op in "fsqrt frndint fabs fchs".split(): t(op, f'uint32_t x[4]; double r; FD(x,i); __asm__ volatile("fldl %1; fabs; {op}; fstpl %0":"=m"(r):"m"(x)); MD(r);')
t("fild_fist", 'int32_t a=R(i),r; int64_t b=(int64_t)R(i)<<20,q; __asm__ volatile("fildl %2; fistpl %0; fildll %3; fistpll %1":"=m"(r),"=m"(q):"m"(a),"m"(b)); M(r);M(q);M(q>>32);')
t("fcomi", 'uint32_t x[4],y[4],f; FD(x,i); FD(y,i+3); __asm__ volatile("fldl %2; fldl %1; fcomip; fstp %%st(0); pushfl; pop %0":"=r"(f):"m"(x),"m"(y):"cc"); M(f&0x45);')

print(r'''#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <signal.h>
#include <unistd.h>
#include <sys/wait.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <asm/ldt.h>
#define ITER 4000
static uint32_t H; static void M(uint32_t v){for(int k=0;k<4;k++){H^=v>>k*8&255;H*=16777619;}}
static void MD(double d){uint32_t x[2];memcpy(x,&d,8);if(d!=d){x[0]=0;x[1]=0x7ff80000;}M(x[0]);M(x[1]);}
static uint32_t R(uint32_t i){static const uint32_t e[]={0,1,2,0x7f,0x80,0xff,0x7fff,0x8000,0xffff,0x7fffffff,0x80000000,0xffffffff,0xfffffffe,0x80000001};i*=2654435761u;i^=i>>15;i*=2246822519u;i^=i>>13;return i%5?i:e[(i>>8)%14];}
static void V(uint32_t*x,int i){for(int k=0;k<4;k++)x[k]=R(i*4+k);}
static void F(uint32_t*x,int i){for(int k=0;k<4;k++){float f=(int32_t)R(i*4+k)/1000.0f;memcpy(x+k,&f,4);}}
static void FD(uint32_t*x,int i){for(int k=0;k<2;k++){double f=(int32_t)R(i*4+k)/1000.0;memcpy(x+2*k,&f,8);}}
''')
for n, b in T: print(f"static void T_{n}(void){{for(int i=0;i<ITER;i++){{{b}}}}}")
print(r'''
/* --- transiciones de modo --- */
extern char g64[], g32[];
/* de 32 a 64 bits y vuelta por saltos lejanos (lo que hace WoW64 en cada llamada al sistema) */
__asm__(".text\n.globl g64\ng64: .code64\n movabs $0x1122334455667788,%rax\n add %rcx,%rax\n mov %rax,%rdx\n shr $32,%rdx\n .byte 0xff,0x2c,0x25\n .long back\n .code32\n.data\nback: .long g32\n .word 0x23\n.text");
static int is64(void){uint16_t cs;__asm__("mov %%cs,%0":"=r"(cs));return cs==0x23;}
static void T_wow64(void){if(!is64()){uint64_t v=0;for(uint32_t i=0;i<ITER;i++){v=0x1122334455667788ull+i;M(v);M(v>>32);}return;}
 for(uint32_t i=0;i<ITER;i++){uint32_t a,d;__asm__ volatile("push %%ebx; push %%esi; ljmp $0x33,$g64; .globl g32; g32: pop %%esi; pop %%ebx":"=a"(a),"=d"(d):"c"(i):"cc","memory");M(a);M(d);}}
static volatile uint32_t nsig; static void h(int s,siginfo_t*si,void*u){(void)s;(void)u;nsig++;M((uintptr_t)si->si_addr);mprotect((void*)((uintptr_t)si->si_addr&~4095u),4096,3);}
static void T_fallos_de_pagina(void){struct sigaction sa;memset(&sa,0,sizeof sa);sa.sa_sigaction=h;sa.sa_flags=SA_SIGINFO;sigaction(SIGSEGV,&sa,0);
 uint8_t*p=mmap((void*)0x20000000,4096*64,0,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED,-1,0);uint32_t s=0;for(int r=0;r<20;r++){for(int i=0;i<4096*64;i+=13){p[i]+=i+r;s+=p[i];}if(r%4==0)mprotect(p,4096*64,0);}M(s);M(nsig);}
static __thread uint32_t tls=5; static void T_tls_y_syscalls(void){for(int i=0;i<3000;i++){tls+=getppid()!=0;tls=tls*3+i;}M(tls);}
static void T_int80(void){for(int i=0;i<3000;i++){int r;__asm__ volatile("int $0x80":"=a"(r):"0"(SYS_getpid):"memory");M(r==getpid());}}
static void T_segmento_ldt(void){static uint32_t z[4];for(int i=0;i<200;i++){struct user_desc u;memset(&u,0,sizeof u);u.entry_number=i%8;u.base_addr=(uintptr_t)z;u.limit=15;u.seg_32bit=1;u.useable=1;
 if(syscall(SYS_modify_ldt,1,&u,sizeof u)){M(1);continue;}z[2]=i*77;uint32_t r;__asm__ volatile("push %%fs; mov %1,%%fs; mov %%fs:8,%0; pop %%fs":"=&r"(r):"r"((i%8)*8|7));M(r==(uint32_t)i*77);}}
static void T_smc(void){uint8_t*c=mmap(0,4096,7,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);for(int i=0;i<300;i++){c[0]=0xb8;memcpy(c+1,&i,4);c[5]=0xc3;for(int k=0;k<200;k++)M(((int(*)(void))c)());}}
static struct{const char*n;void(*f)(void);}T[]={''')
for n, _ in T: print(f'{{"{n}",T_{n}}},')
print(r'''{"wow64",T_wow64},{"fallos_de_pagina",T_fallos_de_pagina},{"tls_y_syscalls",T_tls_y_syscalls},{"int80",T_int80},{"segmento_ldt",T_segmento_ldt},{"smc",T_smc}};
int main(int c,char**v){for(unsigned k=0;k<sizeof T/sizeof*T;k++){if(c>1&&strcmp(v[1],T[k].n))continue;fflush(stdout);if(!fork()){H=2166136261u;alarm(120);T[k].f();printf("%s %08x\n",T[k].n,H);fflush(stdout);_exit(0);}int st;wait(&st);if(st)printf("%s MUERTO%d\n",T[k].n,WTERMSIG(st));}puts("FIN32");}''')
