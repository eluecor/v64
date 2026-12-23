#!/usr/bin/env python3
"""Genera difftest.c: pruebas diferenciales de instrucciones x86-64.

Cada prueba ejecuta UNA instruccion (ensamblador en linea) sobre entradas
pseudoaleatorias deterministas mas casos limite, y combina resultados y flags
definidos en un hash FNV-1a. La salida es una linea "nombre hash" por prueba.
Se ejecuta de forma nativa y dentro de v64; las diferencias senalan fallos.
"""
import sys

ITER = 96

# Mascaras de flags (CF=1 PF=4 AF=0x10 ZF=0x40 SF=0x80 OF=0x800)
CF, PF, AF, ZF, SF, OF = 1, 4, 0x10, 0x40, 0x80, 0x800
ARITH = CF | PF | AF | ZF | SF | OF
LOGIC = CF | PF | ZF | SF | OF          # AF indefinido
SHIFT = CF | PF | ZF | SF               # OF/AF indefinidos (cuentas > 1)
MULF = CF | OF                          # SF/ZF/AF/PF indefinidos
NOFL = 0

tests = []  # (nombre, cuerpo C)


def regs(size):
    return {64: ("rax", "rcx", "rdx"), 32: ("eax", "ecx", "edx"),
            16: ("ax", "cx", "dx"), 8: ("al", "cl", "dl")}[size]


def suf(size):
    return {64: "q", 32: "l", 16: "w", 8: "b"}[size]


def int_binop(mn, size, flags, cin=False):
    a, c, _ = regs(size)
    s = suf(size)
    pre = "stc;" if cin else "clc;"
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        uint64_t x = rnd_edge(i), y = rnd_edge(i + 7), fl;
        __asm__ volatile("mov %2, %%rax; mov %3, %%rcx; {pre} {mn}{s} %%{c}, %%{a}; pushfq; pop %1; mov %%rax, %0"
            : "=r"(x), "=r"(fl) : "r"(x), "r"(y) : "rax", "rcx", "cc");
        mix(x); mix(fl & {flags:#x});
    }}"""
    tests.append((f"{mn}{s}", body))


def int_unop(mn, size, flags):
    a, _, _ = regs(size)
    s = suf(size)
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        uint64_t x = rnd_edge(i), fl;
        __asm__ volatile("mov %2, %%rax; clc; {mn}{s} %%{a}; pushfq; pop %1; mov %%rax, %0"
            : "=r"(x), "=r"(fl) : "r"(x) : "rax", "cc");
        mix(x); mix(fl & {flags:#x});
    }}"""
    tests.append((f"{mn}{s}", body))


def int_shift(mn, size, flags):
    a, _, _ = regs(size)
    s = suf(size)
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        uint64_t x = rnd_edge(i), fl, cnt = 1 + rnd() % ({size} - 1);
        __asm__ volatile("mov %2, %%rax; mov %3, %%rcx; clc; {mn}{s} %%cl, %%{a}; pushfq; pop %1; mov %%rax, %0"
            : "=r"(x), "=r"(fl) : "r"(x), "r"(cnt) : "rax", "rcx", "cc");
        mix(x); mix(fl & {flags:#x});
    }}"""
    tests.append((f"{mn}{s}_cl", body))


def int_rr(name, asm, flags, clobber='"rax", "rcx", "rdx", "cc"'):
    """asm usa rax/rcx como entradas (x,y) y deja el resultado en rax (y rdx)."""
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        uint64_t x = rnd_edge(i), y = rnd_edge(i + 3), d = 0, fl;
        __asm__ volatile("mov %3, %%rax; mov %4, %%rcx; xor %%edx, %%edx; {asm}; pushfq; pop %1; mov %%rdx, %2; mov %%rax, %0"
            : "=r"(x), "=r"(fl), "=r"(d) : "r"(x), "r"(y) : {clobber});
        mix(x); mix(d); mix(fl & {flags:#x});
    }}"""
    tests.append((name, body))


# ---------------- Enteros ----------------
for size in (64, 32, 16, 8):
    for mn in ("add", "sub", "and", "or", "xor", "cmp", "test"):
        int_binop(mn, size, ARITH if mn in ("add", "sub", "cmp") else LOGIC)
    int_binop("adc", size, ARITH, cin=True)
    int_binop("sbb", size, ARITH, cin=True)
    for mn in ("neg", "not", "inc", "dec"):
        int_unop(mn, size, ARITH if mn != "not" else NOFL)
    for mn in ("shl", "shr", "sar", "rol", "ror"):
        int_shift(mn, size, SHIFT if mn in ("shl", "shr", "sar") else CF)

for size in (64, 32, 16):
    a, c, _ = regs(size)
    s = suf(size)
    int_rr(f"imul{s}_rr", f"imul{s} %%{c}, %%{a}", MULF)
    int_rr(f"bsf{s}", f"or $1, %%rcx; bsf{s} %%{c}, %%{a}", ZF)
    int_rr(f"bsr{s}", f"or $1, %%rcx; bsr{s} %%{c}, %%{a}", ZF)
    int_rr(f"lzcnt{s}", f"lzcnt{s} %%{c}, %%{a}", CF | ZF)
    int_rr(f"tzcnt{s}", f"tzcnt{s} %%{c}, %%{a}", CF | ZF)
    int_rr(f"popcnt{s}", f"popcnt{s} %%{c}, %%{a}", ARITH)
    int_rr(f"bt{s}", f"bt{s} %%{c}, %%{a}", CF)
    int_rr(f"bts{s}", f"bts{s} %%{c}, %%{a}", CF)
    int_rr(f"btr{s}", f"btr{s} %%{c}, %%{a}", CF)
    int_rr(f"btc{s}", f"btc{s} %%{c}, %%{a}", CF)
    int_rr(f"xadd{s}", f"xadd{s} %%{c}, %%{a}; add %%rcx, %%rdx", ARITH)
    int_rr(f"cmpxchg{s}", f"cmpxchg{s} %%{c}, %%{a}", ZF)
    int_rr(f"shld{s}", f"push %%rcx; mov $5, %%cl; shld{s} %%cl, %%{c}, %%{a}; pop %%rcx", SHIFT)
    int_rr(f"shrd{s}", f"push %%rcx; mov $7, %%cl; shrd{s} %%cl, %%{c}, %%{a}; pop %%rcx", SHIFT)
    int_rr(f"mul{s}", f"mul{s} %%{c}", MULF)
    int_rr(f"imul1{s}", f"imul{s} %%{c}", MULF)
    for cc in ("e", "ne", "b", "ae", "l", "ge", "le", "g", "s", "o", "p", "a", "be"):
        int_rr(f"cmov{cc}{s}", f"cmp %%rcx, %%rax; cmov{cc}{s} %%{c}, %%{a}", NOFL)

for size in (64, 32):
    a, c, d = regs(size)
    s = suf(size)
    # div/idiv: divisor distinto de 0 y cociente representable (rdx=0 / signo)
    int_rr(f"div{s}", f"or $1, %%rcx; xor %%edx, %%edx; div{s} %%{c}", NOFL)
    int_rr(f"idiv{s}", f"or $1, %%rcx; c{'q' if size == 64 else 'd'}{'o' if size == 64 else 'q'}; idiv{s} %%{c}".replace("cqo", "cqto").replace("cdq", "cltd"), NOFL)
    int_rr(f"bswap{s}", f"bswap %%{a}", NOFL)
    int_rr(f"andn{s}", f"andn %%{c}, %%{a}, %%{a}", ZF | SF | CF | OF)
    int_rr(f"bextr{s}", f"bextr %%{c}, %%{a}, %%{a}", ZF | CF | OF)
    int_rr(f"blsi{s}", f"blsi %%{c}, %%{a}", ZF | SF | CF | OF)
    int_rr(f"blsmsk{s}", f"blsmsk %%{c}, %%{a}", SF | CF | OF)
    int_rr(f"blsr{s}", f"blsr %%{c}, %%{a}", ZF | SF | CF | OF)
    int_rr(f"bzhi{s}", f"bzhi %%{c}, %%{a}, %%{a}", ZF | SF | CF | OF)
    int_rr(f"pdep{s}", f"pdep %%{c}, %%{a}, %%{a}", NOFL)
    int_rr(f"pext{s}", f"pext %%{c}, %%{a}, %%{a}", NOFL)
    int_rr(f"sarx{s}", f"sarx %%{c}, %%{a}, %%{a}", NOFL)
    int_rr(f"shlx{s}", f"shlx %%{c}, %%{a}, %%{a}", NOFL)
    int_rr(f"shrx{s}", f"shrx %%{c}, %%{a}, %%{a}", NOFL)
    int_rr(f"rorx{s}", f"rorx $13, %%{c}, %%{a}", NOFL)
    int_rr(f"mulx{s}", f"mov %%rcx, %%rdx; mulx %%{c}, %%{a}, %%{d}", NOFL)
    int_rr(f"adcx{s}", f"stc; adcx %%{c}, %%{a}", CF)
    int_rr(f"adox{s}", f"adox %%{c}, %%{a}", OF)

int_rr("movsbq", "movsbq %%cl, %%rax", NOFL)
int_rr("movswq", "movswq %%cx, %%rax", NOFL)
int_rr("movslq", "movslq %%ecx, %%rax", NOFL)
int_rr("movzbl", "movzbl %%cl, %%eax", NOFL)
int_rr("movzwl", "movzwl %%cx, %%eax", NOFL)
int_rr("cqto", "cqto", NOFL)
int_rr("cltq", "cltq", NOFL)
int_rr("cwtl", "cwtl", NOFL)
int_rr("mov32_zext", "mov %%ecx, %%eax", NOFL)
int_rr("setcc_all", "cmp %%rcx, %%rax; setb %%al; setl %%ah; seto %%dl; setp %%dh", NOFL)
int_rr("crc32b", "crc32b %%cl, %%eax", NOFL)
int_rr("crc32q", "crc32q %%rcx, %%rax", NOFL)
int_rr("lea_sib", "lea 0x1234(%%rax,%%rcx,4), %%rdx", NOFL)
int_rr("lea32", "lea -8(%%eax,%%ecx,8), %%edx", NOFL)
int_rr("rcl1", "stc; rclq $1, %%rax", CF)
int_rr("rcr1", "stc; rcrq $1, %%rax", CF)
int_rr("sahf_lahf", "mov %%cl, %%ah; sahf; lahf", NOFL)

# ---------------- SSE / AVX ----------------
def xmm_op(mn, imm=None, mem=False, name=None):
    ins = f"{mn} {'$%d, ' % imm if imm is not None else ''}{'%3' if mem else '%%xmm1'}, %%xmm0"
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b, r; fill16(&a, i); fill16(&b, i + 11);
        __asm__ volatile("movdqu %1, %%xmm0; movdqu %2, %%xmm1; {ins}; movdqu %%xmm0, %0"
            : "=m"(r) : "m"(a), "m"(b), "m"(b) : "xmm0", "xmm1");
        mixv(&r, 16);
    }}"""
    tests.append((name or (mn + ("_imm%d" % imm if imm is not None else "") + ("_mem" if mem else "")), body))


def xmm_to_gpr(mn, name=None, imm=None):
    ins = f"{mn} {'$%d, ' % imm if imm is not None else ''}%%xmm0, %%eax"
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a; uint64_t x; fill16(&a, i);
        __asm__ volatile("movdqu %1, %%xmm0; xor %%eax, %%eax; {ins}; mov %%rax, %0"
            : "=r"(x) : "m"(a) : "xmm0", "rax");
        mix(x);
    }}"""
    tests.append((name or mn, body))


def ymm_op(mn, imm=None, l256=True, name=None, mem=False):
    r = "ymm" if l256 else "xmm"
    src = "%3" if mem else f"%%{r}2"
    ins = f"{mn} {'$%d, ' % imm if imm is not None else ''}{src}, %%{r}1, %%{r}0"
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V32 a, b, r; fill32(&a, i); fill32(&b, i + 5);
        __asm__ volatile("vmovdqu %1, %%ymm1; vmovdqu %2, %%ymm2; vpcmpeqd %%ymm0, %%ymm0, %%ymm0; {ins}; vmovdqu %%ymm0, %0; vzeroupper"
            : "=m"(r) : "m"(a), "m"(b), "m"(b) : "xmm0", "xmm1", "xmm2");
        mixv(&r, 32);
    }}"""
    tests.append((name or (mn + ("_256" if l256 else "_128") + ("_imm%d" % imm if imm is not None else "") + ("_mem" if mem else "")), body))


sse2 = """paddb paddw paddd paddq psubb psubw psubd psubq paddsb paddsw paddusb paddusw psubsb psubsw psubusb psubusw
pmullw pmulhw pmulhuw pmuludq pmaddwd pavgb pavgw psadbw pminub pmaxub pminsw pmaxsw
pcmpeqb pcmpeqw pcmpeqd pcmpgtb pcmpgtw pcmpgtd pand pandn por pxor
punpcklbw punpcklwd punpckldq punpcklqdq punpckhbw punpckhwd punpckhdq punpckhqdq
packsswb packssdw packuswb psllw pslld psllq psrlw psrld psrlq psraw psrad
addps subps mulps divps minps maxps andps orps xorps andnps unpcklps unpckhps
addpd subpd mulpd divpd minpd maxpd unpcklpd unpckhpd addss subss mulss divss addsd subsd mulsd divsd
cmpeqps cmpltps cmpleps cmpunordps cmpneqps cmpnltps cvtdq2ps cvtps2dq cvttps2dq cvtdq2pd cvtpd2dq cvttpd2dq cvtps2pd cvtpd2ps
sqrtps sqrtpd movss movsd""".split()
ssse3_41 = """pshufb phaddw phaddd phsubw phsubd pabsb pabsw pabsd psignb psignw psignd pmulhrsw pmaddubsw
pminsb pminsd pminuw pminud pmaxsb pmaxsd pmaxuw pmaxud pmulld pmuldq pcmpeqq pcmpgtq packusdw
pmovzxbw pmovzxbd pmovzxbq pmovzxwd pmovzxwq pmovzxdq pmovsxbw pmovsxbd pmovsxwd pmovsxdq phminposuw
aesenc aesenclast aesdec aesdeclast aesimc sha1msg1 sha1msg2 sha1nexte sha256msg1 sha256msg2""".split()
for mn in sse2 + ssse3_41:
    xmm_op(mn)
for mn in ("paddd", "pcmpeqb", "pminub", "pxor", "punpcklqdq", "pshufb", "pmovmskb"):
    if mn != "pmovmskb":
        xmm_op(mn, mem=True)
for mn, imm in (("pshufd", 0x1b), ("pshufd", 0xb1), ("pshuflw", 0x4e), ("pshufhw", 0x93), ("shufps", 0x4d), ("shufpd", 1),
                ("psllw", 3), ("pslld", 7), ("psllq", 33), ("psrlw", 5), ("psrld", 17), ("psrlq", 63), ("psraw", 9), ("psrad", 31),
                ("pslldq", 3), ("psrldq", 9), ("palignr", 5), ("palignr", 12), ("pblendw", 0xa5), ("blendps", 5), ("blendpd", 2),
                ("pclmulqdq", 0), ("pclmulqdq", 0x11), ("aeskeygenassist", 7), ("insertps", 0x5a), ("roundps", 1), ("roundsd", 2),
                ("mpsadbw", 5), ("dpps", 0xf1), ("cmpps", 3), ("cmppd", 1), ("sha1rnds4", 2), ("pcmpestrm", 0x0c), ("pcmpistrm", 0x44)):
    if mn in ("psllw", "pslld", "psllq", "psrlw", "psrld", "psrlq", "psraw", "psrad", "pslldq", "psrldq"):
        # forma inmediata: solo un registro
        body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, r; fill16(&a, i);
        __asm__ volatile("movdqu %1, %%xmm0; {mn} ${imm}, %%xmm0; movdqu %%xmm0, %0" : "=m"(r) : "m"(a) : "xmm0");
        mixv(&r, 16);
    }}"""
        tests.append((f"{mn}_imm{imm}", body))
    elif mn in ("pcmpestrm",):
        body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b, r; fill16(&a, i); fill16(&b, i + 2); uint64_t fl;
        __asm__ volatile("movdqu %2, %%xmm1; movdqu %3, %%xmm2; mov $9, %%eax; mov $13, %%edx; {mn} ${imm}, %%xmm2, %%xmm1; pushfq; pop %1; movdqu %%xmm0, %0"
            : "=m"(r), "=r"(fl) : "m"(a), "m"(b) : "xmm0", "xmm1", "xmm2", "rax", "rdx", "cc");
        mixv(&r, 16); mix(fl & 0x8c5);
    }}"""
        tests.append((f"{mn}_imm{imm}", body))
    elif mn in ("pcmpistrm",):
        body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b, r; fill16(&a, i); fill16(&b, i + 2); uint64_t fl;
        a.b[i % 16] = 0;
        __asm__ volatile("movdqu %2, %%xmm1; movdqu %3, %%xmm2; {mn} ${imm}, %%xmm2, %%xmm1; pushfq; pop %1; movdqu %%xmm0, %0"
            : "=m"(r), "=r"(fl) : "m"(a), "m"(b) : "xmm0", "xmm1", "xmm2", "cc");
        mixv(&r, 16); mix(fl & 0x8c5);
    }}"""
        tests.append((f"{mn}_imm{imm}", body))
    else:
        xmm_op(mn, imm=imm)

for mn, imm in (("pcmpistri", 0x1a), ("pcmpistri", 0x08), ("pcmpistri", 0x0c)):
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b; fill16(&a, i); fill16(&b, i + 4); uint64_t c, fl;
        a.b[(i * 5) % 16] = 0; b.b[3] = a.b[7];
        __asm__ volatile("movdqu %2, %%xmm1; movdqu %3, %%xmm2; {mn} ${imm}, %%xmm2, %%xmm1; pushfq; pop %1; mov %%rcx, %0"
            : "=r"(c), "=r"(fl) : "m"(a), "m"(b) : "xmm1", "xmm2", "rcx", "cc");
        mix(c); mix(fl & 0x8c5);
    }}"""
    tests.append((f"{mn}_imm{imm}", body))

for mn in ("pmovmskb", "movmskps", "movmskpd"):
    xmm_to_gpr(mn)
xmm_to_gpr("pextrb", imm=5, name="pextrb_5")
xmm_to_gpr("pextrw", imm=3, name="pextrw_3")
xmm_to_gpr("pextrd", imm=2, name="pextrd_2")
xmm_to_gpr("movd", name="movd_to_gpr")
xmm_to_gpr("cvttss2si", name="cvttss2si")
xmm_to_gpr("cvtsd2si", name="cvtsd2si")

# ptest (flags)
body = """
    for (int i = 0; i < ITER; i++) {
        V16 a, b; fill16(&a, i); fill16(&b, i + 1); uint64_t fl;
        if (i % 3 == 0) memset(&b, 0, 16);
        __asm__ volatile("movdqu %1, %%xmm0; movdqu %2, %%xmm1; ptest %%xmm1, %%xmm0; pushfq; pop %0" : "=r"(fl) : "m"(a), "m"(b) : "xmm0", "xmm1", "cc");
        mix(fl & 0x8d5);
    }"""
tests.append(("ptest", body))

# movq/movd/pinsr hacia xmm
for name, ins in (("movq_from_gpr", "movq %%rax, %%xmm0"), ("movd_from_gpr", "movd %%eax, %%xmm0"),
                  ("pinsrb", "pinsrb $9, %%eax, %%xmm0"), ("pinsrw", "pinsrw $5, %%eax, %%xmm0"),
                  ("pinsrd", "pinsrd $1, %%eax, %%xmm0"), ("pinsrq", "pinsrq $1, %%rax, %%xmm0"),
                  ("cvtsi2sdq", "cvtsi2sdq %%rax, %%xmm0"), ("cvtsi2ssl", "cvtsi2ssl %%eax, %%xmm0")):
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, r; fill16(&a, i); uint64_t x = rnd_edge(i);
        __asm__ volatile("movdqu %1, %%xmm0; mov %2, %%rax; {ins}; movdqu %%xmm0, %0" : "=m"(r) : "m"(a), "r"(x) : "xmm0", "rax");
        mixv(&r, 16);
    }}"""
    tests.append((name, body))

avx2 = """vpaddb vpaddw vpaddd vpaddq vpsubb vpsubw vpsubd vpsubq vpaddusb vpsubusb vpmullw vpmulhw vpmulld vpmuludq vpmaddwd
vpavgb vpsadbw vpminub vpmaxub vpminsb vpmaxsb vpminud vpmaxud vpminsd vpmaxsd vpminuw vpmaxuw
vpcmpeqb vpcmpeqw vpcmpeqd vpcmpeqq vpcmpgtb vpcmpgtw vpcmpgtd vpcmpgtq vpand vpandn vpor vpxor
vpunpcklbw vpunpcklwd vpunpckldq vpunpcklqdq vpunpckhbw vpunpckhwd vpunpckhdq vpunpckhqdq
vpacksswb vpackssdw vpackuswb vpackusdw vpshufb vpsllvd vpsllvq vpsrlvd vpsrlvq vpsravd
vpermd vpermps vaddps vsubps vmulps vdivps vminps vmaxps vandps vorps vxorps vaddpd vmulpd
vunpcklps vunpckhps vunpcklpd vunpckhpd vpsignb vpabsb vphaddw vphaddd vpmaddubsw vpmulhrsw""".split()
for mn in avx2:
    if mn in ("vpabsb",):
        continue
    ymm_op(mn, l256=True)
    if mn not in ("vpermd", "vpermps"):
        ymm_op(mn, l256=False)
for mn in ("vpcmpeqb", "vpminub", "vpxor", "vpshufb", "vpaddd"):
    ymm_op(mn, mem=True)
for mn, imm in (("vpalignr", 3), ("vpalignr", 13), ("vpblendd", 0x5a), ("vpblendw", 0x33), ("vperm2i128", 0x21),
                ("vperm2i128", 0x13), ("vblendps", 0x96), ("vshufps", 0x4e), ("vinserti128", 1), ("vmpsadbw", 3)):
    if mn == "vinserti128":
        body = """
    for (int i = 0; i < ITER; i++) {
        V32 a, b, r; fill32(&a, i); fill32(&b, i + 5);
        __asm__ volatile("vmovdqu %1, %%ymm1; vmovdqu %2, %%ymm2; vinserti128 $1, %%xmm2, %%ymm1, %%ymm0; vmovdqu %%ymm0, %0; vzeroupper"
            : "=m"(r) : "m"(a), "m"(b) : "xmm0", "xmm1", "xmm2");
        mixv(&r, 32);
    }"""
        tests.append(("vinserti128", body))
    else:
        ymm_op(mn, imm=imm, l256=True)

for name, ins in (("vpermq_0x1b", "vpermq $0x1b, %%ymm1, %%ymm0"), ("vpermq_0x8d", "vpermq $0x8d, %%ymm1, %%ymm0"),
                  ("vpshufd_256", "vpshufd $0x39, %%ymm1, %%ymm0"), ("vpbroadcastb", "vpbroadcastb %%xmm1, %%ymm0"),
                  ("vpbroadcastw", "vpbroadcastw %%xmm1, %%ymm0"), ("vpbroadcastd", "vpbroadcastd %%xmm1, %%ymm0"),
                  ("vpbroadcastq", "vpbroadcastq %%xmm1, %%ymm0"), ("vbroadcastss", "vbroadcastss %%xmm1, %%ymm0"),
                  ("vextracti128", "vextracti128 $1, %%ymm1, %%xmm0"), ("vpmovzxbw_256", "vpmovzxbw %%xmm1, %%ymm0"),
                  ("vpmovzxbd_256", "vpmovzxbd %%xmm1, %%ymm0"), ("vpmovsxwd_256", "vpmovsxwd %%xmm1, %%ymm0"),
                  ("vpslldq_256", "vpslldq $5, %%ymm1, %%ymm0"), ("vpsrldq_256", "vpsrldq $11, %%ymm1, %%ymm0"),
                  ("vpsllw_256", "vpsllw $3, %%ymm1, %%ymm0"), ("vpsrad_256", "vpsrad $9, %%ymm1, %%ymm0"),
                  ("vpsrlq_256", "vpsrlq $40, %%ymm1, %%ymm0"), ("vmovdqa_rr", "vmovdqa %%ymm1, %%ymm0"),
                  ("vmovd_128", "vmovd %%xmm1, %%eax; vmovd %%eax, %%xmm0"), ("vmovq_128", "vmovq %%xmm1, %%xmm0"),
                  ("vfmadd231ps", "vmovdqu %%ymm2, %%ymm0; vfmadd231ps %%ymm1, %%ymm2, %%ymm0"),
                  ("vfmadd213pd", "vmovdqu %%ymm2, %%ymm0; vfmadd213pd %%ymm1, %%ymm2, %%ymm0"),
                  ("vfnmadd231ss", "vmovdqu %%ymm2, %%ymm0; vfnmadd231ss %%xmm1, %%xmm2, %%xmm0"),
                  ("vcvtdq2ps_256", "vcvtdq2ps %%ymm1, %%ymm0"), ("vsqrtps_256", "vsqrtps %%ymm1, %%ymm0"),
                  ("vmovmskps_256", "vmovmskps %%ymm1, %%eax; vmovd %%eax, %%xmm0"),
                  ("vpmovmskb_256", "vpmovmskb %%ymm1, %%eax; vmovd %%eax, %%xmm0"),
                  ("vptest_256", "vptest %%ymm2, %%ymm1; pushfq; pop %%rax; and $0x8d5, %%eax; vmovd %%eax, %%xmm0"),
                  ("vzeroupper_keep", "vmovdqu %%ymm1, %%ymm0; vzeroupper"),
                  ("andn_vex", "andn %%rax, %%rax, %%rax; vmovq %%rax, %%xmm0"),
                  ("vpcmpeqb_mask", "vpcmpeqb %%ymm2, %%ymm1, %%ymm0; vpmovmskb %%ymm0, %%eax; vmovd %%eax, %%xmm0")):
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V32 a, b, r; fill32(&a, i); fill32(&b, i + 5);
        if (i % 4 == 0) memcpy(&b, &a, 16);
        __asm__ volatile("vmovdqu %1, %%ymm1; vmovdqu %2, %%ymm2; vpxor %%ymm0, %%ymm0, %%ymm0; {ins}; vmovdqu %%ymm0, %0; vzeroupper"
            : "=m"(r) : "m"(a), "m"(b) : "xmm0", "xmm1", "xmm2", "rax", "cc");
        mixv(&r, 32);
    }}"""
    tests.append((name, body))

# VEX escalares y de 128 bits (camino de libm con FMA/AVX2)
vex3 = """vaddsd vsubsd vmulsd vdivsd vminsd vmaxsd vsqrtsd vaddss vsubss vmulss vdivss vminss vmaxss vsqrtss
vandpd vandnpd vorpd vxorpd vandps vandnps vorps vxorps vunpcklpd vunpckhpd vmovsd vmovss vcvtsd2ss vcvtss2sd
vfmadd132sd vfmadd213sd vfmadd231sd vfmsub132sd vfmsub213sd vfmsub231sd vfnmadd132sd vfnmadd213sd vfnmadd231sd
vfnmsub132sd vfnmsub213sd vfnmsub231sd vfmadd132ss vfmadd213ss vfmadd231ss vfmsub231ss vfnmadd213ss vfnmsub231ss
vfmadd231pd vfmadd213ps vfmsub231pd vfnmadd231pd vaddpd vmulpd vsubpd vdivpd vminpd vmaxpd vpaddq vpsubq
vpcmpeqq vpcmpgtq vpand vpor vpxor vpandn vpunpcklqdq vpunpckhqdq vpaddd vpsubd vpmuludq vpmulld""".split()
for mn in vex3:
    for fm in ("", "_fma"):
        if fm and not mn.startswith("vf"):
            continue
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b, c, r; fillf(&a, i); fillf(&b, i + 3); fillf(&c, i + 6);
        __asm__ volatile("vmovdqu %1, %%xmm0; vmovdqu %2, %%xmm1; vmovdqu %3, %%xmm2; {mn} %%xmm2, %%xmm1, %%xmm0; vmovdqu %%xmm0, %0"
            : "=m"(r) : "m"(c), "m"(a), "m"(b) : "xmm0", "xmm1", "xmm2");
        mixv(&r, 16);
    }}"""
    tests.append((mn + "_x", body))
for name, ins in (("vroundsd_9", "vroundsd $9, %%xmm2, %%xmm1, %%xmm0"), ("vroundsd_10", "vroundsd $10, %%xmm2, %%xmm1, %%xmm0"),
                  ("vroundsd_11", "vroundsd $11, %%xmm2, %%xmm1, %%xmm0"), ("vroundsd_4", "vroundsd $4, %%xmm2, %%xmm1, %%xmm0"),
                  ("vroundss_9", "vroundss $9, %%xmm2, %%xmm1, %%xmm0"), ("vroundpd_1", "vroundpd $1, %%xmm2, %%xmm0"),
                  ("vshufpd_1", "vshufpd $1, %%xmm2, %%xmm1, %%xmm0"), ("vblendvpd", "vblendvpd %%xmm2, %%xmm1, %%xmm0, %%xmm0"),
                  ("vpsrlq_52", "vpsrlq $52, %%xmm2, %%xmm0"), ("vpsllq_52", "vpsllq $52, %%xmm2, %%xmm0"),
                  ("vpsrad_31", "vpsrad $31, %%xmm2, %%xmm0"), ("vpshufd_x", "vpshufd $0x4e, %%xmm2, %%xmm0"),
                  ("vmovddup", "vmovddup %%xmm2, %%xmm0"), ("vmovhlps", "vmovhlps %%xmm2, %%xmm1, %%xmm0"),
                  ("vmovlhps", "vmovlhps %%xmm2, %%xmm1, %%xmm0"), ("vcvtdq2pd_x", "vcvtdq2pd %%xmm2, %%xmm0"),
                  ("vcvttpd2dq_x", "vcvttpd2dq %%xmm2, %%xmm0"), ("vpermilpd", "vpermilpd $1, %%xmm2, %%xmm0"),
                  ("vinsertps", "vinsertps $0x1c, %%xmm2, %%xmm1, %%xmm0"), ("vmovsd_mem", "vmovsd %3, %%xmm0"),
                  ("vmovq_mem", "vmovq %3, %%xmm0"), ("vmovlpd_mem", "vmovlpd %3, %%xmm1, %%xmm0"),
                  ("vmovhpd_mem", "vmovhpd %3, %%xmm1, %%xmm0"), ("vaddsd_mem", "vaddsd %3, %%xmm1, %%xmm0"),
                  ("vfmadd231sd_mem", "vfmadd231sd %3, %%xmm1, %%xmm0"), ("vmulsd_mem", "vmulsd %3, %%xmm1, %%xmm0")):
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b, c, r; fillf(&a, i); fillf(&b, i + 3); fillf(&c, i + 6);
        __asm__ volatile("vmovdqu %1, %%xmm0; vmovdqu %2, %%xmm1; vmovdqu %3, %%xmm2; {ins}; vmovdqu %%xmm0, %0"
            : "=m"(r) : "m"(c), "m"(a), "m"(b) : "xmm0", "xmm1", "xmm2");
        mixv(&r, 16);
    }}"""
    tests.append((name, body))
for name, ins, fl in (("vcvttsd2si_q", "vcvttsd2si %%xmm1, %%rax", 0), ("vcvtsd2si_q", "vcvtsd2si %%xmm1, %%rax", 0),
                      ("vcvttss2si_l", "vcvttss2si %%xmm1, %%eax", 0), ("vcvtsi2sdq", "vcvtsi2sdq %%rcx, %%xmm1, %%xmm0; vmovq %%xmm0, %%rax", 0),
                      ("vcvtsi2sdl", "vcvtsi2sdl %%ecx, %%xmm1, %%xmm0; vmovq %%xmm0, %%rax", 0),
                      ("vmovq_to_gpr", "vmovq %%xmm1, %%rax", 0), ("vmovd_to_gpr", "vmovd %%xmm1, %%eax", 0),
                      ("vmovq_from_gpr", "vmovq %%rcx, %%xmm0; vpextrq $1, %%xmm0, %%rdx; vmovq %%xmm0, %%rax", 0),
                      ("vpextrq_1", "vpextrq $1, %%xmm1, %%rax", 0), ("vpinsrq_1", "vpinsrq $1, %%rcx, %%xmm1, %%xmm0; vpextrq $1, %%xmm0, %%rax", 0),
                      ("vmovmskpd_x", "vmovmskpd %%xmm1, %%eax", 0),
                      ("vucomisd", "vucomisd %%xmm2, %%xmm1; pushfq; pop %%rax; and $0x8d5, %%eax", 0),
                      ("vcomisd", "vcomisd %%xmm2, %%xmm1; pushfq; pop %%rax; and $0x8d5, %%eax", 0),
                      ("vucomiss", "vucomiss %%xmm2, %%xmm1; pushfq; pop %%rax; and $0x8d5, %%eax", 0),
                      ("ucomisd_sse", "ucomisd %%xmm2, %%xmm1; pushfq; pop %%rax; and $0x8d5, %%eax", 0),
                      ("comisd_sse", "comisd %%xmm2, %%xmm1; pushfq; pop %%rax; and $0x8d5, %%eax", 0),
                      ("vptest_x", "vptest %%xmm2, %%xmm1; pushfq; pop %%rax; and $0x8d5, %%eax", 0)):
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b; fillf(&a, i); fillf(&b, i + 3); uint64_t x = rnd_edge(i), r = 0, d = 0;
        if (i % 6 == 0) memcpy(&b, &a, 16);
        __asm__ volatile("vmovdqu %2, %%xmm1; vmovdqu %3, %%xmm2; mov %4, %%rcx; xor %%eax, %%eax; xor %%edx, %%edx; {ins}; mov %%rax, %0; mov %%rdx, %1"
            : "=r"(r), "=r"(d) : "m"(a), "m"(b), "r"(x) : "rax", "rcx", "rdx", "xmm0", "xmm1", "xmm2", "cc");
        mix(r); mix(d);
    }}"""
    tests.append((name, body))

# SSE2/SSSE3 heredados (sin VEX), como los usa pixman: forma registro y forma memoria
sse2 = """paddb paddw paddd paddq psubb psubw psubd psubq paddusb paddusw paddsb paddsw psubusb psubusw psubsb psubsw
pmullw pmulhw pmulhuw pmuludq pmaddwd pavgb pavgw pminub pmaxub pminsw pmaxsw psadbw pand pandn por pxor
pcmpeqb pcmpeqw pcmpeqd pcmpgtb pcmpgtw pcmpgtd packuswb packsswb packssdw punpcklbw punpcklwd punpckldq
punpcklqdq punpckhbw punpckhwd punpckhdq punpckhqdq psrlw psrld psrlq psraw psrad psllw pslld psllq
pshufb pmaddubsw pmulhrsw phaddw phaddd phsubw pabsb pabsw pabsd psignb psignw psignd palignr_skip
addps addpd subps mulps mulpd divps minps maxps andps andnps orps xorps unpcklps unpckhps sqrtps rcpps_skip
pminud pmaxud pminsd pmaxsd pmulld packusdw pcmpeqq pcmpgtq pminuw pmaxuw pminsb pmaxsb""".split()
for mn in sse2:
    if mn.endswith("_skip"):
        continue
    for form in ("r", "m"):
        src = "%%xmm1" if form == "r" else "%2"
        body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b, r; fill16(&a, i); fill16(&b, i + 7);
        __asm__ volatile("movdqu %1, %%xmm0; movdqu %2, %%xmm1; {mn} {src}, %%xmm0; movdqu %%xmm0, %0"
            : "=m"(r) : "m"(a), "m"(b) : "xmm0", "xmm1");
        mixv(&r, 16);
    }}"""
        tests.append((f"sse_{mn}_{form}", body))
for name, ins in (("pshuflw_1b", "pshuflw $0x1b, %%xmm1, %%xmm0"), ("pshufhw_1b", "pshufhw $0x1b, %%xmm1, %%xmm0"),
                  ("pshufd_1b", "pshufd $0x1b, %%xmm1, %%xmm0"), ("pshuflw_m", "pshuflw $0xe4, %2, %%xmm0"),
                  ("psrlw_i8", "psrlw $8, %%xmm0"), ("psllw_i8", "psllw $8, %%xmm0"), ("psraw_i3", "psraw $3, %%xmm0"),
                  ("psrldq_3", "psrldq $3, %%xmm0"), ("pslldq_5", "pslldq $5, %%xmm0"), ("psrlq_i7", "psrlq $7, %%xmm0"),
                  ("palignr_5", "palignr $5, %%xmm1, %%xmm0"), ("palignr_m", "palignr $9, %2, %%xmm0"),
                  ("shufps_m", "shufps $0x4e, %2, %%xmm0"), ("pinsrw_r", "movd %%xmm1, %%eax; pinsrw $5, %%eax, %%xmm0"),
                  ("pextrw_r", "pextrw $3, %%xmm1, %%eax; movd %%eax, %%xmm0"), ("pmovmskb_r", "pmovmskb %%xmm1, %%eax; movd %%eax, %%xmm0"),
                  ("movd_r", "movd %%xmm1, %%eax; movd %%eax, %%xmm0"), ("movq_xx", "movq %%xmm1, %%xmm0"),
                  ("movq_m", "movq %2, %%xmm0"), ("movd_m", "movd %2, %%xmm0"), ("movhlps", "movhlps %%xmm1, %%xmm0"),
                  ("movlhps", "movlhps %%xmm1, %%xmm0"), ("movsd_m", "movsd %2, %%xmm0"), ("movss_m", "movss %2, %%xmm0"),
                  ("movsd_r", "movsd %%xmm1, %%xmm0"), ("movss_r", "movss %%xmm1, %%xmm0"),
                  ("movlpd_m", "movlpd %2, %%xmm0"), ("movhpd_m", "movhpd %2, %%xmm0"),
                  ("pmovzxbw_m", "pmovzxbw %2, %%xmm0"), ("pmovzxbw_r", "pmovzxbw %%xmm1, %%xmm0"),
                  ("pmovzxwd_r", "pmovzxwd %%xmm1, %%xmm0"), ("pmovsxbw_r", "pmovsxbw %%xmm1, %%xmm0"),
                  ("pblendw_r", "pblendw $0x5a, %%xmm1, %%xmm0"), ("pblendvb_r", "pblendvb %%xmm0, %%xmm1, %%xmm0"),
                  ("blendps_r", "blendps $5, %%xmm1, %%xmm0"), ("ptest_r", "ptest %%xmm1, %%xmm0; pushfq; pop %%rax; movd %%eax, %%xmm0"),
                  ("lddqu_m", "lddqu %2, %%xmm0"), ("movntdqa_m", "movntdqa %2, %%xmm0"), ("pinsrd_r", "movd %%xmm1, %%eax; pinsrd $2, %%eax, %%xmm0"),
                  ("pextrd_r", "pextrd $3, %%xmm1, %%eax; movd %%eax, %%xmm0"), ("pinsrq_r", "movq %%xmm1, %%rax; pinsrq $1, %%rax, %%xmm0"),
                  ("pextrq_r", "pextrq $1, %%xmm1, %%rax; movq %%rax, %%xmm0"), ("pextrb_r", "pextrb $13, %%xmm1, %%eax; movd %%eax, %%xmm0"),
                  ("pinsrb_r", "movd %%xmm1, %%eax; pinsrb $11, %%eax, %%xmm0")):
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b, r; fill16(&a, i); fill16(&b, i + 7);
        __asm__ volatile("movdqu %1, %%xmm0; movdqu %2, %%xmm1; {ins}; movdqu %%xmm0, %0"
            : "=m"(r) : "m"(a), "m"(b) : "rax", "xmm0", "xmm1", "cc");
        mixv(&r, 16);
    }}"""
    tests.append(("sse_" + name, body))
for name, ins in (("movntdq", "movntdq %%xmm0, %0"), ("movdqa_st", "movdqa %%xmm0, %0"), ("movq_st", "movq %%xmm0, %0"),
                  ("movd_st", "movd %%xmm0, %0"), ("movhps_st", "movhps %%xmm0, %0"), ("movlps_st", "movlps %%xmm0, %0"),
                  ("maskmovdqu", "lea %0, %%rdi; maskmovdqu %%xmm1, %%xmm0"), ("pextrw_st", "pextrw $5, %%xmm0, %0"),
                  ("pextrb_st", "pextrb $5, %%xmm0, %0"), ("pextrd_st", "pextrd $2, %%xmm0, %0"), ("movsd_st", "movsd %%xmm0, %0"),
                  ("movss_st", "movss %%xmm0, %0")):
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        V16 a, b, r; fill16(&a, i); fill16(&b, i + 7); fill16(&r, i + 11);
        __asm__ volatile("movdqu %1, %%xmm0; movdqu %2, %%xmm1; {ins}"
            : "+m"(r) : "m"(a), "m"(b) : "rdi", "xmm0", "xmm1", "memory");
        mixv(&r, 16);
    }}"""
    tests.append(("sse_" + name, body))

# MMX (pixman-mmx, codecs): forma registro y memoria (la pila esta en direcciones altas)
mmx = """paddb paddw paddd paddq psubb psubw psubd psubq paddusb paddusw paddsb paddsw psubusb psubusw psubsb psubsw
pmullw pmulhw pmulhuw pmuludq pmaddwd pavgb pavgw pminub pmaxub pminsw pmaxsw psadbw pand pandn por pxor
pcmpeqb pcmpeqw pcmpeqd pcmpgtb pcmpgtw pcmpgtd packuswb packsswb packssdw punpcklbw punpcklwd punpckldq
punpckhbw punpckhwd punpckhdq psrlw psrld psrlq psraw psrad psllw pslld psllq pshufb pmaddubsw pmulhrsw""".split()
for mn in mmx:
    for form in ("r", "m"):
        src = "%%mm1" if form == "r" else "%2"
        body = f"""
    for (int i = 0; i < ITER; i++) {{
        uint64_t a = rnd(), b = rnd(), r;
        __asm__ volatile("movq %1, %%mm0; movq %2, %%mm1; {mn} {src}, %%mm0; movq %%mm0, %0; emms"
            : "=m"(r) : "m"(a), "m"(b) : "mm0", "mm1");
        mix(r);
    }}"""
        tests.append((f"mmx_{mn}_{form}", body))
for name, ins in (("pshufw_r", "pshufw $0xd8, %%mm1, %%mm0"), ("pshufw_m", "pshufw $0x1b, %2, %%mm0"),
                  ("psrlw_i", "psrlw $3, %%mm0"), ("psllq_i", "psllq $11, %%mm0"), ("psrad_i", "psrad $5, %%mm0"),
                  ("movdq2q", "movq %2, %%xmm1; movdq2q %%xmm1, %%mm0"), ("movq2dq", "movq2dq %%mm1, %%xmm2; movq %%xmm2, %%rax; movq %%rax, %%mm0"),
                  ("movd_mm_r", "movd %%mm1, %%eax; movd %%eax, %%mm0"), ("movq_mm_r64", "movq %%mm1, %%rax; movq %%rax, %%mm0"),
                  ("pinsrw_mm", "movl $0x1234, %%eax; pinsrw $2, %%eax, %%mm0"), ("pextrw_mm", "pextrw $3, %%mm1, %%eax; movd %%eax, %%mm0"),
                  ("pmovmskb_mm", "pmovmskb %%mm1, %%eax; movd %%eax, %%mm0"), ("palignr_mm", "palignr $3, %%mm1, %%mm0"),
                  ("cvtpi2ps", "cvtpi2ps %%mm1, %%xmm3; movq %%xmm3, %%rax; movq %%rax, %%mm0"),
                  ("cvttps2pi", "movq %2, %%xmm3; cvttps2pi %%xmm3, %%mm0")):
    body = f"""
    for (int i = 0; i < ITER; i++) {{
        uint64_t a = rnd(), b = (i & 1) ? rnd() : (rnd() & 0x41ff00ff41ff00ffull), r;
        __asm__ volatile("movq %1, %%mm0; movq %2, %%mm1; {ins}; movq %%mm0, %0; emms"
            : "=m"(r) : "m"(a), "m"(b) : "rax", "mm0", "mm1", "xmm1", "xmm2", "xmm3");
        mix(r);
    }}"""
    tests.append(("mmx_" + name, body))
tests.append(("mmx_movq_store_loop", """
    for (int i = 0; i < 50; i++) {
        uint64_t buf[16]; uint64_t *p = buf, *end = buf + 16; uint64_t a = rnd();
        __asm__ volatile("movq %3, %%mm0; 1: movq %%mm0, (%0); add $8, %0; paddw %%mm0, %%mm0; cmp %1, %0; jne 1b; emms"
            : "+r"(p) : "r"(end), "m"(buf[0]), "m"(a) : "mm0", "memory", "cc");
        for (int k = 0; k < 16; k++) mix(buf[k]);
    }"""))

tests.append(("lea_data16_rexw", """
    for (int i = 0; i < 20; i++) { uint64_t r = rnd(), q = rnd();
        __asm__ volatile(".byte 0x66, 0x48, 0x8d, 0x05; .long 0x100; .byte 0x66, 0x8d, 0x0c, 0x08" : "+a"(r), "+c"(q));
        mix(r); mix(q); }"""))

# Cargas/almacenamientos que cruzan pagina
for name, ins, n in (("movdqu_cross_load", "movdqu (%1), %%xmm0; movdqu %%xmm0, %0", 16),
                     ("vmovdqu_cross_load", "vmovdqu (%1), %%ymm0; vmovdqu %%ymm0, %0; vzeroupper", 32),
                     ("movups_cross_load", "movups (%1), %%xmm0; movups %%xmm0, %0", 16),
                     ("pcmpeqb_cross_mem", "pxor %%xmm0, %%xmm0; pcmpeqb (%1), %%xmm0; movdqu %%xmm0, %0", 16),
                     ("movq_cross_load", "movq (%1), %%xmm0; movdqu %%xmm0, %0", 16)):
    body = f"""
    for (int off = 4096 - {n}; off < 4096; off++) {{
        V32 r; memset(&r, 0, sizeof r);
        uint8_t *p = page2 + off;
        __asm__ volatile("{ins}" : "=m"(r) : "r"(p) : "xmm0", "memory");
        mixv(&r, {n});
    }}"""
    tests.append((name, body))
for name, ins, n in (("movdqu_cross_store", "movdqu (%0), %%xmm0; movdqu %%xmm0, (%1)", 16),
                     ("vmovdqu_cross_store", "vmovdqu (%0), %%ymm0; vmovdqu %%ymm0, (%1); vzeroupper", 32)):
    body = f"""
    for (int off = 4096 - {n}; off < 4096; off++) {{
        V32 src; fill32(&src, off);
        memset(page2 + 4096 - 64, 0xcc, 128);
        __asm__ volatile("{ins}" : : "r"(&src), "r"(page2 + off) : "xmm0", "memory");
        mixbuf(page2 + 4096 - 64, 128);
    }}"""
    tests.append((name, body))

# Cadenas de glibc (variantes IFUNC elegidas segun CPUID) con alineaciones y longitudes variadas
for name, code in (
    ("libc_memcpy", "for (int n = 0; n < 300; n += 7) for (int al = 0; al < 33; al += 5) { memset(dst, 0, 640); memcpy(dst + al, src + (n * 3 % 61), n); mixbuf(dst, 640); }"),
    ("libc_memmove", "for (int n = 0; n < 300; n += 11) for (int d = -40; d <= 40; d += 9) { memcpy(dst, src, 700); memmove(dst + 100 + d, dst + 100, n); mixbuf(dst, 700); }"),
    ("libc_memset", "for (int n = 0; n < 300; n += 5) for (int al = 0; al < 33; al += 3) { memset(dst, 0, 640); memset(dst + al, n & 0xff, n); mixbuf(dst, 640); }"),
    ("libc_memcmp", "for (int n = 0; n < 200; n++) { memcpy(dst, src, 256); if (n) dst[(n * 7) % n] ^= 1; int r = memcmp(dst, src, n); mix(r < 0 ? 1 : r > 0 ? 2 : 0); }"),
    ("libc_strlen", "for (int n = 0; n < 300; n++) for (int al = 0; al < 40; al += 13) { memset(dst, 'a', 400); dst[al + n] = 0; mix(strlen((char *)dst + al)); }"),
    ("libc_strlen_page", "for (int n = 0; n < 80; n++) { uint8_t *p = page2 + 4096 - n - 1; memset(p, 'x', n); p[n] = 0; mix(strlen((char *)p)); }"),
    ("libc_strchr", "for (int n = 1; n < 200; n++) { memset(dst, 'b', 300); dst[n] = 'Z'; dst[250] = 0; char *q = strchr((char *)dst + (n % 17), 'Z'); mix(q ? (uint64_t)(q - (char *)dst) : 9999); }"),
    ("libc_strrchr", "for (int n = 1; n < 200; n++) { memset(dst, 'b', 300); dst[n] = 'Z'; dst[n / 2] = 'Z'; dst[250] = 0; char *q = strrchr((char *)dst, 'Z'); mix(q ? (uint64_t)(q - (char *)dst) : 9999); }"),
    ("libc_memchr", "for (int n = 1; n < 260; n += 3) { memset(dst, 'b', 300); dst[n] = 'Q'; void *q = memchr(dst + (n % 9), 'Q', 280); mix(q ? (uint64_t)((uint8_t *)q - dst) : 9999); }"),
    ("libc_strcmp", "for (int n = 0; n < 200; n++) { memset(dst, 'k', 300); memset(src2, 'k', 300); dst[250] = src2[250] = 0; if (n) src2[n] = 'j'; int r = strcmp((char *)dst + (n % 5), (char *)src2 + (n % 5)); mix(r < 0 ? 1 : r > 0 ? 2 : 0); }"),
    ("libc_strncmp", "for (int n = 0; n < 200; n++) { memset(dst, 'k', 300); memset(src2, 'k', 300); dst[250] = src2[250] = 0; src2[120] = 'z'; int r = strncmp((char *)dst, (char *)src2, n); mix(r < 0 ? 1 : r > 0 ? 2 : 0); }"),
    ("libc_strcpy", "for (int n = 0; n < 200; n += 3) { memset(dst, 0x55, 400); memset(src2, 'm', 300); src2[n] = 0; strcpy((char *)dst + (n % 31), (char *)src2 + (n % 7)); mixbuf(dst, 400); }"),
    ("libc_strnlen", "for (int n = 0; n < 200; n++) { memset(dst, 'a', 300); dst[150] = 0; mix(strnlen((char *)dst + (n % 23), n)); }"),
    ("libc_snprintf", "char buf[128]; for (int n = 0; n < 60; n++) { snprintf(buf, sizeof buf, \"%d %x %lu %s %.3f\", n * -37, n * 0x1234567, (unsigned long)rnd(), \"abc\", n / 7.0); mixbuf((uint8_t *)buf, strlen(buf)); }"),
    ("libc_qsort", "uint64_t arr[200]; for (int i = 0; i < 200; i++) arr[i] = rnd(); qsort(arr, 200, 8, cmpu64); mixbuf((uint8_t *)arr, sizeof arr);"),
    ("x87_basic", "for (int i = 1; i < 60; i++) { volatile long double a = i * 1.37L, b = 3.0L / i; long double c = a * b + a / (b + 1) - sqrtl(a); mix((uint64_t)(c * 1e6)); }"),
    ("x87_fisttp", "for (int i = 1; i < 200; i++) { volatile long double a = (i - 100) * 12345.678L; long long v = (long long)a; int w = (int)(a / 7); short h = (short)(a / 999); mix((uint64_t)v); mix((uint64_t)w); mix((uint64_t)h); }"),
    ("x87_fenv", "for (int i = 0; i < 20; i++) { fenv_t e; fegetenv(&e); volatile long double z = i ? 1.0L / i : 0; fesetround(i % 2 ? FE_DOWNWARD : FE_TONEAREST); volatile long double q = 10.0L / 3.0L + z; fesetenv(&e); mix((uint64_t)(q * 1e15L)); mix(fegetround()); }"),
    ("libm_sin_cos", "for (int i = -400; i < 400; i++) { volatile double x = i * 0.0731 + 0.001; mix(dbits(sin(x))); mix(dbits(cos(x))); }"),
    ("libm_tan_atan2", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.0317 + 0.0003; mix(dbits(tan(x))); mix(dbits(atan2(x, 1.5 - x))); mix(dbits(atan(x))); }"),
    ("libm_exp_log", "for (int i = 1; i < 500; i++) { volatile double x = i * 0.137; mix(dbits(exp(x / 10))); mix(dbits(log(x))); mix(dbits(log2(x))); mix(dbits(log10(x))); }"),
    ("libm_pow_sqrt", "for (int i = 1; i < 400; i++) { volatile double x = i * 0.53; mix(dbits(pow(x, 1.7))); mix(dbits(sqrt(x))); mix(dbits(cbrt(x))); mix(dbits(hypot(x, 3.0))); }"),
    ("libm_float", "for (int i = -300; i < 300; i++) { volatile float x = i * 0.0731f + 0.001f; mix(fbits(sinf(x))); mix(fbits(cosf(x))); mix(fbits(expf(x / 30))); mix(fbits(logf(fabsf(x) + 1))); mix(fbits(powf(fabsf(x) + 1, 1.3f))); }"),
    ("libm_round", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.37; mix(dbits(floor(x))); mix(dbits(ceil(x))); mix(dbits(round(x))); mix(dbits(trunc(x))); mix((uint64_t)lrint(x)); mix(dbits(fmod(x, 1.3))); }"),
    ("libm_floor", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.37; mix(dbits(floor(x))); }"),
    ("libm_ceil", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.37; mix(dbits(ceil(x))); }"),
    ("libm_round1", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.37; mix(dbits(round(x))); }"),
    ("libm_trunc", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.37; mix(dbits(trunc(x))); }"),
    ("libm_lrint", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.37; mix((uint64_t)lrint(x)); }"),
    ("libm_fmod", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.37; mix(dbits(fmod(x, 1.3))); }"),
    ("libm_rint", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.37; mix(dbits(rint(x))); }"),
    ("libm_nearbyint", "for (int i = -300; i < 300; i++) { volatile double x = i * 0.37; mix(dbits(nearbyint(x))); }"),
    ("xchg8_mem", "for (int i = 0; i < 200; i++) { uint8_t m = (uint8_t)rnd(); uint64_t a = rnd(); __asm__ volatile(\"xchgb %%al, %1\" : \"+a\"(a), \"+m\"(m)); mix(a); mix(m); }"),
    ("movsbw_movzbw_mem", "for (int i = 0; i < 200; i++) { uint8_t m = (uint8_t)rnd(); uint64_t a = rnd(), b = rnd(); __asm__ volatile(\"movsbw %2, %%ax; movzbw %2, %%cx\" : \"+a\"(a), \"+c\"(b) : \"m\"(m)); mix(a); mix(b); }"),
    ("pinsrw_mem", "for (int i = 0; i < ITER; i++) { V16 a, r; fill16(&a, i); uint16_t w = (uint16_t)rnd(); __asm__ volatile(\"movdqu %1, %%xmm0; pinsrw $3, %2, %%xmm0; movdqu %%xmm0, %0\" : \"=m\"(r) : \"m\"(a), \"m\"(w) : \"xmm0\"); mixv(&r, 16); }"),
    ("vmovntdq_vstmxcsr", "for (int i = 0; i < ITER; i++) { V32 a, r; uint32_t cs; fill32(&a, i); __asm__ volatile(\"vmovdqu %2, %%ymm0; vmovntdq %%ymm0, %0; vstmxcsr %1; sfence; vzeroupper\" : \"=m\"(r), \"=m\"(cs) : \"m\"(a) : \"xmm0\"); mixv(&r, 32); mix(cs); }"),
    ("double_math", "for (int i = 1; i < 80; i++) { volatile double a = i * 0.731, b = 1.0 / i; double c = a * b + a / (b + 3) - __builtin_sqrt(a) + (double)(long)(a * 100) ; mix((uint64_t)(int64_t)(c * 1e9)); }"),
):
    tests.append((name, "\n    " + code))



# ---------------- Memoria desalineada (y cruzando pagina) ----------------
# Las formas SSE heredadas que NO exigen alineacion (cadenas SSE4.2, cargas u, escalares,
# lecturas de 64 bits o menos) y las VEX no deben dar #GP con direcciones desalineadas.
# Asi se escapo el fallo de PCMPESTRI que rompia cpp/xrdb en Xfce.
def unal(name, asm, regs_out="xmm0", flags=False, fmask=0x8c5, clob='"xmm0", "xmm1", "xmm2"', size=16, cross=False):
    """asm usa %2 = puntero desalineado; xmm1/ymm1 = entrada aleatoria; resultado en xmm0/ymm0 o rcx."""
    if cross:
        ptr = "uint8_t *p = page2 + 4096 - 1 - (i % 13); memcpy(p, ub + 3, 40);"
    else:
        ptr = "uint8_t *p = ub + 1 + (i % 15);"
    if regs_out == "rcx":
        get = "mov %%rcx, %0"
        decl = "uint64_t c;"; outc = '"=r"(c)'; mixo = "mix(c);"
        clob += ', "rcx", "rax", "rdx"'
    else:
        w = 32 if regs_out == "ymm0" else 16
        get = ("vmovdqu %%ymm0, %0; vzeroupper" if w == 32 else "movdqu %%xmm0, %0")
        decl = f"V{w} r;"; outc = '"=m"(r)'; mixo = f"mixv(&r, {w});"
        clob += ', "rax", "rdx"'
    body = f"""
    uint8_t ub[128] __attribute__((aligned(64)));
    for (int i = 0; i < ITER; i++) {{
        for (int k = 0; k < 128; k++) ub[k] = (uint8_t)rnd();
        if (i % 4 == 0) ub[1 + (i % 15) + (i % 11)] = '\\n';
        V32 a; fill32(&a, i); {decl} uint64_t fl;
        {ptr}
        __asm__ volatile("vmovdqu %3, %%ymm1; vpxor %%ymm0, %%ymm0, %%ymm0; mov $4, %%eax; mov $16, %%edx; {asm}; pushfq; pop %1; {get}"
            : {outc}, "=r"(fl) : "r"(p), "m"(a) : {clob}, "cc", "memory");
        {mixo} mix(fl & {fmask if flags else 0});
    }}"""
    tests.append(("unal_" + name + ("_cruce" if cross else ""), body))

for cross in (False, True):
    unal("pcmpestri0", "movdqa %%xmm1, %%xmm2; pcmpestri $0, (%2), %%xmm2", "rcx", True, cross=cross)
    unal("pcmpestri0c", "pcmpestri $0x0c, (%2), %%xmm1", "rcx", True, cross=cross)
    unal("pcmpistri1a", "pcmpistri $0x1a, (%2), %%xmm1", "rcx", True, cross=cross)
    unal("pcmpestrm44", "pcmpestrm $0x44, (%2), %%xmm1", "xmm0", True, cross=cross)
    unal("movdqu", "movdqu (%2), %%xmm0", cross=cross)
    unal("lddqu", "lddqu (%2), %%xmm0", cross=cross)
    unal("vmovdqu256", "vmovdqu (%2), %%ymm0", "ymm0", cross=cross)
    unal("vpcmpeqb256", "vpcmpeqb (%2), %%ymm1, %%ymm0", "ymm0", cross=cross)
    unal("vpcmpgtb256", "vpcmpgtb (%2), %%ymm1, %%ymm0", "ymm0", cross=cross)
    unal("vpminub256", "vpminub (%2), %%ymm1, %%ymm0", "ymm0", cross=cross)
    unal("vpshufb256", "vpshufb (%2), %%ymm1, %%ymm0", "ymm0", cross=cross)
    unal("vpaddd128", "vpaddd (%2), %%xmm1, %%xmm0", cross=cross)
    unal("vpcmpestri", "vpcmpestri $0, (%2), %%xmm1", "rcx", True, cross=cross)
for nm, asm in (
        ("roundss", "movdqa %%xmm1, %%xmm0; roundss $1, (%2), %%xmm0"),
        ("roundsd", "movdqa %%xmm1, %%xmm0; roundsd $2, (%2), %%xmm0"),
        ("pmovzxbw", "pmovzxbw (%2), %%xmm0"), ("pmovsxbd", "pmovsxbd (%2), %%xmm0"),
        ("pmovzxdq", "pmovzxdq (%2), %%xmm0"), ("cvtdq2pd", "cvtdq2pd (%2), %%xmm0"),
        ("cvtps2pd", "andps %%xmm1, %%xmm1; cvtps2pd (%2), %%xmm0; pxor %%xmm0, %%xmm0"),
        ("addsd", "movdqa %%xmm1, %%xmm0; pand (%%rsp), %%xmm2; movq (%2), %%xmm2; paddq %%xmm2, %%xmm0"),
        ("movhps", "movdqa %%xmm1, %%xmm0; movhps (%2), %%xmm0"),
        ("movlpd", "movdqa %%xmm1, %%xmm0; movlpd (%2), %%xmm0"),
        ("movq", "movq (%2), %%xmm0"), ("movd", "movd (%2), %%xmm0"),
        ("pinsrd", "movdqa %%xmm1, %%xmm0; pinsrd $2, (%2), %%xmm0"),
        ("pinsrb", "movdqa %%xmm1, %%xmm0; pinsrb $9, (%2), %%xmm0"),
        ("insertps", "movdqa %%xmm1, %%xmm0; insertps $0x30, (%2), %%xmm0"),
        ("vpbroadcastd", "vpbroadcastd (%2), %%xmm0"),
        ("movdqu_store", "movdqu %%xmm1, (%2); movdqu (%2), %%xmm0"),
        ("pextrd_store", "pextrd $3, %%xmm1, (%2); movdqu (%2), %%xmm0")):
    if nm == "addsd":
        asm = "movdqa %%xmm1, %%xmm0; movq (%2), %%xmm2; paddq %%xmm2, %%xmm0"
    if nm == "cvtps2pd":
        asm = "movq (%2), %%xmm2; pand %%xmm2, %%xmm2; cvtdq2pd (%2), %%xmm0"
    unal(nm, asm)
# enteros y BMI con memoria desalineada (resultado en rcx)
for nm, asm in (("tzcnt", "tzcntq (%2), %%rcx"), ("lzcnt", "lzcntq (%2), %%rcx"),
                ("popcnt", "popcntq (%2), %%rcx"), ("andn", "movq %%xmm1, %%rcx; andnq (%2), %%rcx, %%rcx"),
                ("shlx", "movq %%xmm1, %%rcx; shlxq %%rcx, (%2), %%rcx"), ("rorx", "rorxq $13, (%2), %%rcx"),
                ("xadd", "movq %%xmm1, %%rcx; xaddq %%rcx, (%2); addq (%2), %%rcx"),
                ("cmpxchg", "movq (%2), %%rax; movq %%xmm1, %%rcx; lock cmpxchgq %%rcx, (%2); movq (%2), %%rcx"),
                ("add_mem", "movq %%xmm1, %%rcx; addq %%rcx, (%2); movq (%2), %%rcx")):
    unal(nm, asm, "rcx", nm not in ("andn", "shlx", "rorx"), fmask=(0x41 if nm in ("tzcnt", "lzcnt") else 0x8c5))

# ---------------- Movimientos SSE compilados (bucles calientes, xmm8-15, flags, YMM alto) ----------------
tests.append(("mov_sse_bucle", """
    uint8_t ub[4200] __attribute__((aligned(64)));
    for (int k = 0; k < 4200; k++) ub[k] = (uint8_t)rnd();
    for (int i = 0; i < 4000; i++) {
        V32 r; uint8_t *p = ub + (i * 7) % 4100; uint8_t *q = ub + ((i * 48) & 0xff0); uint64_t fl;
        __asm__ volatile("vpcmpeqd %%ymm9, %%ymm9, %%ymm9; vpcmpeqd %%ymm12, %%ymm12, %%ymm12; cmp $2000, %4; "
            "movdqu (%2), %%xmm9; movdqa (%3), %%xmm12; movdqa %%xmm12, %%xmm3; movups 1(%2,%q4,0), %%xmm8; movss 3(%2), %%xmm10; "
            "movsd 5(%2), %%xmm11; movss %%xmm9, %%xmm10; movsd %%xmm12, %%xmm11; jl 1f; pxor %%xmm3, %%xmm9; 1: setg %b1; "
            "movdqa %%xmm9, (%3); movdqu %%xmm8, 1(%2); movss %%xmm10, 17(%2); movsd %%xmm11, 21(%2); movaps %%xmm12, 16(%3); "
            "vpaddd %%ymm9, %%ymm12, %%ymm9; vmovdqu %%ymm9, %0; vzeroupper"
            : "=m"(r), "=&q"(fl) : "r"(p), "r"(q), "r"(i) : "xmm3", "xmm8", "xmm9", "xmm10", "xmm11", "xmm12", "cc", "memory");
        mixv(&r, 32); mix(fl & 1);
    }
    mixbuf(ub, 4200);""".replace("1(%2,%q4,0)", "9(%2)")))
for name, ins in (("movdqa_load", "movdqa (%0), %%xmm0"), ("movdqa_store", "movdqa %%xmm0, (%0)"),
                  ("movaps_load", "movaps (%0), %%xmm0"), ("movaps_store", "movaps %%xmm0, (%0)")):
    # tras muchas vueltas alineadas, una desalineada: SIGSEGV
    tests.append((name + "_desalineado", f"""
    uint8_t ub[64] __attribute__((aligned(64))); memset(ub, 1, 64);
    for (int i = 0; i < 5000; i++) {{
        uint8_t *p = ub + (i == 4990 ? 8 : (i & 1) * 16);
        __asm__ volatile("{ins}" : : "r"(p) : "xmm0", "memory");
    }}
    mix(1);"""))

HEADER = r'''
#define _GNU_SOURCE
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <fenv.h>
#include <signal.h>
#include <setjmp.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

#define ITER @ITER@
typedef struct { uint8_t b[16]; } __attribute__((aligned(16))) V16;
typedef struct { uint8_t b[32]; } __attribute__((aligned(32))) V32;

static uint64_t H, S;
static uint8_t *page2, src[1024], src2[1024], dst[1024];
static sigjmp_buf jb;
static volatile int sig;

static uint64_t rnd(void) { S ^= S << 13; S ^= S >> 7; S ^= S << 17; return S; }
static const uint64_t EDGE[] = { 0, 1, ~0ull, 0x80, 0x7f, 0x8000, 0x7fff, 0x80000000ull, 0x7fffffffull,
    0x8000000000000000ull, 0x7fffffffffffffffull, 0xff, 0xffff, 0xffffffffull, 2, 63, 64 };
static uint64_t rnd_edge(int i) { return (i % 3 == 0) ? EDGE[(i / 3 + (int)(S & 3)) % 17] : rnd(); }
static void mix(uint64_t v) { for (int i = 0; i < 8; i++) { H ^= (v >> (i * 8)) & 0xff; H *= 0x100000001b3ull; } }
static void mixbuf(const uint8_t *p, size_t n) { for (size_t i = 0; i < n; i++) { H ^= p[i]; H *= 0x100000001b3ull; } }
static void mixv(const void *p, size_t n) { mixbuf((const uint8_t *)p, n); }
static void fill16(V16 *v, int i) { for (int k = 0; k < 16; k++) v->b[k] = (uint8_t)rnd(); if (i % 5 == 0) v->b[i % 16] = 0x80; if (i % 7 == 0) memset(v, 0xff, 8); }
static void fill32(V32 *v, int i) { for (int k = 0; k < 32; k++) v->b[k] = (uint8_t)rnd(); if (i % 5 == 0) v->b[i % 32] = 0; if (i % 9 == 0) memset(v->b + 16, 0x7f, 16); }
static uint64_t dbits(double d) { uint64_t u; memcpy(&u, &d, 8); return u; }
static uint64_t fbits(float f) { uint32_t u; memcpy(&u, &f, 4); return u; }
static void fillf(V16 *v, int i) {
    /* Dobles/floats "razonables" construidos solo con operaciones enteras (sin depender
       de conversiones de coma flotante emuladas). */
    if (i % 3 == 0) { fill16(v, i); return; }
    uint64_t d[2]; uint32_t f[4];
    for (int k = 0; k < 2; k++) d[k] = (rnd() & 0x800fffffffffffffull) | ((uint64_t)(1023 - 20 + rnd() % 40) << 52);
    if (i % 3 == 1) { memcpy(v, d, 16); return; }
    for (int k = 0; k < 4; k++) f[k] = ((uint32_t)rnd() & 0x807fffffu) | ((uint32_t)(127 - 10 + rnd() % 20) << 23);
    memcpy(v, f, 16);
}
static int cmpu64(const void *a, const void *b) { uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b; return x < y ? -1 : x > y; }
static void on_sig(int s) { sig = s; siglongjmp(jb, 1); }
'''

# LOOPcc y JRCXZ: cuentan con RCX entero, o con ECX si llevan 67 (y entonces lo extienden con ceros)
for mn, pre in (("loop", ""), ("loope", ""), ("loopne", ""), ("jrcxz", ""),
                ("loop", "addr32 "), ("loope", "addr32 "), ("loopne", "addr32 "), ("jecxz", "")):
    tests.append((mn + ("_a32" if pre else ""), f"""
    static const uint64_t C[] = {{ 0, 1, 2, 0x100000000ull, 0x100000001ull, ~0ull, 0xffffffffull, 0x8000000000000000ull }};
    for (int i = 0; i < 64; i++) {{
        uint64_t c = C[i & 7], z = i >> 3 & 1, t, fl;
        __asm__ volatile("mov %3, %%rcx; cmp $1, %4; mov $1, %k1; {pre}{mn} 1f; mov $0, %k1; 1: pushfq; pop %2; mov %%rcx, %0"
            : "=r"(c), "=&r"(t), "=&r"(fl) : "r"(c), "r"(z) : "rcx", "cc");
        mix(c); mix(t); mix(fl & {ARITH:#x});
    }}"""))

# MMX en 64 bits: con registros, y con un operando de memoria que necesita REX (base R12, indice R13)
mmx = """paddb paddw paddd paddq psubb psubw psubd psubq paddsb paddsw paddusb paddusw psubsb psubsw psubusb psubusw
pmullw pmulhw pmulhuw pmuludq pmaddwd pand pandn por pxor pcmpeqb pcmpeqw pcmpeqd pcmpgtb pcmpgtw pcmpgtd
packsswb packssdw packuswb punpcklbw punpcklwd punpckldq punpckhbw punpckhwd punpckhdq psrlw psrld psrlq psraw psrad
psllw pslld psllq pavgb pavgw pmaxub pmaxsw pminub pminsw psadbw movq""".split()
forms = [(m, f"{m} %%mm1, %%mm0", f"{m} 8(%%r12,%%r13,2), %%mm0") for m in mmx]
forms += [("pshufw", "pshufw $0x1b, %%mm1, %%mm0", "pshufw $0x93, 8(%%r12,%%r13,2), %%mm0"),
          ("pinsrw", "mov $0x12345678, %%r9d; pinsrw $2, %%r9d, %%mm0", "pinsrw $3, 8(%%r12,%%r13,2), %%mm0"),
          ("movd_load", "mov $0x9abcdef0, %%r14d; movd %%r14d, %%mm0", "movd 8(%%r12,%%r13,2), %%mm0"),
          ("movd_store", "movd %%mm1, %%r15d; movq %%r15, %%mm0", "movd %%mm0, 8(%%r12,%%r13,2)"),
          ("movq_store", "movntq %%mm1, 8(%%r12,%%r13,2)", "movq %%mm0, 8(%%r12,%%r13,2)"),
          ("pextrw", "pextrw $1, %%mm1, %%r10d; movq %%r10, %%mm0", "pextrw $3, %%mm0, %%r11d; movq %%r11, %%mm0"),
          ("pmovmskb", "pmovmskb %%mm1, %%r8d; movq %%r8, %%mm0", "pmovmskb %%mm0, %%r14d; movq %%r14, %%mm0"),
          ("maskmovq", "lea 8(%%r12), %%rdi; maskmovq %%mm1, %%mm0", "maskmovq %%mm0, %%mm1"),
          ("shift_imm", "psrlw $3, %%mm0; pslld $5, %%mm0; psraw $2, %%mm0", "psrlq $9, %%mm0; psrad $4, %%mm0; psllq $70, %%mm1; por %%mm1, %%mm0"),
          ("cvtpi2ps", "movq2dq %%mm0, %%xmm9; cvtpi2ps %%mm1, %%xmm9; movdq2q %%xmm9, %%mm0", "cvtpi2ps 8(%%r12,%%r13,2), %%xmm10; movdq2q %%xmm10, %%mm0"),
          ("cvtpi2pd", "cvtpi2pd %%mm1, %%xmm11; movhlps %%xmm11, %%xmm11; movdq2q %%xmm11, %%mm0", "cvtpi2pd 8(%%r12,%%r13,2), %%xmm12; movdq2q %%xmm12, %%mm0"),
          ("cvtps2pi", "cvtpi2ps %%mm1, %%xmm9; cvtps2pi %%xmm9, %%mm0", "cvttps2pi 8(%%r12,%%r13,2), %%mm0"),
          ("cvtpd2pi", "cvtpi2pd %%mm1, %%xmm13; cvtpd2pi %%xmm13, %%mm0", "cvtpi2pd %%mm1, %%xmm13; cvttpd2pi %%xmm13, %%mm0")]
for name, r_form, m_form in forms:
    for form, ins in (("r", r_form), ("m", m_form)):
        tests.append((f"mmx64_{name}_{form}", f"""
    for (int i = 0; i < ITER; i++) {{
        uint64_t m[4], r; V16 a, b; fill16(&a, i); fill16(&b, i + 7);
        memcpy(m, &a, 16); memcpy(m + 2, &b, 16);
        __asm__ volatile("mov %2, %%r12; mov $4, %%r13d; movq %3, %%mm0; movq %4, %%mm1; mov %2, %%rdi; {ins}; movq %%mm0, %%r14; mov %%r14, %0; emms"
            : "=m"(r), "+m"(m) : "r"(m), "m"(m[0]), "m"(m[3])
            : "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15", "xmm9", "xmm10", "xmm11", "xmm12", "xmm13", "memory", "cc");
        mix(r); mixv(m, 32);
    }}"""))

# Operandos de 16 bits con registros altos (66 + REX), en registro y en memoria: contra el interprete clasico, que ignora REX.
# Cada caso: nombre, indicadores definidos y las dos formas. RAX, R9W y R10W son los datos; R11, el contador
A16, CZ = 0x8D5, 0x41
def two(op, fl): return (op, fl, f"{op} %%r9w, %%r10w", f"{op} %%r9w, 8(%%r12,%%r13,2)"), (op + "_load", fl, f"{op} %%r10w, %%r9w", f"{op} 8(%%r12,%%r13,2), %%r10w")
ops16 = [x for op in ("add", "sub", "adc", "sbb", "cmp") for x in two(op, 0x8D5)] + [x for op in ("and", "or", "xor") for x in two(op, 0x8C5)]
ops16 += [("test", 0x8C5, "test %%r9w, %%r10w", "test %%r9w, 8(%%r12,%%r13,2)"), ("mov", 0x8D5, "mov %%r9w, %%r10w", "mov %%r9w, 8(%%r12,%%r13,2)"),
          ("mov_load", 0x8D5, "mov %%r10w, %%r9w", "mov 8(%%r12,%%r13,2), %%r10w"), ("xchg", 0x8D5, "xchg %%r9w, %%r10w", "xchg %%r9w, 8(%%r12,%%r13,2)"),
          ("xchg_ax", 0x8D5, "xchg %%ax, %%r10w", "xchg %%ax, %%r15w; mov %%r15w, %%r9w"),
          ("cmpxchg", 0x8D5, "cmpxchg %%r9w, %%r10w", "lock cmpxchg %%r9w, 8(%%r12,%%r13,2)"),
          ("cmpxchg_eq", 0x8D5, "mov %%r10w, %%ax; cmpxchg %%r9w, %%r10w", "mov 8(%%r12,%%r13,2), %%ax; lock cmpxchg %%r9w, 8(%%r12,%%r13,2)"),
          ("xadd", 0x8D5, "xadd %%r9w, %%r10w", "lock xadd %%r9w, 8(%%r12,%%r13,2)"),
          ("imul2", 0x801, "imul %%r9w, %%r10w", "imul 8(%%r12,%%r13,2), %%r10w"), ("imul3", 0x801, "imul $1234, %%r9w, %%r10w", "imul $1234, 8(%%r12,%%r13,2), %%r10w"),
          ("imul3b", 0x801, "imul $-7, %%r9w, %%r10w", "imul $-7, 8(%%r12,%%r13,2), %%r10w"),
          ("mul", 0x801, "mul %%r9w", "mulw 8(%%r12,%%r13,2)"), ("imul1", 0x801, "imul %%r9w", "imulw 8(%%r12,%%r13,2)"),
          ("div", 0, "xor %%edx, %%edx; or $1, %%r9w; div %%r9w", "xor %%edx, %%edx; orw $1, 8(%%r12,%%r13,2); divw 8(%%r12,%%r13,2)"),
          ("inc", 0x8D5, "inc %%r10w", "incw 8(%%r12,%%r13,2)"), ("dec", 0x8D5, "dec %%r10w", "decw 8(%%r12,%%r13,2)"),
          ("neg", 0x8D5, "neg %%r10w", "negw 8(%%r12,%%r13,2)"), ("not", 0x8D5, "not %%r10w", "notw 8(%%r12,%%r13,2)"),
          ("shl", 0xC5, "mov %%r11b, %%cl; and $15, %%cl; shl %%cl, %%r10w; test %%r10w, %%r10w", "shlw $3, 8(%%r12,%%r13,2)"),
          ("shr", 0xC5, "shr $5, %%r10w", "shrw $5, 8(%%r12,%%r13,2)"), ("sar", 0xC5, "sar $5, %%r10w", "sarw $1, 8(%%r12,%%r13,2)"),
          ("rol", 1, "rol $5, %%r10w", "rolw $1, 8(%%r12,%%r13,2)"), ("ror", 1, "ror $5, %%r10w", "rorw $3, 8(%%r12,%%r13,2)"),
          ("rcl", 1, "rcl $1, %%r10w", "rclw $3, 8(%%r12,%%r13,2)"), ("rcr", 1, "rcr $4, %%r10w", "rcrw $1, 8(%%r12,%%r13,2)"),
          ("shld", 0xC5, "shld $5, %%r9w, %%r10w", "shldw $5, %%r9w, 8(%%r12,%%r13,2)"), ("shrd", 0xC5, "shrd $5, %%r9w, %%r10w", "shrdw $5, %%r9w, 8(%%r12,%%r13,2)"),
          ("shld_cl", 0, "mov %%r11b, %%cl; and $15, %%cl; shld %%cl, %%r9w, %%r10w", "mov %%r11b, %%cl; and $15, %%cl; shldw %%cl, %%r9w, 8(%%r12,%%r13,2)"),
          ("shrd_cl", 0, "mov %%r11b, %%cl; and $15, %%cl; shrd %%cl, %%r9w, %%r10w", "mov %%r11b, %%cl; and $15, %%cl; shrdw %%cl, %%r9w, 8(%%r12,%%r13,2)"),
          ("movzx", 0x8D5, "movzbw %%r9b, %%r10w", "movzbw 8(%%r12,%%r13,2), %%r10w"), ("movsx", 0x8D5, "movsbw %%r9b, %%r10w", "movsbw 8(%%r12,%%r13,2), %%r10w"),
          ("bsf", 0x40, "or $0x4000, %%r9w; bsf %%r9w, %%r10w", "orw $0x4000, 8(%%r12,%%r13,2); bsfw 8(%%r12,%%r13,2), %%r10w"),
          ("bsr", 0x40, "or $2, %%r9w; bsr %%r9w, %%r10w", "orw $2, 8(%%r12,%%r13,2); bsrw 8(%%r12,%%r13,2), %%r10w"),
          ("tzcnt", CZ, "tzcnt %%r9w, %%r10w", "tzcntw 8(%%r12,%%r13,2), %%r10w"), ("lzcnt", CZ, "lzcnt %%r9w, %%r10w", "lzcntw 8(%%r12,%%r13,2), %%r10w"),
          ("popcnt", 0x8D5, "popcnt %%r9w, %%r10w", "popcntw 8(%%r12,%%r13,2), %%r10w"),
          ("push", 0x8D5, "push %%r9w; pop %%r10w", "pushw 8(%%r12,%%r13,2); popw 10(%%r12,%%r13,2)"),
          ("movbe", 0x8D5, "xchg %%r9b, %%r10b", "movbe 8(%%r12,%%r13,2), %%r10w; movbe %%r9w, 8(%%r12,%%r13,2)"),
          ("lea", 0x8C5, "lea 5(%%r9,%%r10), %%r10w", "lea 8(%%r12,%%r13,2), %%r10w; sub %%r12w, %%r10w; test %%r10w, %%r10w"),
          ("cbw", 0x8D5, "cbtw; cwtd; mov %%dx, %%r10w", "lodsw; stosw"), ("movs16", 0x8D5, "movsw; scasw", "std; movsw; cld; cmpsw"),
          ("repne_scasw", 0x8D5, "mov $5, %%ecx; mov 6(%%rdi), %%ax; repne scasw", "mov $8, %%ecx; repe cmpsw"),
          ("segm", 0x8D5, "mov %%ss, %%r10w", "mov %%ss, 8(%%r12,%%r13,2)"), ("imm", 0x8C5, "mov $0x9234, %%r10w; and $0x7ff0, %%r10w", "movw $0x9234, 8(%%r12,%%r13,2); xorw $0x7ff0, 8(%%r12,%%r13,2)")]
for op in ("bt", "bts", "btr", "btc"):
    ops16 += [(op, 1, f"{op} %%r9w, %%r10w", f"and $31, %%r9w; {op}w %%r9w, 8(%%r12,%%r13,2)"), (op + "_i", 1, f"{op} $9, %%r10w", f"{op}w $9, 8(%%r12,%%r13,2)")]
for cc in ("o", "no", "b", "ae", "e", "ne", "be", "a", "s", "ns", "p", "np", "l", "ge", "le", "g"):
    ops16.append(("cmov" + cc, 0x8D5, f"cmp %%r9w, %%r10w; cmov{cc} %%r9w, %%r10w", f"cmp %%r9w, %%r10w; cmov{cc}w 8(%%r12,%%r13,2), %%r10w"))
for name, fl, r_form, m_form in ops16:
    for form, ins in (("r", r_form), ("m", m_form)):
        tests.append((f"op16_{name}_{form}", f"""
    for (int i = 0; i < ITER; i++) {{
        uint64_t m[4], x[6]; V16 a, b; fill16(&a, i); fill16(&b, i + 7);
        memcpy(m, &a, 16); memcpy(m + 2, &b, 16);
        __asm__ volatile("mov %2, %%r12; mov $4, %%r13d; mov %%r12, %%rsi; lea 16(%%r12), %%rdi; mov (%%r12), %%r9; mov 8(%%r12), %%r10; mov 24(%%r12), %%rax;"
            "mov %%r9, %%r15; mov %3, %%r11d; mov $0x1122334455667788, %%rdx; mov $0x99aabbccddeeff00, %%rcx; bt $0, %%r11d; {ins};"
            "pushfq; pop %%r14; mov %%rax, %0; mov %%r9, 8+%0; mov %%r10, 16+%0; mov %%rdx, 24+%0; mov %%r14, 32+%0; mov %%rcx, 40+%0"
            : "=m"(x), "+m"(m) : "r"(m), "r"(i)
            : "rax", "rcx", "rdx", "rsi", "rdi", "r9", "r10", "r11", "r12", "r13", "r14", "r15", "memory", "cc");
        x[4] &= {fl}; mixv(x, 48); mixv(m, 32);
    }}"""))

def main():
    out = [HEADER.replace("@ITER@", str(ITER))]
    for i, (name, body) in enumerate(tests):
        out.append(f"static void t{i}(void) {{{body}\n}}\n")
    out.append("static const struct { const char *n; void (*f)(void); } T[] = {\n")
    for i, (name, _) in enumerate(tests):
        out.append(f'    {{ "{name}", t{i} }},\n')
    out.append("};\n")
    out.append(r'''
int main(int argc, char **argv) {
    struct sigaction sa; memset(&sa, 0, sizeof sa); sa.sa_handler = on_sig; sa.sa_flags = SA_NODEFER;
    sigaction(SIGILL, &sa, 0); sigaction(SIGSEGV, &sa, 0); sigaction(SIGFPE, &sa, 0); sigaction(SIGBUS, &sa, 0);
    uint8_t *m = mmap(0, 3 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    page2 = m + 4096; mprotect(m + 2 * 4096, 4096, PROT_READ | PROT_WRITE);
    for (int i = 0; i < 1024; i++) { src[i] = (uint8_t)(i * 37 + 11); src2[i] = src[i]; }
    for (int i = 0; i < 8192; i++) m[4096 + i] = (uint8_t)(i * 13 + 5);
    const char *only = argc > 1 ? argv[1] : 0;
    printf("DIFFTEST-BEGIN %zu\n", sizeof T / sizeof T[0]);
    for (size_t k = 0; k < sizeof T / sizeof T[0]; k++) {
        if (only && !strstr(T[k].n, only)) continue;
        fflush(stdout);
        pid_t pid = fork();
        if (pid == 0) {
            /* Cada prueba en un proceso hijo: una corrupcion o un abort no tumba el resto. */
            H = 0xcbf29ce484222325ull; S = 0x9e3779b97f4a7c15ull ^ (k * 0x1234567);
            sig = 0;
            if (sigsetjmp(jb, 1) == 0) T[k].f();
            if (sig) printf("%s SIG%d\n", T[k].n, sig);
            else printf("%s %016llx\n", T[k].n, (unsigned long long)H);
            fflush(stdout);
            _exit(0);
        }
        int st = 0;
        waitpid(pid, &st, 0);
        if (WIFSIGNALED(st)) { printf("%s MUERTO%d\n", T[k].n, WTERMSIG(st)); fflush(stdout); }
    }
    printf("DIFFTEST-END\n");
    return 0;
}
''')
    sys.stdout.write("".join(out))

main()
