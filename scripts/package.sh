#!/bin/bash
# Makes the two downloads in build/dist: everything Hyper-V needs, and the source.
set -euo pipefail
cd "$(dirname "$0")/.."; mkdir -p build/dist
python3 -I - <<'P'
import os, zipfile
def make(out, items):
    with zipfile.ZipFile(out + '.new', 'w', zipfile.ZIP_DEFLATED) as z:
        for src, dst in items: z.write(src, dst)
    os.replace(out + '.new', out); print(out, os.path.getsize(out), 'bytes')
make('build/dist/meridian-hyper-v.zip', [('build/meridian.iso', 'Meridian/meridian.iso'), ('hyper-v/Start-Meridian.ps1', 'Meridian/Start-Meridian.ps1'), ('README.md', 'Meridian/README.md')])
src = []
for d, ds, fs in os.walk('.'):
    ds[:] = [x for x in ds if x not in ('build', '__pycache__', '.git', 'target')]; src += [(os.path.join(d, f), os.path.normpath(os.path.join('meridian', d, f))) for f in fs]
make('build/dist/meridian-source.zip', sorted(src))
P
