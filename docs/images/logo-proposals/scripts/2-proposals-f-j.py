import sys
s=sys.argv[1];o='docs/images/logo-proposals'
def f(d,c):return f'<path fill="{c}" d="{d}"/>'
def l(d,c,w):return f'<path fill="none" stroke="{c}" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round" d="{d}"/>'
# I indigo, D shaded indigo, T teal, U shaded teal, resolved per theme
P={
'f-folded-ribbon':f('M2.5 2l5 5v14h-5z','I')+f('M16.5 13.760l5-5.260V21h-5z','D')+f('M7.5 7l4.5 5v6.500l-4.500-5z','U')+f('M12 12l9.500-10v6.500L12 18.500z','T'),
'g-shield-cut-m':f('M3 3.500h5v17C4.800 18.300 3 15.200 3 11.500z','I')+f('M16 12.500l5-5.800v4.800c0 3.700-1.800 6.800-5 9z','I')+l('M11 10.600l1.700 2L20 4','T',3.2),
'j-ribbon-shield':f('M3 2l4.700 4.700v13.900C4.800 18.600 3 15.700 3 12z','I')+f('M16.300 13.970l4.700-4.940V12c0 3.700-1.800 6.600-4.700 8.600z','D')+f('M7.700 6.700l4.300 4.800v6.500l-4.300-4.800z','U')+f('M12 11.500L21 2v6.500L12 18z','T'),
}
TH={'light':('#4051b5','#2c3a8c','#00bfa5','#00897b'),'dark':('#ffffff','#c5cae9','#1de9b6','#00bfa5'),'mono':('#111',)*4}
def svg(b,t,uid=''):
    for k,c in zip('IDTU',TH[t]): b=b.replace(f'"{k}"',f'"{c}"')
    if t=='mono' and uid and 'fill="none"' not in b: b='<g stroke="#fff" stroke-width=".7">'+b+'</g>'
    return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">'+b.replace('"m"',f'"m{uid}"').replace('#m)',f'#m{uid})')+'</svg>'
h='';k=0
for n,b in P.items():
    for t,x in(('light',''),('dark','-dark')): open(f'{o}/{n}{x}.svg','w',newline='\n').write(svg(b,t)+'\n')
    h+=f'<section><b>{n[0].upper()}</b>'
    for t,ws in(('light',(170,48,32,16)),('dark',(100,32)),('mono',(70,))):
        h+=f'<div class={t}>'
        for w in ws:
            k+=1;h+=svg(b,t,k).replace('<svg',f'<svg width={w}')
        h+='</div>'
    h+='<span>madr<i>guard</i></span></section>'
open(s+'/q.html','w').write('<style>body{margin:0;background:#fff;font:24px Segoe UI}section{display:flex;align-items:center;gap:18px;padding:12px 20px}div{display:flex;align-items:center;gap:18px;padding:16px}.dark{background:#1a2150;border-radius:12px}span{font-size:44px;font-weight:600;color:#2c3a8c}i{font-style:normal;font-weight:400}</style>'+h)
