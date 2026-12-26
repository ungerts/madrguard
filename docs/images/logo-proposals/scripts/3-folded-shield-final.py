import sys,os,copy
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont as inst
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
s=sys.argv[1];o='docs/images/logo';os.makedirs(o,exist_ok=True)
L='M3 2.700l4.500 4.750v13.850C4.700 19.300 3 16.400 3 12.700z'
R='M16.500 14.520l4.500-4.750v2.930c0 3.700-1.700 6.600-4.500 8.600z'
U='M8.100 8.083l3.900 4.117v6.200l-3.900-4.117z'
T='M12 12.200l9-9.500v6.200l-9 9.500z'
C='M8.100 8.083l3.900 4.117 9-9.500v6.200l-9 9.500-3.900-4.117z'
p=lambda d,c,x='':f'<path{x} fill="{c}" d="{d}"/>'
def mark(l,r,u,t):
    # full check underneath hides the seam between the two shaded halves
    return p(L,l)+p(R,r)+(p(C,t) if u==t else p(C,t)+p(U,u))
M={'':mark('#4051b5','#2c3a8c','#00897b','#00bfa5'),'-dark':mark('#ffffff','#c5cae9','#00bfa5','#1de9b6'),
   '-mono-black':mark(*['#000']*4),'-mono-white':mark(*['#fff']*4)}
INK={'':'#2c3a8c','-dark':'#ffffff','-mono-black':'#000','-mono-white':'#fff'}
def word(size,x0,base):
    x=x0;out=''
    for txt,w in(('madr',600),('guard',400)):
        f=inst(TTFont(s+'/font/Outfit.ttf'),{'wght':w});gs=f.getGlyphSet();cm=f.getBestCmap();k=size/f['head'].unitsPerEm
        for ch in txt:
            pen=SVGPathPen(gs,ntos=lambda v:f'{v:.2f}'.rstrip('0').rstrip('.'));g=gs[cm[ord(ch)]]
            g.draw(TransformPen(pen,(k,0,0,-k,x,base)));out+=pen.getCommands();x+=g.width*k
    return out,x
W,end=word(15.5,25,17.6)
def save(n,vb,b):
    v=f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{vb}" role="img" aria-label="madrguard">{b}</svg>'
    open(f'{o}/{n}.svg','w',newline='\n').write(v+'\n');return v
V={}
for k in M:
    V['mark'+k]=save('mark'+k,'0 0 24 24',M[k])
    V['logo'+k]=save('logo'+k,f'0 0 {end+2:.1f} 24',M[k]+p(W,INK[k]))
V['app-icon']=save('app-icon','0 0 32 32','<rect width="32" height="32" rx="7" fill="#2c3a8c"/><g transform="translate(4 4)">'+M['-dark']+'</g>')
V['favicon']=save('favicon','0 0 16 16','<style>.l{fill:#4051b5}.c{fill:#00bfa5}@media(prefers-color-scheme:dark){.l{fill:#c5cae9}.c{fill:#1de9b6}}</style><path class="l" d="M1 1l3 3v11C2 13.500 1 11.500 1 9zM12 10.400l3-3V9c0 2.500-1 4.500-3 6z"/><path class="c" d="M5 5l3 3 7-7v5l-7 7-3-3z"/>')
css='<style>*{margin:0}svg{display:block}</style>'
jobs=[('mark',1024),('mark-dark',1024),('app-icon',512),('app-icon',180),('favicon',32),('favicon',16),('logo',1600),('logo-dark',1600)]
with open(s+'/jobs.txt','w',newline='\n') as j:
    for n,w in jobs:
        a=[float(q) for q in V[n].split('viewBox="')[1].split('"')[0].split()];h=round(w*a[3]/a[2])
        open(f'{s}/r-{n}-{w}.html','w').write(css+V[n].replace('<svg',f'<svg width="{w}" height="{h}"',1));j.write(f'{n}-{w} {w} {h}\n')
im=lambda n,w:V[n].replace('<svg',f'<svg width="{w}"',1)
row=lambda bg,*x:f'<div style="background:{bg}">'+''.join(im(n,w) for n,w in x)+'</div>'
open(s+'/sheet.html','w').write('<style>body{margin:0}div{display:flex;align-items:center;gap:36px;padding:24px 36px}</style>'
 +row('#fff',('mark',200),('logo',560),('app-icon',110))+row('#1a2150',('mark-dark',100),('logo-dark',440),('logo-mono-white',240))
 +row('#fff',('mark-mono-black',80),('logo-mono-black',300),('mark',48),('mark',32),('mark',16),('favicon',160),('favicon',32),('favicon',16)))
