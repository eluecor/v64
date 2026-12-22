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

# --- SSSE3, SSE4, AES, SHA, AVX, AVX2, FMA, F16C y BMI en 32 bits (las ejecuta el interprete de 64) ---
def x2(name, asm, n=4, fill="V", out=None, clob=""):
    """xmm0/xmm1 (o ymm si n=8) de entrada, %3 = memoria con el segundo operando; resultado en xmm0/ymm0"""
    mv = "vmovups" if n == 8 else "movups"; r = "ymm" if n == 8 else "xmm"
    more = f"{fill}(x+4,i+7);{fill}(y+4,i+9);" if n == 8 else ""
    end = ";vzeroupper" if n == 8 else ""
    t(name, f'uint32_t x[8],y[8] __attribute__((aligned(16))),r[8]; {fill}(x,i); {fill}(y,i+3); {more} __asm__ volatile("{mv} %1,%%{r}0; {mv} %2,%%{r}1; {asm}; {mv} %%{r}0,%0{end}":"=m"(r):"m"(x),"m"(y),"m"(*y),"a"(i):"xmm0","xmm1","xmm2","ecx","edx","cc","memory"); for(int k=0;k<{n};k++)M(r[k]);')
for op in "pshufb phaddw phaddd phaddsw phsubw phsubd pabsb pabsw pabsd psignb psignw psignd pmulhrsw pmaddubsw pminsb pminsd pminuw pminud pmaxsb pmaxsd pmaxuw pmaxud pmulld pmuldq pcmpeqq pcmpgtq packusdw pmovzxbw pmovzxwd pmovsxbd pmovsxdq phminposuw aesenc aesenclast aesdec aesdeclast aesimc sha1msg1 sha1nexte sha256msg1 sha256msg2".split():
    x2("m_"+op, f"{op} %%xmm1,%%xmm0")
    if op in ("pshufb", "pmulld", "aesenc", "pmovzxbw", "pminud"): x2("m_"+op+"_mem", f"{op} %3,%%xmm0")
for op, im in (("palignr", 5), ("pblendw", 0xA5), ("mpsadbw", 5), ("pclmulqdq", 1), ("aeskeygenassist", 7), ("sha1rnds4", 2), ("pcmpistrm", 0x44)): x2("m_"+op, f"{op} ${im},%%xmm1,%%xmm0"); x2("m_"+op+"_mem", f"{op} ${im},%3,%%xmm0")
for op, im in (("roundps", 1), ("roundps", 2), ("blendps", 5), ("insertps", 0x5A), ("dpps", 0xF1)): x2(f"m_{op}_{im}", f"{op} ${im},%%xmm1,%%xmm0", fill="F")
for op, im in (("roundsd", 3), ("roundpd", 1), ("blendpd", 2), ("dppd", 0x31)): x2(f"m_{op}_{im}", f"{op} ${im},%%xmm1,%%xmm0", fill="FD")
x2("m_pinsr", "pinsrd $1,%%eax,%%xmm0; pinsrb $13,%%eax,%%xmm0; pinsrd $3,%3,%%xmm0"); x2("m_pextr", "pextrd $2,%%xmm1,%%ecx; pextrb $5,%%xmm1,%%edx; add %%ecx,%%edx; pinsrd $0,%%edx,%%xmm0")
x2("m_blendv", "movdqa %%xmm0,%%xmm2; pshufd $0x1b,%%xmm1,%%xmm0; pblendvb %%xmm0,%%xmm1,%%xmm2; blendvps %%xmm0,%%xmm2,%%xmm1; movdqa %%xmm1,%%xmm0")
x2("m_ptest", "ptest %%xmm1,%%xmm0; sete %%cl; setb %%dl; movzbl %%cl,%%ecx; movzbl %%dl,%%edx; pinsrd $0,%%ecx,%%xmm0; pinsrd $1,%%edx,%%xmm0")
x2("m_pcmpestri", "mov $11,%%eax; mov $9,%%edx; pcmpestri $0x0c,%%xmm1,%%xmm0; seto %%dl; setb %%dh; movzwl %%dx,%%edx; and $0x101,%%edx; pinsrd $0,%%ecx,%%xmm0; pinsrd $1,%%edx,%%xmm0")
for op in "vpaddd vpsubb vpmulld vpshufb vpand vpxor vpcmpeqb vpcmpgtd vpunpcklbw vpackssdw vpminub vpmaxsd vpsllvd vpsrlvq vpsravd vpermd vphaddw vpsignw vpmaddwd vpsadbw".split():
    x2("y_"+op, f"{op} %%ymm1,%%ymm0,%%ymm0", 8)
    if op in ("vpaddd", "vpcmpeqb", "vpermd"): x2("y_"+op+"_mem", f"{op} %3,%%ymm1,%%ymm0", 8)
for op in "vaddps vmulps vdivps vminps vmaxps vsubps vunpckhps".split(): x2("y_"+op, f"{op} %%ymm1,%%ymm0,%%ymm0", 8, "F")
for op in "vaddpd vmulpd vdivpd vfmadd231pd vfmsub213pd vfnmadd132pd vaddsd vsqrtsd vfmadd213sd".split():
    q = "xmm" if op[-2:] == "sd" else "ymm"; x2("y_"+op, f"{op} %%{q}1,%%{q}0,%%{q}0", 8, "FD")
for op in "vfmadd231ps vfnmsub213ps vfmaddsub132ps".split(): x2("y_"+op, f"{op} %%ymm1,%%ymm0,%%ymm0", 8, "F")
for op, im in (("vpalignr", 7), ("vpblendd", 0x5A), ("vperm2i128", 0x21), ("vshufps", 0x4E), ("vpblendw", 0x33)): x2("y_"+op, f"{op} ${im},%%ymm1,%%ymm0,%%ymm0", 8)
for nm, a in (("vpermq", "vpermq $0x1b,%%ymm1,%%ymm0"), ("vpbroadcastd", "vpbroadcastd %3,%%ymm0"), ("vpbroadcastb", "vpbroadcastb %%xmm1,%%ymm0"), ("vextracti128", "vextracti128 $1,%%ymm1,%%xmm0"),
              ("vinserti128", "vinserti128 $1,%3,%%ymm0,%%ymm0"), ("vpblendvb", "vpslld $3,%%ymm1,%%ymm2; vpblendvb %%ymm2,%%ymm1,%%ymm0,%%ymm0"), ("vpslldq", "vpslldq $5,%%ymm1,%%ymm0"),
              ("vpmovmskb", "vpmovmskb %%ymm1,%%ecx; vmovd %%ecx,%%xmm0"), ("vptest", "vptest %%ymm1,%%ymm0; sete %%cl; movzbl %%cl,%%ecx; vpinsrd $0,%%ecx,%%xmm0,%%xmm0"),
              ("alto_conservado", "vpcmpeqd %%ymm0,%%ymm0,%%ymm0; pxor %%xmm0,%%xmm0; paddd %%xmm1,%%xmm0"), ("vzeroupper", "vzeroupper; vpaddd %%ymm1,%%ymm0,%%ymm0"),
              ("vcvtph2ps", "vcvtps2ph $0,%%ymm1,%%xmm0; vcvtph2ps %%xmm0,%%ymm0"),
              ("vpgatherdd", "vpcmpeqd %%ymm2,%%ymm2,%%ymm2; vpsrld $29,%%ymm1,%%ymm1; lea %1,%%ecx; vpgatherdd %%ymm2,(%%ecx,%%ymm1,4),%%ymm0"),
              ("vpgatherdd_desp", "vpcmpeqd %%xmm2,%%xmm2,%%xmm2; vpsrld $30,%%xmm1,%%xmm1; lea 16+%1,%%ecx; vpgatherdd %%xmm2,-16(%%ecx,%%xmm1,4),%%xmm0"),
              ("vmaskmov", "vpmaskmovd %3,%%ymm1,%%ymm0"), ("vcvtsi", "vcvtsi2sd %%eax,%%xmm1,%%xmm0; vcvttsd2si %%xmm0,%%ecx; vpinsrd $2,%%ecx,%%xmm0,%%xmm0")):
    x2("y_"+nm, a, 8, "F" if "ph2ps" in nm else "V")
for op, fl in (("vhaddps", "F"), ("vhsubps", "F"), ("vhaddpd", "FD"), ("vhsubpd", "FD"), ("vaddsubps", "F"), ("vfmsubadd213pd", "FD"), ("vpmuldq", "V"), ("vphsubsw", "V")): x2("y_"+op, f"{op} %%ymm1,%%ymm0,%%ymm0", 8, fl)
x2("y_vdpps", "vdpps $0xF5,%%ymm1,%%ymm0,%%ymm0", 8, "F")
for op, fl in (("addsubps", "F"), ("addsubpd", "FD"), ("haddps", "F"), ("hsubpd", "FD")): x2("m_"+op, f"{op} %%xmm1,%%xmm0", fill=fl)
x2("m_lddqu", "lddqu %3,%%xmm2; pxor %%xmm2,%%xmm0")
# direccionamiento: base+indice*escala+desp, solo desp, ebp/esp (SS), segmento explicito y 16 bits
x2("m_direcciones", "lea %3,%%ecx; mov $1,%%edx; paddb %%xmm0,%%xmm1; pshufb (%%ecx),%%xmm0; pshufb -16(%%ecx,%%edx,8),%%xmm1; pmulld %%xmm1,%%xmm0".replace("pshufb -16(%%ecx,%%edx,8),%%xmm1", "sub $16,%%ecx; pabsb 8(%%ecx,%%edx,8),%%xmm1"))
x2("m_pila", "push %%ebp; sub $64,%%esp; movdqu %%xmm1,16(%%esp); mov %%esp,%%ebp; vpaddd 16(%%esp),%%xmm0,%%xmm0; vpsignd 16(%%ebp),%%xmm0,%%xmm0; pmovzxbw 20(%%ebp),%%xmm2; ds pmovzxbw 24(%%ebp),%%xmm1; es paddd %%xmm1,%%xmm0; add $64,%%esp; pop %%ebp; paddd %%xmm2,%%xmm0")
t("m_segmento_gs", 'uint32_t r,q; __asm__ volatile("mov %%gs:0,%0; movbe %%gs:0,%1; bswap %1":"=r"(r),"=r"(q)); M(r==q); uint32_t v[4],w[4]; __asm__ volatile("movdqu %%gs:0,%%xmm1; pmovzxbd %%gs:0,%%xmm0; pshufb %2,%%xmm1; pmovzxbd %%xmm1,%%xmm1; movups %%xmm0,%0; movups %%xmm1,%1":"=m"(v),"=m"(w):"m"(*(const uint32_t(*)[4])"\\0\\1\\2\\3\\4\\5\\6\\7\\10\\11\\12\\13\\14\\15\\16\\17"):"xmm0","xmm1"); M(!memcmp(v,w,16));'.replace('movdqu %%gs:0,%%xmm1; ', 'movdqu %%gs:0,%%xmm1; ').replace('"m"(*(const uint32_t(*)[4])"\\\\0\\\\1\\\\2\\\\3\\\\4\\\\5\\\\6\\\\7\\\\10\\\\11\\\\12\\\\13\\\\14\\\\15\\\\16\\\\17")', '"m"(ID)'))
t("m_desalineada_cruce", 'static uint8_t p[8300]; static int init; if(!init){init=1;for(int k=0;k<8300;k++)p[k]=k*7+3;} uint8_t*q=(uint8_t*)(((uintptr_t)p+4095)&~4095u)+4096-1-i%40; if(q+40>p+8300)q-=4096; uint32_t r[8]; __asm__ volatile("vpabsb (%1),%%ymm0; vpaddd (%1),%%ymm0,%%ymm0; vmovdqu %%ymm0,%0; vmovdqu %%ymm0,(%1); vzeroupper":"=m"(r):"r"(q):"xmm0","memory"); for(int k=0;k<8;k++)M(r[k]);')
for op in "andn bextr bzhi pdep pext sarx shlx shrx mulx".split():
    fl = {"andn": ZF|SF, "bextr": ZF, "bzhi": ZF|SF|CF}.get(op, 0)
    rr("b_"+op, f"{op} %%ecx,%%eax,%%edx", fl)
for op in "blsi blsr blsmsk tzcnt lzcnt".split(): rr("b_"+op, f"{op} %%ecx,%%eax", {"blsi": ZF|SF|CF, "blsr": ZF|SF|CF, "blsmsk": SF|CF}.get(op, ZF|CF))
rr("b_rorx", "rorx $7,%%ecx,%%eax", 0); rr("b_tzcntw", "tzcntw %%cx,%%ax; lzcntw %%dx,%%dx", 0); rr("b_adx", "stc; adcx %%ecx,%%eax; adox %%ecx,%%edx", CF|OF); rr("b_crc32", "crc32b %%cl,%%eax; crc32l %%ecx,%%eax; crc32w %%cx,%%edx", 0)
rr("b_movbe", "push %%ecx; movbe (%%esp),%%eax; movbe %%edx,(%%esp); pop %%edx; push %%ecx; movbew (%%esp),%%cx; add $4,%%esp", 0)
rr("b_flags_vivos", "cmp %%ecx,%%eax; .byte 0xc5,0xf8,0x77; pshufb %%xmm0,%%xmm0; sbb %%edx,%%eax", AR)
t("m_xgetbv", 'uint32_t a,d; __asm__ volatile("xgetbv":"=a"(a),"=d"(d):"c"(0)); M(a&7);M(d);')
t("m_mmx_pshufb", 'uint32_t x[4],r[2]; V(x,i); __asm__ volatile("movq %1,%%mm0; pshufb 8+%1,%%mm0; pabsw %%mm0,%%mm1; paddb %%mm1,%%mm0; movq %%mm0,%0; emms":"=m"(r):"m"(x)); M(r[0]);M(r[1]);')

print(r'''#define _GNU_SOURCE
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <signal.h>
#include <unistd.h>
#include <sys/wait.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <asm/ldt.h>
#include <ucontext.h>
#define ITER 4000
static uint32_t H; static void M(uint32_t v){for(int k=0;k<4;k++){H^=v>>k*8&255;H*=16777619;}}
static void MD(double d){uint32_t x[2];memcpy(x,&d,8);if(d!=d){x[0]=0;x[1]=0x7ff80000;}M(x[0]);M(x[1]);}
static uint32_t R(uint32_t i){static const uint32_t e[]={0,1,2,0x7f,0x80,0xff,0x7fff,0x8000,0xffff,0x7fffffff,0x80000000,0xffffffff,0xfffffffe,0x80000001};i*=2654435761u;i^=i>>15;i*=2246822519u;i^=i>>13;return i%5?i:e[(i>>8)%14];}
static const uint8_t ID[16]={0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15}; static void V(uint32_t*x,int i){for(int k=0;k<4;k++)x[k]=R(i*4+k);}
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
static void T_m_fallos(void){struct sigaction sa;memset(&sa,0,sizeof sa);sa.sa_sigaction=h;sa.sa_flags=SA_SIGINFO;sigaction(SIGSEGV,&sa,0);
 uint8_t*p=mmap((void*)0x21000000,4096*64,0,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED,-1,0);uint32_t s=0;for(int r=0;r<20;r++){for(int i=0;i<4096*64-32;i+=61){uint32_t v,c=i;
 __asm__ volatile("vmovd %2,%%xmm1; vpbroadcastd %%xmm1,%%ymm1; vpaddd (%1),%%ymm1,%%ymm0; pshufb %%xmm1,%%xmm0; vmovdqu %%ymm0,(%1); crc32l 4(%1),%0; vzeroupper":"=r"(v):"r"(p+i),"r"(c),"0"(r):"xmm0","xmm1","memory");s+=v;}if(r%4==0)mprotect(p,4096*64,0);}M(s);M(nsig);}
static volatile uint32_t nill; static void hi(int s,siginfo_t*si,void*u){(void)si;nill+=s;((ucontext_t*)u)->uc_mcontext.gregs[REG_EIP]+=((uint8_t*)((ucontext_t*)u)->uc_mcontext.gregs[REG_EIP])[0]==0x66?6:4;}
static uint8_t al[64] __attribute__((aligned(64)));
static void T_m_excepciones(void){struct sigaction sa;memset(&sa,0,sizeof sa);sa.sa_sigaction=hi;sa.sa_flags=SA_SIGINFO;sigaction(SIGSEGV,&sa,0);sigaction(SIGILL,&sa,0);
 for(int i=0;i<3000;i++){uint32_t f;__asm__ volatile("cmp $7,%1; .byte 0x66,0x0f,0x38,0x00,0x42,0x01; .byte 0x0f,0x38,0xff,0xc0; pushfl; pop %0":"=r"(f):"r"(i%14),"d"(al):"xmm0","cc");M(f&0x8d5);}M(nill);}
static __thread uint32_t tls=5; static void T_tls_y_syscalls(void){for(int i=0;i<3000;i++){tls+=getppid()!=0;tls=tls*3+i;}M(tls);}
static void T_int80(void){for(int i=0;i<3000;i++){int r;__asm__ volatile("int $0x80":"=a"(r):"0"(SYS_getpid):"memory");M(r==getpid());}}
static void T_segmento_ldt(void){static uint32_t z[4];for(int i=0;i<200;i++){struct user_desc u;memset(&u,0,sizeof u);u.entry_number=i%8;u.base_addr=(uintptr_t)z;u.limit=15;u.seg_32bit=1;u.useable=1;
 if(syscall(SYS_modify_ldt,1,&u,sizeof u)){M(1);continue;}z[2]=i*77;uint32_t r;__asm__ volatile("push %%fs; mov %1,%%fs; mov %%fs:8,%0; pop %%fs":"=&r"(r):"r"((i%8)*8|7));M(r==(uint32_t)i*77);}}
static void T_smc(void){uint8_t*c=mmap(0,4096,7,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);for(int i=0;i<300;i++){c[0]=0xb8;memcpy(c+1,&i,4);c[5]=0xc3;for(int k=0;k<200;k++)M(((int(*)(void))c)());}}
static struct{const char*n;void(*f)(void);}T[]={''')
for n, _ in T: print(f'{{"{n}",T_{n}}},')
print(r'''{"wow64",T_wow64},{"fallos_de_pagina",T_fallos_de_pagina},{"tls_y_syscalls",T_tls_y_syscalls},{"int80",T_int80},{"segmento_ldt",T_segmento_ldt},{"smc",T_smc},{"m_fallos",T_m_fallos},{"m_excepciones",T_m_excepciones}};
int main(int c,char**v){for(unsigned k=0;k<sizeof T/sizeof*T;k++){if(c>1&&strcmp(v[1],T[k].n))continue;fflush(stdout);if(!fork()){H=2166136261u;alarm(120);T[k].f();printf("%s %08x\n",T[k].n,H);fflush(stdout);_exit(0);}int st;wait(&st);if(st)printf("%s MUERTO%d\n",T[k].n,WTERMSIG(st));}puts("FIN32");}''')
