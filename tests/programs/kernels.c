#define E(n) __attribute__((export_name(n)))
typedef unsigned u; typedef unsigned char b; typedef unsigned long long ul;
static double A[200][200],B[200][200],C[200][200];
E("matmul") double matmul(int r){ double s=0; for(int k=0;k<r;k++){ for(int i=0;i<200;i++)for(int j=0;j<200;j++){A[i][j]=i+j+k;B[i][j]=i-j;} for(int i=0;i<200;i++)for(int j=0;j<200;j++){double t=0;for(int l=0;l<200;l++)t+=A[i][l]*B[l][j];C[i][j]=t;} s+=C[7][9]; } return s; }
static u K[64]; static b buf[1<<16];
#define R(x,n) (((x)>>(n))|((x)<<(32-(n))))
E("sha") u sha(int r){ u h[8]; for(int i=0;i<64;i++)K[i]=i*2654435761u; for(int i=0;i<8;i++)h[i]=i*77777u; for(int i=0;i<65536;i++)buf[i]=i*7; for(int q=0;q<r;q++) for(int o=0;o<65536;o+=64){ u w[64]; for(int i=0;i<16;i++)w[i]=buf[o+i*4]<<24|buf[o+i*4+1]<<16|buf[o+i*4+2]<<8|buf[o+i*4+3]; for(int i=16;i<64;i++){u s0=R(w[i-15],7)^R(w[i-15],18)^(w[i-15]>>3),s1=R(w[i-2],17)^R(w[i-2],19)^(w[i-2]>>10);w[i]=w[i-16]+s0+w[i-7]+s1;} u a=h[0],bb=h[1],c=h[2],d=h[3],e=h[4],f=h[5],g=h[6],hh=h[7]; for(int i=0;i<64;i++){u t1=hh+(R(e,6)^R(e,11)^R(e,25))+((e&f)^(~e&g))+K[i]+w[i],t2=(R(a,2)^R(a,13)^R(a,22))+((a&bb)^(a&c)^(bb&c));hh=g;g=f;f=e;e=d+t1;d=c;c=bb;bb=a;a=t1+t2;} h[0]+=a;h[1]+=bb;h[2]+=c;h[3]+=d;h[4]+=e;h[5]+=f;h[6]+=g;h[7]+=hh;} return h[0]^h[5]; }
static int S[1<<18];
static void qs(int*a,int n){ if(n<16){for(int i=1;i<n;i++){int v=a[i],j=i;while(j&&a[j-1]>v){a[j]=a[j-1];j--;}a[j]=v;}return;} int p=a[n/2],i=0,j=n-1; for(;;){while(a[i]<p)i++;while(a[j]>p)j--;if(i>=j)break;int t=a[i];a[i]=a[j];a[j]=t;i++;j--;} qs(a,i);qs(a+i,n-i); }
E("sort") int sort(int r){ int s=0; for(int k=0;k<r;k++){u x=12345+k;for(int i=0;i<(1<<18);i++){x=x*1103515245+12345;S[i]=x>>1;} qs(S,1<<18); s+=S[1000];} return s; }
E("mandel") int mandel(int n){ int c=0; for(int y=0;y<n;y++)for(int x=0;x<n;x++){double cr=2.0*x/n-1.5,ci=2.0*y/n-1,zr=0,zi=0;int i=0;while(i<100&&zr*zr+zi*zi<4){double t=zr*zr-zi*zi+cr;zi=2*zr*zi+ci;zr=t;i++;}c+=i;} return c; }
E("collatz") ul collatz(int n){ ul s=0; for(ul i=1;i<n;i++){ul x=i;while(x!=1){x=x&1?3*x+1:x>>1;s++;}} return s; }
typedef int(*fn)(int); static int f0(int x){return x+1;} static int f1(int x){return x*3;} static int f2(int x){return x^5;} static volatile fn F[3]={f0,f1,f2};
E("indirect") int indirect(int n){ int x=1; for(int i=0;i<n;i++) x=F[i%3](x); return x; }
static float fa[4096],fb[4096]; E("saxpy") float saxpy(int r){ for(int i=0;i<4096;i++){fa[i]=i;fb[i]=1;} for(int k=0;k<r;k++) for(int i=0;i<4096;i++) fb[i]=fb[i]*0.5f+fa[i]; return fb[99]; }
