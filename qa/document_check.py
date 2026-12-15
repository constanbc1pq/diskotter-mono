"""Generate independent packages with python-docx/openpyxl. No private documents."""
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

from docx import Document
import openpyxl


def rewrite(source, missing=None, corrupt=None):
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(source)) as src, zipfile.ZipFile(out, 'w') as dest:
        for name in src.namelist():
            if name != missing:
                data = src.read(name)
                if name == corrupt:
                    data = data.replace(b'rId2', b'rId999') if name.endswith('.rels') else data[:-17]
                dest.writestr(name, data)
    return out.getvalue()


def video_fixture(n):
    return subprocess.check_output(['ffmpeg', '-v', 'error', '-f', 'lavfi', '-i',
        f'testsrc2=size={96+2*n}x64', '-frames:v', '1', '-c:v','mjpeg','-f','image2pipe','pipe:1'])


def check(path):
    for i in range(10):
        photo = video_fixture(i)
        doc, book = Document(), openpyxl.Workbook()
        doc.add_paragraph('Generated test ' + str(i))
        doc.add_picture(io.BytesIO(photo))
        book.active['B3'] = i
        book.create_sheet('Tab two')['C2'] = 'Sample'
        for kind, obj in [('DOCX', doc), ('XLSX', book)]:
            stream = io.BytesIO()
            obj.save(stream)
            source = stream.getvalue()
            path.write_bytes(source)
            assert inspect(path)['format'] == kind
            if kind == 'DOCX':
                damaged = rewrite(source, missing='word/media/image1.jpg') if i % 2 else rewrite(source, corrupt='word/document.xml')
            else:
                damaged = rewrite(source, missing='xl/worksheets/sheet2.xml') if i % 2 else rewrite(source, corrupt='xl/_rels/workbook.xml.rels')
            path.write_bytes(damaged)
            assert inspect(path)['result'] == 'unverified'
        path.write_bytes(photo[:-31])
        assert inspect(path)['result'] == 'unverified'
    print('20 independent generated document controls accepted. 30 damaged inputs withheld.')


def inspect(file):
    return json.loads(subprocess.check_output([sys.argv[1], 'check-file', file]))


with tempfile.TemporaryDirectory() as folder:
    check(Path(folder)/'generated')
