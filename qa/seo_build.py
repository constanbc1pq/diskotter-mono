"""Build in a disposable checkout. All validation is local, with a reserved host."""
from pathlib import Path
import json
import re
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import urljoin
import xml.etree.ElementTree as ET

origin='https://preview.invalid'
source=Path(__file__).resolve().parents[1]/'apps/web'
with tempfile.TemporaryDirectory() as temp:
    tmp=Path(temp)
    (tmp/'config').mkdir()
    (tmp/'config/public.json').write_text(json.dumps({'website_origin':origin}))
    (tmp/'apps/desktop').mkdir(parents=True)
    shutil.copyfile(source.parent/'desktop/tauri.conf.json',tmp/'apps/desktop/tauri.conf.json')
    shutil.copytree(source.parent/'desktop/ui/kit',tmp/'apps/desktop/ui/kit')
    web=tmp/'apps/web'
    shutil.copytree(source,web,ignore=shutil.ignore_patterns('node_modules'))
    subprocess.run([sys.executable,web/'build.py'],check=True)
    dist=web/'dist'
    urls={loc.text for loc in ET.parse(dist/'sitemap.xml').iterfind('.//{*}loc')}
    assert len(urls)==21 and origin+'/' in urls
    for url in urls:
        assert url.startswith(origin+'/') and url.endswith('/')
        html=(dist/url[len(origin)+1:]/'index.html').read_text()
        assert f'<link rel="canonical" href="{url}">' in html and 'noindex' not in html
        if url!=origin+'/':
            assert html.count('rel="alternate" hreflang=')==2
        for href in re.findall(r'(?:<a [^>]*|<link rel="alternate" [^>]*)href="([^"]+)"',html):
            link=urljoin(url,href)
            if link.startswith(origin+'/'):
                assert link in urls,link
    for name in ('return','cancel'):
        assert 'noindex' in (dist/'checkout'/name/'index.html').read_text()
    assert origin+'/sitemap.xml' in (dist/'robots.txt').read_text()
    print('21 canonical pages, local links and locales consistent. Checkout pages excluded.')
