"""Synthetic old card layout probes. Run from the checkout, never mount these images."""
import sys,runpy,tempfile,json,subprocess,struct
from pathlib import Path
fn=runpy.run_path('qa/card_check.py')
put,image,checksum=fn['put'],fn['image'],fn['checksum']
summary=[]
with tempfile.TemporaryDirectory(dir=sys.argv[2]) as scratch:
    for ex in (False,True):
        for shift in (1,2,3):
            raw=bytearray(8<<20)
            total=len(raw)//512
            table=24 if ex else 32
            heap=table+64
            spc=1<<shift
            count=(total-heap)//spc
            raw[0]=235
            raw[510:512]=bytes([85,170])
            for c in [0,1,2,3]:put(raw,table*512+4*c,'I',0xffffffff)
            if ex:
                raw[3:11]=b'EXFAT   '
                put(raw,72,'QIIIII',total,table,64,heap,count,2)
                put(raw,108,'BBB',9,shift,1)
                check=checksum((n for i,n in enumerate(raw[:11*512]) if i not in [106,107,112]),32)
                raw[11*512:12*512]=struct.pack('<I',check)*128
                raw[heap*512]=129
                put(raw,heap*512+20,'IQ',3,(count+7)//8)
                raw[(heap+spc)*512]=3
            else:
                put(raw,11,'HBHB',512,spc,table,1)
                put(raw,32,'IIHHI',total,64,0,0,2)
                raw[82:90]=b'FAT32   '
            old,expected=image(ex)
            old[0]=235
            if ex:
                check=checksum((n for i,n in enumerate(old[:11*512]) if i not in [106,107,112]),32)
                old[11*512:12*512]=struct.pack('<I',check)*128
            off=1<<20
            raw[off:off+len(old)]=old
            # Second plausible older table overlaps the first one's unused tail.
            second=3<<20
            raw[second:second+len(old)]=old
            # Allocate one previously used file in the new active layout.
            cluster=(off//512+64-2)//spc
            if ex:raw[(heap+spc)*512+cluster//8]|=1<<(cluster%8)
            else:put(raw,table*512+4*(2+cluster),'I',0xffffffff)
            path=Path(scratch)/'old-card.img'
            path.write_bytes(raw)
            result=json.loads(subprocess.check_output([sys.argv[1],'card-layouts',path]))
            match=next(x for x in result[1:4] if int(x['volume_offset'])==off and x['cluster_bytes']==512)
            actual={x['path']:x['sha256'] for x in match['candidates']}
            assert '旅行-00.mp4' not in actual
            assert all(expected.get(k)==v for k,v in actual.items()) and len(actual)>40
            alternate=next(x for x in result[1:4] if int(x['volume_offset'])==second and x['cluster_bytes']==512)
            spans=match.get('excluded',[])
            assert spans and spans[0]['reason']=='allocated_now' and int(spans[0]['end'])>int(spans[0]['start'])
            assert len(alternate['candidates'])==50
            summary.append(dict(second_rank=result.index(alternate),conflicts=spans,fs='exFAT' if ex else 'FAT32',current_cluster=spc*512,old_cluster=512,rank=result.index(match),matched=len(actual),withheld=match['withheld']))
print(json.dumps(summary))
