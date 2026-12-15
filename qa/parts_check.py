"""Exercise only generated media and minimum Office parts, never user documents."""
import io,json,struct,subprocess,sys,tempfile,zipfile
from pathlib import Path

def package(kind,i):
    doc=kind=='DOCX'
    part='word/document.xml' if doc else 'xl/workbook.xml'
    ct="application/vnd.openxmlformats-officedocument."
    kind="wordprocessingml.document.main+xml" if doc else "spreadsheetml.sheet.main+xml"
    rel="http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
    extra='' if doc else f'<Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}spreadsheetml.worksheet+xml"/>'
    stream=io.BytesIO()
    with zipfile.ZipFile(stream,'w',zipfile.ZIP_DEFLATED) as z:
        z.writestr('[Content_Types].xml',f'<Types><Override PartName="/{part}" ContentType="{ct}{kind}"/>{extra}</Types>')
        z.writestr('_rels/.rels',f'<Relationships><Relationship Type="{rel}officeDocument" Target="{part}"/></Relationships>')
        if doc:
            if i<20:z.writestr(part,f'<w:document xmlns:w="urn:fixture"><w:body><w:p><w:t>{i}</w:t></w:p></w:body></w:document>')
        else:
            z.writestr(part,f'<workbook xmlns:r="urn:fixture"><sheets><sheet r:id="rId{i}"/></sheets></workbook>')
            z.writestr('xl/_rels/workbook.xml.rels',f'<Relationships><Relationship Type="{rel}worksheet" Id="rId{i}" Target="worksheets/sheet1.xml"/></Relationships>')
            if i<20:z.writestr('xl/worksheets/sheet1.xml','<worksheet><sheetData/></worksheet>')
    return stream.getvalue()

def photo(i):
    return subprocess.check_output(['ffmpeg','-v','error','-f','lavfi','-i',f'testsrc2=size={96+2*i}x64','-frames:v','1','-c:v','mjpeg','-f','image2pipe','pipe:1'])

with tempfile.TemporaryDirectory(dir=sys.argv[2]) as scratch:
    path=Path(scratch)/'input'
    thumb=photo(0)
    for kind in ['JPEG','DOCX','XLSX']:
        for i in range(30):
            if kind=='JPEG':
                data=photo(i)
                if i%2==0:data=data[:2]+b'\xff\xe1'+struct.pack('>H',len(thumb)+2)+thumb+data[2:]
                if i>=20:data=data[:-13]
            else:data=package(kind,i)
            path.write_bytes(data)
            result=json.loads(subprocess.check_output([sys.argv[1],'check-file',path]))
            if kind=='JPEG':assert result['thumbnail']==(i%2==0)
            if i<20:
                assert result['format']==kind and result['result'] in ['image_decoded','required_parts_checked']
            else:assert result['result']=='unverified'
        print(kind,'20 generated structures checked / 10 damaged withheld')

