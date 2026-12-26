import re,sys,urllib.parse
s=sys.argv[1]
h=open('crates/madrguard-wasm/examples/web/index.html',encoding='utf-8').read()
fav=urllib.parse.unquote(re.search(r'rel="icon" href="data:image/svg\+xml,([^"]+)"',h)[1]).replace("'",'"')
inner=re.search(r'<h1><svg[^>]*>(.*?)</svg>',h)[1]
# the header variant inherits these from the page's CSS
head='<svg xmlns="http://www.w3.org/2000/svg" fill="none" stroke-linecap="round" stroke-linejoin="round" viewBox="0 0 24 24">'+inner+'</svg>'
for n,v in(('logo',fav),('logo-white',head)):
    open(f'docs/images/{n}.svg','w',encoding='utf-8',newline='\n').write(v+'\n')
    open(f'{s}/{n}.html','w').write('<style>*{margin:0}svg{display:block;width:1024px;height:1024px}</style>'+v)
open(s+'/preview.html','w').write('<body style="margin:0;display:flex"><img width=400 src="logo.png"><img width=400 style="background:#4051b5" src="logo-white.png">')
