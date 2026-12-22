// Barrido de todos los opcodes SSE, VEX y BMI (map, prefijo, L, W, registro o memoria, tres juegos de datos).
// Compilar con gcc -O1 -static -no-pie -fno-pie -w (-m32 o -m64), ejecutar en una CPU real y en v64 y comparar.
// Diferencias esperadas: RCP/RSQRT (aproximadas) y codificaciones invalidas que v64 tolera (S4 en la CPU real).
#define _GNU_SOURCE
#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include <signal.h>
#include <setjmp.h>
#include <sys/mman.h>
static sigjmp_buf jb; static void h(int s){siglongjmp(jb,s);}
static uint8_t in[512] __attribute__((aligned(64))),out[512] __attribute__((aligned(64))),mem[128] __attribute__((aligned(64)));
static uint8_t*c;static uint8_t*p;static void b(const void*x,int n){memcpy(p,x,n);p+=n;}
static void abs32(uint8_t mr,void*a){*p++=mr;
#ifdef __x86_64__
 *p++=0x25;
#endif
 uint32_t v=(uintptr_t)a;b(&v,4);}
#ifdef __x86_64__
#define D(r) (0x04|(r)<<3)
#else
#define D(r) (0x05|(r)<<3)
#endif
static uint32_t gin[8]={0,0x12345678,0x0000a5f3,0,0,0,0,0},gout[8],fl;
static uint32_t H(uint32_t x,const uint8_t*q,int n){while(n--){x^=*q++;x*=16777619;}return x;}
static void fill(int m){for(int i=0;i<128;i++){if(m==1){float f=(i*37%23-11)*1.25f+0.37f;memcpy(in+i*4,&f,4);}else if(m==2){double f=(i*31%19-9)*2.5+0.13;memcpy(in+i/2*8,&f,8);}else {uint32_t v=(i+1)*2654435761u;memcpy(in+i*4,&v,4);}}memcpy(mem,in+128,128);}
static void run(const uint8_t*op,int n,int m,const char*nm){fill(m);p=c;
 b("\x53\x55\x56\x57",4);
 for(int r=0;r<8;r++){b("\xc5\xfc\x10",3);abs32(D(r),in+32*r);}
 for(int r=0;r<2;r++){b("\x0f\x6f",2);abs32(D(r),in+300+8*r);}
 for(int r=1;r<3;r++){b("\x8b",1);abs32(D(r),&gin[r]);}
#ifdef __x86_64__
 b("\x48\x31\xf6",3);
#endif
 *p++=0xb8;uint32_t a=(uintptr_t)mem;b(&a,4);b("\x68\x02\x00\x00\x00\x9d",6);b(op,n);b("\x9c",1);b("\x8f",1);abs32(D(0),&fl);
 for(int r=0;r<3;r++){b("\x89",1);abs32(D(r),&gout[r]);}
 for(int r=0;r<8;r++){b("\xc5\xfc\x11",3);abs32(D(r),out+32*r);}
 for(int r=0;r<2;r++){b("\x0f\x7f",2);abs32(D(r),out+300+8*r);}
 b("\x0f\x77\xc5\xf8\x77\x5f\x5e\x5d\x5b\xc3",10);
 memset(gout,0,32);int s=sigsetjmp(jb,1);if(!s){((void(*)(void))c)();uint32_t x=H(H(H(2166136261u,out,320),(void*)gout,12),mem,128);printf("%s %08x\n",nm,x);}else printf("%s S%d\n",nm,s);}
int main(int ac,char**av){if(ac>1)setvbuf(stdout,0,_IONBF,0);uint32_t eb,ex;struct sigaction sa;memset(&sa,0,sizeof sa);sa.sa_handler=h;sigaction(SIGILL,&sa,0);sigaction(SIGSEGV,&sa,0);sigaction(SIGFPE,&sa,0);sigaction(SIGBUS,&sa,0);sigaction(SIGTRAP,&sa,0);
 c=mmap((void*)0x30000000,8192,7,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED,-1,0);char nm[64];
 for(int mp=1;mp<=3;mp++)for(int pp=0;pp<4;pp++)for(int op=0;op<256;op++)for(int L=0;L<2;L++)for(int W=0;W<2;W++)for(int md=0;md<2;md++){
  if(mp==1&&(op==0xae||(op>=0x90&&op<=0x99)||(op>=0x41&&op<=0x4b)||op==0x77))continue;if(mp==3&&op>=0x30&&op<=0x33)continue;if(mp==2&&(op>=0x50&&op<=0x53||op>=0x49&&op<=0x5e&&op!=0x58&&op!=0x59&&op!=0x5a||op==0xb0||op==0xb1||op==0x72||op>=0x90&&op<=0x93||op==0xb4||op==0xb5||op==0xd2||op==0xd3||op==0xda||op>=0xe0&&op<=0xef||op==0xcf||op==0xcb||op==0xcc||op==0xcd||op==0x4b))continue;if(mp==3&&(op==0xce||op==0xcf||op==0xde))continue;
  uint8_t q[8]={0xc4,0xe0|mp,W<<7|(0xf^2)<<3|L<<2|pp,op,md?0xc1:0x08,0x2d};int n=(mp==3||mp==1&&(op>=0x70&&op<=0x73||op==0xc2||op>=0xc4&&op<=0xc6))?6:5;
  if(mp==1&&op>=0x71&&op<=0x73)for(int g=2;g<8;g++){q[4]=0xc1|g<<3;q[5]=5;sprintf(nm,"v%d.%d.%02x/%d.L%dW%dr%d",mp,pp,op,g,L,W,md);run(q,n,0,nm);}
  else if(mp==2&&op==0xf3)for(int g=1;g<4;g++){q[4]=(md?0xc1:0)|g<<3;sprintf(nm,"v%d.%d.%02x/%d.L%dW%dr%d",mp,pp,op,g,L,W,md);run(q,n,0,nm);}
  else for(int m=0;m<3;m++){sprintf(nm,"v%d.%d.%02x.L%dW%dr%d.%d",mp,pp,op,L,W,md,m);run(q,n,m,nm);}}
 static const uint8_t px[4]={0,0x66,0xf3,0xf2};
 for(int mp=1;mp<=3;mp++)for(int pp=0;pp<4;pp++)for(int op=0;op<256;op++)for(int md=0;md<2;md++)for(int m=0;m<3;m++){
  if(mp==1&&!(op>=0x10&&op<=0x17||op>=0x28&&op<=0x2f||op>=0x50&&op<=0x76||op>=0x7c&&op<=0x7f||op==0xc2||op>=0xc4&&op<=0xc6||op>=0xd0&&op<=0xfe||op==0xb8||op==0xbc||op==0xbd))continue;
  if(mp==1&&(op==0xb8&&pp!=2||op==0xbc&&pp!=2||op==0xbd&&pp!=2||op==0xf7||op==0x78||op==0x79||op==0x2b))continue;
  if(mp==2&&(op>=0x80&&op<=0x83||op==0xcf||op>=0xd8&&op<=0xda||op>=0xdc&&pp==2||op==0xf5||op==0xf8||op==0xf9||op==0xfa||op==0xfb||op==0xfc))continue;if(mp==3&&(op==0xce||op==0xcf||op==0xf0))continue;
  uint8_t q[8];int n=0;if(pp)q[n++]=px[pp];q[n++]=0x0f;if(mp==2)q[n++]=0x38;if(mp==3)q[n++]=0x3a;q[n++]=op;q[n++]=md?0xc1:0x08;if(op>=0x71&&op<=0x73&&mp==1)q[n-1]=md?0xd1:0xf1;if(mp==3||mp==1&&(op>=0x70&&op<=0x73||op==0xc2||op>=0xc4&&op<=0xc6))q[n++]=5;
  sprintf(nm,"s%d.%d.%02x.r%d.%d",mp,pp,op,md,m);run(q,n,m,nm);}
 puts("FINB");}
