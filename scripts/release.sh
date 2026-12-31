#!/bin/bash
# Makes the files of a release, for computers that update themselves: scripts/release.sh [ADDRESS] [OLD.json]
#   ADDRESS  where the files will be found; without it, the release of this version on GitHub
#   OLD.json the description of the release before; images that did not change are then taken from there
# Files go to build/release, with the disc image for new computers. The developer tools are only on that: computers keep the ones
# they have, and fetch new versions of the AI tools from their makers. Licence texts go along; SOURCES.md says where the source is.
# Releases stay online: later ones point to the images and source archives of earlier ones.
set -euo pipefail
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1); R=build/release; rm -rf $R; mkdir -p $R
AT="${1:-https://github.com/nolancrowley101-bot/meridian/releases/download/v$V/}" OLD="${2:-}" V=$V python3 -I - <<'P'
import hashlib, json, os, shutil, sys, time
b, r = 'build/iso/boot/', 'build/release/'; old = {f['sha256']: f['url'] for f in json.load(open(os.environ['OLD']))['files']} if os.environ['OLD'] else {}; files = []
for n in ['vmlinuz', 'system.img', 'drivers.img', 'hardware.img', 'openclaw.img', 'voice.img']:
    h = hashlib.sha256(open(b + n, 'rb').read()).hexdigest(); url = old.get(h)
    if not url: url = os.environ['AT'] + n; shutil.copy(b + n, r + n)
    files.append({'name': n, 'sha256': h, 'size': os.path.getsize(b + n), 'url': url})
notes = [l[2:].strip() for l in open('NEWS.md').read().split('\n## ')[1].splitlines() if l.startswith('- ')]; assert open('NEWS.md').read().split('\n## ')[1].startswith(os.environ['V']), 'NEWS.md has no entry for this version'
json.dump({'version': os.environ['V'], 'date': time.strftime('%Y-%m-%d'), 'notes': notes, 'files': files, **json.load(open('build/ai.json'))}, open(r + 'meridian.json', 'w'), indent=1)
P
cp build/legal/* build/meridian.iso hyper-v/Start-Meridian.ps1 $R/
ls -la $R | awk 'NR > 3 {print $NF": "$5" bytes"}'
