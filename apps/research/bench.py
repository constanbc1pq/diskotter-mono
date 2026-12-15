"""Offline performance capture for regular, explicitly selected fixtures only. Requires psutil."""
import argparse
import csv
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import psutil
from field import require,sha,SCHEMAS

def observe(args, build, size):
    # Only watch the explicitly selected instance. Never stop or attach to its process.
    proc=psutil.Process(args.pid)
    require(Path(proc.exe()).samefile(args.exe) and args.control and args.control.is_dir(),'wrong process or control folder')
    done,first,abort=[args.control/k for k in ('done','first','abort')]
    require(not any(x.exists() for x in (done,first,abort)),'clear control markers before starting')
    start=time.monotonic()
    first_ms=''
    peak=0
    samples=[]
    outcome='ok'
    index_bytes=0
    while True:
        elapsed=time.monotonic()-start
        if elapsed>=args.seconds or abort.exists():
            outcome='aborted'
            break
        try:
            if not proc.is_running():
                outcome='exited'
                break
            rss=proc.memory_info().rss
            for worker in proc.children(recursive=True):
                try:
                    rss+=worker.memory_info().rss
                except psutil.NoSuchProcess:
                    pass
        except (psutil.AccessDenied,psutil.NoSuchProcess):
            outcome='unavailable'
            break
        peak=max(peak,rss)
        if peak>2<<30:
            outcome='memory'
            break
        if first_ms=='' and first.exists():
            first_ms=round(elapsed*1000)
        if elapsed>=len(samples)*30:
            samples.append(rss)
        if done.exists():
            require(done.is_file() and not done.is_symlink() and done.stat().st_size<=32,'invalid completion marker')
            raw=done.read_text().strip()
            require(raw.isdigit() or (not raw and args.phase!='index'),'write measured index bytes to done')
            index_bytes=int(raw or 0)
            break
        time.sleep(.1)
    bounded=''
    if args.phase=='soak' and len(samples)>=960:
        from statistics import median
        bounded=int(median(samples[-60:])<=max(median(samples[60:120])*1.25,median(samples[60:120])+(64<<20)))
    return dict(build=build,medium=args.medium,reader=args.reader,gib=args.gib,trial=args.trial,
        phase=args.phase,mbps=round(size/(1<<20)/max(elapsed,.00001),3) if args.phase=='image' else 0,
        rss_bytes=peak,index_bytes=index_bytes,first_ms=first_ms,hours=round(elapsed/3600,6),
        growth_bounded=bounded,outcome=outcome)

def run(args):
    if args.pid:
        require(args.phase!='baseline' and args.gib and 0<args.seconds<=86400,'size and duration')
        return observe(args,sha(args.exe),args.gib<<30)
    require(args.phase in ('baseline','index','solve','decode') and args.image,'select a fixture or --pid')
    src=args.image
    require(src.is_file() and not src.is_symlink() and src.stat().st_size>0,'regular fixture required')
    size=src.stat().st_size
    require(args.exe.is_file() and 0<args.seconds<=86400,'executable or timeout')
    require(all(re.fullmatch(r'[\w-]{1,32}',key) for key in (args.reader,args.medium,args.trial)),'anonymous codes')
    build=sha(args.exe)
    # This probe always reports the measured executable's hash. Never attribute CLI timings to a GUI build.
    timer=time.monotonic
    before=sha(src)
    peak=0
    first=None
    outcome='ok'
    command={'solve':'video-fragments','decode':'verify-media','index':'ntfs-index'}
    start=timer()
    if args.phase=='baseline':
        with src.open('rb') as f:
            while f.read(1<<20):
                if timer()-start>=args.seconds:
                    outcome='timeout'
                    break
        peak=psutil.Process().memory_info().rss
    else:
        proc=subprocess.Popen([args.exe.resolve(),command[args.phase],src.resolve()],stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL,stdin=subprocess.DEVNULL)
        try:
            process=psutil.Process(proc.pid)
            while proc.poll() is None:
                try:
                    peak=max(peak,sum(x.memory_info().rss for x in [process,*process.children(recursive=True)]))
                except psutil.NoSuchProcess:
                    pass
                if timer()-start>=args.seconds or peak>2<<30:
                    outcome='timeout' if timer()-start>=args.seconds else 'memory'
                    break
                time.sleep(.025)
        finally:
            if proc.poll() is None:
                try:
                    for child in process.children(recursive=True):
                        child.kill()
                except psutil.NoSuchProcess:
                    pass
                proc.kill()
            code=proc.wait()
        if code and outcome=='ok':
            outcome='failed'
        if args.phase=='index' and outcome=='ok':
            # Metadata timing is not a verified first-candidate timestamp.
            first=''
    elapsed=timer()-start
    if sha(src)!=before:
        outcome='source_changed'
    gib=str(size>>30) if size%(1<<30)==0 else '0'
    return dict(build=build,medium=args.medium,reader=args.reader,gib=gib,trial=args.trial,phase=args.phase,
      mbps=round(size/(1<<20)/max(elapsed,.00001),3) if args.phase=='baseline' else 0,
      rss_bytes=peak,index_bytes=0,first_ms=first or '',hours=round(elapsed/3600,6),growth_bounded='',outcome=outcome)

if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('exe',type=Path)
    p.add_argument('image',type=Path,nargs='?')
    p.add_argument('--pid',type=int)
    p.add_argument('--control',type=Path)
    p.add_argument('--gib',type=int,choices=[32,128])
    p.add_argument('--phase',required=True,choices=['baseline','index','solve','decode','image','export','soak'])
    for name in ('medium','reader','trial'):
        p.add_argument('--'+name,required=True)
    p.add_argument('--seconds',type=int,default=600)
    entry=run(p.parse_args())
    csv.DictWriter(sys.stdout,fieldnames=SCHEMAS['performance'].split()).writerow(entry)
    sys.exit(0 if entry['outcome']=='ok' else 1)
