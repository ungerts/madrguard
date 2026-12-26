import sys,os,math
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont as inst
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
s=sys.argv[1];o='docs/images/logo';os.makedirs(o,exist_ok=True)
def check(a,b,c,w):
    # outline of a mitred two-segment stroke, so the check is a real hole
    def off(p,q,k):
        d=math.dist(p,q);n=((q[1]-p[1])/d*k,-(q[0]-p[0])/d*k)
        return (p[0]+n[0],p[1]+n[1]),(q[0]+n[0],q[1]+n[1])
    def meet(p,q,r,t):
        x1,y1,x2,y2,x3,y3,x4,y4=*p,*q,*r,*t;D=(x1-x2)*(y3-y4)-(y1-y2)*(x3-x4)
        A=x1*y2-y1*x2;B=x3*y4-y3*x4;return((A*(x3-x4)-(x1-x2)*B)/D,(A*(y3-y4)-(y1-y2)*B)/D)
    h=w/2;p,q=off(a,b,h);r,t=off(b,c,h);P,Q=off(a,b,-h);X,Y=off(b,c,-h)
    return 'M'+'L'.join(f'{x:.2f} {y:.2f}' for x,y in(p,meet(p,q,r,t),t,Y,meet(P,Q,X,Y),P))+'z'
MM='M0 20V9.500A5.500 5.500 0 0 1 5.500 4h8.700a5.500 5.500 0 0 1 5.500 5.500h-4.800a1.100 1.100 0 0 0-1.100-1.100H12.200V20H7.400V8.400H5.900a1.100 1.100 0 0 0-1.100 1.100V20z'
DOC='M14.100 11.300h6.600l3.300 3.300V20h-9.900z'
CK=check((16.4,15.8),(18.3,17.7),(21.6,14),1.8)
p=lambda d,c:f'<path fill="{c}" fill-rule="evenodd" d="{d}"/>'
mark=lambda i,a:p(MM,i)+p(DOC+CK,a)
C={'':('#4051b5','#00bfa5','#2c3a8c'),'-dark':('#fff','#1de9b6','#fff'),'-mono-black':('#000',)*3,'-mono-white':('#fff',)*3}
def word(size,x,base):
    out=''
    for txt,w in(('madr',600),('guard',400)):
        f=inst(TTFont(s+'/font/Outfit.ttf'),{'wght':w});gs=f.getGlyphSet();cm=f.getBestCmap();k=size/f['head'].unitsPerEm
        for ch in txt:
            pen=SVGPathPen(gs,ntos=lambda v:f'{v:.2f}'.rstrip('0').rstrip('.'));g=gs[cm[ord(ch)]]
            g.draw(TransformPen(pen,(k,0,0,-k,x,base)));out+=pen.getCommands();x+=g.width*k
    return out,x
W,end=word(17,28.5,17.8);V={}
def save(n,vb,b):
    V[n]=f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{vb}" role="img" aria-label="madrguard">{b}</svg>'
    open(f'{o}/{n}.svg','w',newline='\n').write(V[n]+'\n')
for k,(i,a,w) in C.items():
    save('mark'+k,'0 0 24 24',mark(i,a));save('logo'+k,f'0 0 {end+1:.1f} 24',mark(i,a)+f'<path fill="{w}" d="{W}"/>')
save('app-icon','0 0 36 36','<rect width="36" height="36" rx="8" fill="#2c3a8c"/><g transform="translate(6 6)">'+mark('#fff','#1de9b6')+'</g>')
save('favicon','0 0 16 16','<style>.m{fill:#4051b5}.d{fill:#00bfa5}@media(prefers-color-scheme:dark){.m{fill:#c5cae9}.d{fill:#1de9b6}}</style><path class="m" d="M0 14V6a4 4 0 0 1 4-4h6a3 3 0 0 1 3 3v1h-3V5H8v9H5V5H4a1 1 0 0 0-1 1v8z"/><path class="d" d="M10 8h4l2 2v4h-6z"/>')
jobs=[('mark','mark-1024',1024),('mark-dark','mark-dark-1024',1024),('app-icon','app-icon-512',512),('app-icon','app-icon-180',180),('mark','favicon-32',32),('favicon','favicon-16',16),('logo','logo-1600',1600),('logo-dark','logo-dark-1600',1600)]
with open(s+'/ljobs.txt','w',newline='\n') as j:
    for n,out,w in jobs:
        a=[float(q) for q in V[n].split('viewBox="')[1].split('"')[0].split()];h=round(w*a[3]/a[2])
        open(f'{s}/l-{out}.html','w').write('<style>*{margin:0}svg{display:block}</style>'+V[n].replace('<svg',f'<svg width="{w}" height="{h}"',1));j.write(f'{out} {w} {h}\n')
    j.write('overview 1080 640\n')
row=lambda bg,*x:f'<div style="background:{bg}">'+''.join(V[n].replace('<svg',f'<svg width="{w}"',1) for n,w in x)+'</div>'
open(s+'/l-overview.html','w').write('<style>body{margin:0;background:#fff}div{display:flex;align-items:center;gap:36px;padding:24px 36px}</style>'+row('#fff',('mark',190),('logo',540),('app-icon',120))+row('#1a2150',('mark-dark',100),('logo-dark',420),('logo-mono-white',240))+row('#fff',('mark-mono-black',90),('logo-mono-black',280),('mark',64),('mark',48),('mark',32),('favicon',150),('favicon',32),('favicon',16)))
