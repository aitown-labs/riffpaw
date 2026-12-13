#!/usr/bin/env python3
"""Place one copy under each tool name in bin/ and stage RiffPaw as release/bin/riffpaw."""
import json, os, shutil, subprocess, sys, time
from pathlib import Path

root = Path(__file__).resolve().parents[1]
name = Path(sys.argv[0]).name
exe = root/'release/bin/riffpaw' if name == 'riffpaw' else shutil.which(name, path=os.environ['PATH'])
if not exe or Path(exe).resolve() == Path(__file__).resolve():
    sys.exit("Missing tool")
start = time.monotonic()
p = subprocess.run([exe,*sys.argv[1:]])
entry = dict(tool=name, rc=p.returncode, seconds=round(time.monotonic()-start,3))
with (root/'calls.ndjson').open('a') as f:
    f.write(json.dumps(entry)+'\n')
sys.exit(p.returncode)
