"""Collects what has to go with a release: the licence texts of everything in it, the source of the GPL programs that are
compiled here, and SOURCES.md, which says where the source of every other part is. Arguments: folder of the release, version."""
import json, os, re, shutil, subprocess, sys, tarfile, tomllib
out, ver = sys.argv[1:]; B = 'build'; L = f'{B}/licences'; shutil.rmtree(L, ignore_errors=True); os.makedirs(L)
def pkgs(p):
    r = []
    for b in open(p, encoding='utf-8').read().split('\n\n'):
        d = {l[0]: l[2:] for l in b.splitlines() if l[1:2] == ':' and l[0] in 'PVLUoc'}
        if 'P' in d: r.append(d)
    return r
hw = pkgs(f'{B}/hwroot/lib/apk/db/installed')

# ---- firmware: the texts come from the collection it was taken from, in the same version ----
shutil.copytree(f'{B}/firmware-licences', f'{L}/firmware'); w = [d for d in os.listdir(f'{B}/firmware-licences') if d.startswith('linux-firmware-')]; assert len(w) == 1, w; fw = f'{B}/firmware-licences/{w[0]}'
# every firmware file in the image has to be in its list, in a section that allows handing it on
lic, files = {}, []
def done():
    for f in files: lic.setdefault(f, text)
text = ''
for l in open(f'{fw}/WHENCE', encoding='utf-8'):
    if l.startswith('-----'): done(); files, text = [], ''
    elif m := re.match(r'(?:File|RawFile|Link): *"?([^"\n]+?)"?(?: *-> .*)?$', l): files.append(m[1].replace('\\ ', ' ').strip())
    elif m := re.match(r'Licen[cs]e: *(.*)', l): text = (text + ' ' + m[1]).strip()
done(); other = []
for d, _, fs in os.walk(f'{B}/hwroot/lib/firmware'):
    for f in fs:
        n = re.sub(r'\.(zst|xz)$', '', os.path.relpath(os.path.join(d, f), f'{B}/hwroot/lib/firmware'))
        if n not in lic:
            if not re.match(r'(intel|amd)/sof|regulatory\.db', n): sys.exit(f'{n} is not in the list of firmware that may be handed on')
            other.append(n)
        elif not re.search(r'redistributable|GPL|MIT|BSD|Apache', lic[n], re.I) or 'no source' in lic[n]: sys.exit(f'{n} may not be handed on: {lic[n]}')
print('  firmware: every file may be handed on;', len(other), 'of them from the sound and radio projects')

# ---- the Rust libraries inside the meridian program ----
meta = json.loads(subprocess.run(['cargo', 'metadata', '--format-version', '1', '--locked', '--filter-platform', 'x86_64-unknown-linux-musl'], capture_output=True, text=True, check=True).stdout)
rust = sorted([p for p in meta['packages'] if p['source']], key=lambda p: p['name'])
for p in rust:
    src = os.path.dirname(p['manifest_path']); t = [f for f in os.listdir(src) if re.match(r'(licen[cs]e|copying|copyright|notice|unlicense)', f, re.I)]; os.makedirs(f'{L}/rust/{p["name"]}-{p["version"]}', exist_ok=True)
    for f in t: (shutil.copytree if os.path.isdir(f'{src}/{f}') else shutil.copy)(f'{src}/{f}', f'{L}/rust/{p["name"]}-{p["version"]}/{f}')
    if not t: open(f'{L}/rust/{p["name"]}-{p["version"]}/LICENSE', 'w').write(f'{p["license"]}\n{", ".join(p["authors"])}\n{p["repository"]}\n')

# ---- what is compiled here ----
src = {'linux': 'https://cdn.kernel.org/pub/linux/kernel/v6.x/', 'busybox': 'https://busybox.net/downloads/', 'e2fsprogs': 'https://e2fsprogs.sourceforge.net/'}; tars = []
for n in src:
    t = [f for f in os.listdir(f'{B}/dl') if f.startswith(n + '-') and '.tar.' in f]; assert len(t) == 1, t; tars.append(t[0]); shutil.copy(f'{B}/dl/{t[0]}', out)
    for f in ('COPYING', 'LICENSE', 'NOTICE', 'LICENSES'):
        p = f'{B}/src/{t[0].split(".tar")[0]}/{f}'
        if os.path.isdir(p): shutil.copytree(p, f'{L}/{n}/{f}')
        elif os.path.exists(p): os.makedirs(f'{L}/{n}', exist_ok=True); shutil.copy(p, f'{L}/{n}/{f}')
for n in ('inter', 'jetbrains-mono'):
    for d, _, fs in os.walk(f'{B}/src/{n}'):
        for f in fs:
            if re.match(r'(licen[cs]e|ofl)', f, re.I): os.makedirs(f'{L}/fonts', exist_ok=True); shutil.copy(os.path.join(d, f), f'{L}/fonts/{n}-{f}')
os.makedirs(f'{L}/node', exist_ok=True); shutil.copy(f'{B}/dl/node-LICENSE', f'{L}/node/LICENSE')
with tarfile.open(f'{out}/licences.tar.xz', 'w:xz') as z: z.add(L, 'licences', filter=lambda i: (setattr(i, 'uid', 0), setattr(i, 'gid', 0), setattr(i, 'uname', ''), setattr(i, 'gname', ''), i)[-1])

row = lambda p: f"| {p['P']} | {p['V']} | {p['L']} | [recipe and patches](https://gitlab.alpinelinux.org/alpine/aports/-/tree/{p['c']}) `{p['o']}` | {p.get('U', '')} |"
open(f'{out}/SOURCES.md', 'w').write(f'''# Where the source of Meridian {ver} is

Meridian's own source is this repository at the tag `v{ver}`. The licence texts of all parts are in `licences.tar.xz`, those of OpenClaw,
Node.js and their libraries also inside `openclaw.img`.

## Compiled from source for this release

The archives are attached to this release, unchanged. The scripts that build them, and the kernel's options, are in this repository
(`scripts/build-kernel.sh`, `scripts/build-base.sh`, `kernel/`).

''' + ''.join(f'- `{t}` (from {src[t.split("-")[0]]})\n' for t in tars) + f'''
## Ready-made packages of Alpine Linux, unchanged

They are in `hardware.img`, some also in `system.img` (cryptsetup, btrfs-progs and the libraries they use) and `voice.img` (whisper.cpp, ggml and
the compiler's libraries). The recipe names the original source, which Alpine also keeps at https://distfiles.alpinelinux.org/distfiles/v3.25/.

| Package | Version | Licence | Alpine's source | Project |
|---|---|---|---|---|
''' + '\n'.join(row(p) for p in sorted(hw, key=lambda p: p['P'])) + f'''

`system.img` also has Alpine's `apk-tools` (GPL-2.0-only, https://gitlab.alpinelinux.org/alpine/apk-tools) and the list of certificate
authorities (MPL-2.0). `voice.img` has whisper.cpp and ggml (MIT, https://github.com/ggml-org/whisper.cpp) and the speech model Whisper base by OpenAI (MIT).

## Libraries in the program `meridian`

''' + '\n'.join(f"- {p['name']} {p['version']} ({p['license']}, {p['repository']})" for p in rust) + '''

## OpenClaw

Exact versions, addresses and checksums of OpenClaw and all its libraries are in `openclaw/package-lock.json` in this repository.
''')
print('  licences for', len(rust), 'Rust libraries and', len(hw), 'packages')
