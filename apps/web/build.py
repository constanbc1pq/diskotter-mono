"""Generate self-contained bilingual pages and optional public crawl metadata."""
import html, base64, hashlib, json, re, subprocess
from pathlib import Path
root=Path(__file__).resolve().parent
dist=root/'dist'
config=json.loads((root.parents[1]/'config/public.json').read_text())
origin=config['website_origin']
version=json.loads((root.parent/'desktop/tauri.conf.json').read_text())['version']
assert re.fullmatch(r'\d+\.\d+\.\d+',version)
copy_enabled=config.get('web_copy_enabled') is True
if origin and not re.fullmatch(r'https://(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,63}',origin):
    raise ValueError("Expected a bare HTTPS origin")
def address(lang,target):
    return f"{origin}/{lang}/{target}/" if origin else f"../../../{lang}/{target}/index.html"
def encode(raw):return base64.b64encode(raw).decode()
def digest(data):return encode(hashlib.sha256(data.encode()).digest())
def text(name):return (root/name).read_text()
sample=dist/'demo.mp4'
subprocess.run(['ffmpeg','-nostdin','-loglevel','error','-y','-f','lavfi','-i','testsrc2=size=160x90:rate=10','-t','1','-c:v','libx264','-threads:v','1','-pix_fmt','yuv420p',sample],check=True)
worker=text('dist/classic/diskotter_wasm.js')+'\nconst WASM_BYTES="'+encode((dist/'engine/diskotter_wasm_bg.wasm').read_bytes())+'"\n'+text('worker.js')
script='const copyEnabled='+json.dumps(copy_enabled)+';const workerSource='+json.dumps(worker)+'\nconst sample="'+encode(sample.read_bytes())+'"\n'+text('checker.js')
assert '</script' not in script.lower()
kit=root.parent/'desktop/ui/kit'
def component(file):
    return (kit/file).read_text()
base_style=text('style.css')
style=base_style
tools='tools/mp4-check'
guides='guides/recovered-mp4-wont-play'
articles={guides:'guide.html','guides/recover-deleted-files-ntfs':'deleted.html','guides/ntfs-quick-format-recovery':'format.html','guides/windows-recovery':'windows.html','guides/mac-recovery':'mac.html','guides/mp4-missing-frames':'case.html'}
more={'guides/ntfs-folder-recovery':('folder.html','[[Folder recovery|指定文件夹]]'),
      'guides/where-to-start':('method.html','[[Where to start|从哪里开始]]'),
      'guides/preview-support':('pilot.html','[[Pricing &amp; support|价格与支持]]')}
articles.update({k:v[0] for k,v in more.items()})
def page(lang,target):
    guide=target!=tools
    def localize(template):
        return re.sub(r'\[\[(.*?)\|(.*?)\]\]',lambda m:m.group(1 if lang=='en' else 2),template)
    other=tools if guide else guides
    alt='zh' if lang=='en' else 'en'
    content=localize(text(articles[target] if guide else 'tool.html'))
    title,desc,nav,body=content.split('\n',3)
    links={tools:'[[MP4 checker|MP4 检测]]',guides:'[[Video won’t play|视频打不开]]','guides/recover-deleted-files-ntfs':'[[Deleted files|误删文件]]','guides/ntfs-quick-format-recovery':'[[Quick format|快速格式化]]','guides/windows-recovery':'[[Windows preview|Windows 预览版]]','guides/mac-recovery':'[[Mac recovery|Mac 恢复]]','guides/mp4-missing-frames':'[[Missing frames|视频缺帧案例]]'}
    links.update({k:v[1] for k,v in more.items()})
    if target=='guides/preview-support':
        contacts=[]
        for key,label in [('support_url','[[Contact support|联系支持]]'),('feedback_url','[[Volunteer for testing|参与试用]]')]:
            url=config.get(key,'')
            if not url:continue
            if not re.fullmatch(r'https://[a-z0-9.-]+(?:/[A-Za-z0-9_/-]*)?',url):
                raise ValueError('Invalid public support URL')
            contacts.append(f'<a rel="noreferrer" href="{html.escape(url)}">{localize(label)}</a>')
        body=body.replace('<div id="contacts"></div>','<nav class="related">'+(' '.join(contacts) or localize('[[Public sign-up is closed.|公开招募尚未开放。]]'))+'</nav>')
    if target=='guides/mp4-missing-frames' and all((dist/n).is_file() for n in ('example.mp4','broken.mp4')):
        for name,label in [('example','[[Demo · Check a copy|演示 · 检查副本]]'),('broken','[[Demo · Missing index|演示 · 缺失索引]]')]:
            body+=f'<h2>{localize(label)}</h2><video data-player muted playsinline preload="none" src="../../../{name}.mp4"></video>'
    body+='<nav class="related">'+''.join(f'<a href="../../{key}/index.html">{localize(label)}</a>' for key,label in links.items() if key!=target)+'</nav>'
    if origin:
        body=body.replace('/index.html"', '/"')
    style=base_style
    js='' if guide else script
    if target=='guides/preview-support':
        js='const desktopVersion='+json.dumps(version)+';\n'+text('pilot.js')
    media=target in (tools,'guides/mp4-missing-frames')
    if media or target=='guides/preview-support':
        style=component('daisy.css')+base_style+component('theme.css')
        library=component('controls.js')
        if media:
            style+=component('media.css')
            library+=component('media.js')
        js=library+'\n;\n'+js
        assert '</script' not in js.lower()
    csp=f"default-src 'none'; script-src 'sha256-{digest(js)}' 'wasm-unsafe-eval'; worker-src blob:; media-src blob:; style-src 'sha256-{digest(style)}'; img-src data:; connect-src 'none'; base-uri 'none'; form-action 'none'"
    if target=='guides/mp4-missing-frames':
        csp=csp.replace('media-src blob:',"media-src 'self'")
    out=dist/lang/target/'index.html'
    out.parent.mkdir(parents=True,exist_ok=True)
    metadata=f'<link rel="canonical" href="{address(lang,target)}">' if origin else '<meta name="robots" content="noindex">'
    metadata+=''.join(f'<link rel="alternate" hreflang="{l}" href="{address(l,target)}">' for l in ['en','zh'])
    suffix="" if origin else "index.html"
    out.write_text(f"""<!doctype html><html lang="{lang}"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="{csp}"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title} | DiskOtter</title><meta name="description" content="{desc}"><link rel="icon" href="data:,">
{metadata}
<style>{style}</style></head><body>
<header><div class="brand"><svg viewBox="0 0 48 48" aria-hidden="true"><rect x="1" y="1" width="46" height="46" rx="15" fill="#116753"/><g fill="#f6d5a0"><circle cx="10" cy="15" r="5"/><circle cx="38" cy="15" r="5"/><ellipse cx="24" cy="24" rx="17" ry="15"/></g><ellipse cx="24" cy="29" rx="13" ry="9" fill="#fff4de"/><g fill="#173d37"><circle cx="16" cy="21" r="2"/><circle cx="32" cy="21" r="2"/><ellipse cx="24" cy="26" rx="4" ry="2.8"/></g><path d="M20 31Q23 33 24 28Q25 33 28 31M13 28L5 26M13 31L6 33M35 28L43 26M35 31L42 33" fill="none" stroke="#173d37" stroke-linecap="round" stroke-width="1.4"/></svg>DiskOtter</div><nav class="links"><a href="../../{other}/{suffix}">{nav}</a><a hreflang="{alt}" href="../../../{alt}/{target}/{suffix}">{localize('[[中文|English]]')}</a></nav></header>
<main>{body}</main><footer><span>DiskOtter · {localize('[[Local video tools|本地视频工具]]')}</span><span>{localize('[[Read-only · No upload · No account|只读检查 · 无需上传 · 无需账号]]')}</span></footer>"""+('<script>'+js+'</script>' if js else '')+'</body></html>')
for language in ['en','zh']:
    for route in [tools,*articles]:
        page(language,route)

suffix="" if origin else "index.html"
home_meta=f'<link rel="canonical" href="{origin}/">' if origin else '<meta name="robots" content="noindex">'
static_csp=f"default-src 'none'; style-src 'sha256-{digest(style)}'; img-src data:; connect-src 'none'; base-uri 'none'; form-action 'none'"
def static_page(name,meta,heading,body):
    return f"""<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="{static_csp}"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{name} | DiskOtter</title>{meta}<link rel="icon" href="data:,"><style>{style}</style></head>
<body><header><div class="brand">DiskOtter</div></header><main><article><h1>{heading}</h1>{body}</article></main></body></html>"""
links=''
for lang,title,video,win,mac in [('en','English','Check a video','Windows recovery','Mac recovery'),('zh','简体中文','检查视频副本','Windows 误删与快格','Mac 备份与镜像恢复')]:
    links+=f'<section lang="{lang}"><h2>{title}</h2><nav class="related">'
    for key,label in [('guides/where-to-start','Where to start' if lang=='en' else '从哪里开始'),(tools,video),('guides/windows-recovery',win),('guides/mac-recovery',mac)]:
        links+=f'<a href="{lang}/{key}/{suffix}">{label}</a>'
    links+='</nav></section>'
(dist/'index.html').write_text(static_page('Local video and disk recovery tools',home_meta+
    '<meta name="description" content="Choose a local video check or read the Windows and Mac recovery guides in English or Chinese.">',
    'Check a video or find lost files',links))
for key,label,info in [('return','Checkout returned','Refresh the order in the original client to verify payment. This page cannot confirm payment or file delivery.'),
                       ('cancel','Checkout closed','Your original files and saved copies are unchanged. Reopen the same task to check its status before trying again.')]:
    folder=dist/'checkout'/key
    folder.mkdir(parents=True,exist_ok=True)
    (folder/'index.html').write_text(static_page(label,'<meta name="robots" content="noindex">',label,f'<p>{info}</p>'))
manifest=dist/'sitemap.xml'
if origin:
    nodes=f'<url><loc>{origin}/</loc></url>\n'+''.join(f'<url><loc>{address(lang,target)}</loc></url>\n' for lang in ('en','zh') for target in [tools,*articles])
    manifest.write_text('<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'+nodes+'</urlset>\n')
    (dist/'robots.txt').write_text(f'User-agent: *\nAllow: /\nSitemap: {origin}/sitemap.xml\n')
else:
    manifest.unlink(missing_ok=True)
    (dist/'robots.txt').write_text('User-agent: *\nDisallow: /\n')
