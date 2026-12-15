"""Reject exposed browser widgets in desktop, web templates and built pages."""
import re
import sys
from pathlib import Path
from html.parser import HTMLParser

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = ROOT / 'apps/desktop/ui'
WEB = ROOT / 'apps/web'


class CheckPage(HTMLParser):
    def handle_starttag(self, tag, attrs):
        data = dict(attrs)
        classes = (data.get('class') or '').split()
        bad = tag in {'select', 'option', 'details', 'summary', 'progress', 'meter', 'datalist'}
        if tag == 'input':
            kind = data.get('type', 'text').lower()
            bad = not ((kind == 'file' and 'hidden' in data) or
                       (kind in ('text', 'number') and 'input' in classes))
        elif tag in ('audio', 'video'):
            bad = 'controls' in data or 'data-player' not in data
        elif tag in ('button', 'textarea'):
            bad = ('btn' if tag == 'button' else tag) not in classes
        if bad or 'title' in data:
            raise ValueError(f'{path}:{self.getpos()[0]} Use the shared UI component for {tag}')


# Include dynamic controls and strings in the generators, not only static markup.
unsafe = re.compile(
    r'<(?:select|option|details|summary|progress|meter|datalist)\b|'
    r'new\s+Option\s*\(|createElement\(\s*["\x27](?:select|input|details|summary|progress|button)["\x27]|'
    r'\btype\s*=\s*["\x27]?(?:radio|checkbox|search)\b|\.controls\s*=\s*true\b|'
    r'\b(?:alert|confirm|prompt)\s*\(', re.I
)
pages = [*DESKTOP.glob('*.html'), *WEB.glob('*.html')]
sources = [*DESKTOP.glob('*.js'), *WEB.glob('*.js'), WEB / 'build.py']
for arg in sys.argv[1:]:
    extra = Path(arg)
    pages.extend(extra.rglob('*.html') if extra.is_dir() else [extra])
for path in pages:
    CheckPage().feed(path.read_text(encoding='utf8'))
for path in sources:
    for line, text in enumerate(path.read_text(encoding='utf8').splitlines(), 1):
        if match := unsafe.search(text):
            raise ValueError(f'{path}:{line} Use the shared controls for {match[0]}')
print(f'UI controls OK in {len(pages)} pages and {len(sources)} sources')
