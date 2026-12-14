"""Run both suites on a copy with one required sample per unpinned block. Never edits the original."""
import sys,subprocess,tempfile,shutil
from pathlib import Path
src=Path(__file__).resolve().parent
pr=Path(sys.argv[1]).resolve(strict=True)
out=Path(sys.argv[2]).absolute()
out.mkdir(exist_ok=False)
with tempfile.TemporaryDirectory(dir=out) as temp:
    d=Path(temp)
    for f in ['bench.py','blind.py']:shutil.copy(src/f,d/f)
    s=(src/'recover.rs').read_text()
    assert s.count('rule.len() < 2')==1
    (d/'recover.rs').write_text(s.replace('rule.len() < 2','rule.len() < 1'))
    subprocess.run([sys.executable,d/'blind.py',out/'blind'],check=True)
    subprocess.run([sys.executable,d/'bench.py',pr,out/'paired'],check=True)
