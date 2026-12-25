import sys
s=sys.argv[1];o='docs/images/logo-proposals'
f=lambda d,c:f'<path fill="{c}" d="{d}"/>'
P={
# m: three legs = options; the middle one is carried through to the record
'k-chosen-option':f('M2 17V8a5 5 0 0 1 5-5h10a5 5 0 0 1 5 5v9h-4V8a1 1 0 0 0-1-1h-3v4h-4V7H7a1 1 0 0 0-1 1v9z','I')+f('M10 11h4v11h-4z','A'),
# last leg is chosen and ends in a record with a dog-ear
'l-option-to-record':f('M2 21V8a5 5 0 0 1 5-5h9a5 5 0 0 1 5 5v2h-4V8a1 1 0 0 0-1-1h-2.500v14h-4V7H7a1 1 0 0 0-1 1v13z'.replace('h-2.500v14h-4V7','h-2.500v14h-4V7'),'I')+f('M16 12.500h3.500L23 16v5h-7z','A'),
# two options stop at the wall, the decided one passes the gate
'm-gate':f('M2 14V7a5 5 0 0 1 5-5h10a5 5 0 0 1 5 5v7h-4V7a1 1 0 0 0-1-1h-3v3h-4V6H7a1 1 0 0 0-1 1v7z','I')+f('M2 17h5.500v4H2zM16.500 17H22v4h-5.500z','I')+f('M10 9h4v13.500h-4z','A'),
}
TH={'light':('#3949ab','#ff8f00'),'dark':('#ffffff','#ffb300'),'mono':('#111','#111')}
def svg(b,t):
    for k,c in zip('IA',TH[t]): b=b.replace(f'"{k}"',f'"{c}"')
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{b}</svg>'
h=''
for n,b in P.items():
    for t,x in(('light',''),('dark','-dark')):open(f'{o}/{n}{x}.svg','w',newline='\n').write(svg(b,t)+'\n')
    h+=f'<section><b>{n[0].upper()}</b>'+''.join(f'<div class={t}>'+''.join(svg(b,t).replace('<svg',f'<svg width={w}') for w in ws)+'</div>' for t,ws in(('light',(170,48,32,16)),('dark',(100,32,16)),('mono',(80,16))))+'</section>'
open(s+'/k.html','w').write('<style>body{margin:0;background:#fff;font:24px Segoe UI}section,div{display:flex;align-items:center;gap:22px;padding:14px 18px}.dark{background:#1a2150;border-radius:12px}</style>'+h)
