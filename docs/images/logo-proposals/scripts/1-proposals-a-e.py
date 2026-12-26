import sys,os
s=sys.argv[1];o='docs/images/logo-proposals';os.makedirs(o,exist_ok=True)
I,T='#4051b5','#00bfa5'
SH='<path fill="#4051b5" d="M12 1.5 3 5v6.5c0 5 3.8 9 9 11 5.2-2 9-6 9-11V5z"/>'
def l(d,c,w):return f'<path d="{d}" stroke="{c}" stroke-width="{w}"/>'
P={
'a-shield-m-ring-check':SH+l('M7.4 14.2V7.6l4.6 4.8 4.6-4.8v3','#fff',2)+f'<circle cx="17.3" cy="17" r="5.3" fill="#fff"/><circle cx="17.3" cy="17" r="3.9" stroke="{T}" stroke-width="1.4"/>'+l('M15.6 17.1l1.2 1.3 2.2-2.6',T,1.4),
'b-decision-graph-m':SH+l('M7.3 14.6V7.4L12 12l4.7-4.6v5','#fff',1.4)+''.join(f'<circle cx="{x}" cy="{y}" r="1.45" fill="#fff"/>' for x,y in((7.3,14.6),(7.3,7.4),(12,12),(16.7,7.4)))+'<circle cx="16.7" cy="14.6" r="1.75" stroke="#1de9b6" stroke-width="1.3"/>',
'c-record-shield':f'<path fill="{I}" d="M5.5 1.8H14l6 6v4.7c0 4.700-3.300 8-8 9.900-4.700-1.900-8-5.200-8-9.900V3.300a1.500 1.500 0 0 1 1.500-1.500z"/><path fill="#9fa8da" d="M14 1.8l6 6h-4.500A1.500 1.500 0 0 1 14 6.300z"/>'+l('M7.700 15.500V10.300','#fff',1.9)+l('M10 12.300l2 2.200 4.300-4.400','#1de9b6',1.9)+l('M16.300 13.700v1.800','#fff',1.9),
'd-m-is-the-check':l('M4.500 19V5',I,3.200)+l('M8.800 9.700l3.200 4.100L19.500 5',T,3.200)+l('M19.500 11.200V19',I,3.200),
'e-battlement-m':f'<path fill="{I}" d="M2.500 3h2.200v2h2V3H9v4l3 3 3-3V3h2.300v2h2V3h2.200v18h-5.300v-4.300a4.200 4.200 0 0 0-8.400 0V21H2.500z"/>'+l('M9.900 18.200l1.600 1.700 2.900-3.400',T,1.700),
}
rows=''
for n,b in P.items():
    v=f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke-linecap="round" stroke-linejoin="round">{b}</svg>'
    open(f'{o}/{n}.svg','w',newline='\n').write(v+'\n')
    rows+=f'<div><b>{n[0].upper()}</b>'+''.join(v.replace('<svg',f'<svg width={w}') for w in(190,48,32,16))+'</div>'
open(s+'/p.html','w').write('<style>body{margin:0;background:#fff;font:24px sans-serif}div{display:flex;align-items:center;gap:24px;padding:10px 20px}body{display:grid;grid-template-columns:1fr 1fr}</style>'+rows)
