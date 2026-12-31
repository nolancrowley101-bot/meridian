"""Removes firmware that no driver here asks for. Arguments: folder of the modules, folder of the firmware,
WHENCE, the list of the files that may be handed on."""
import os, re, subprocess, sys
mods, fw, whence = sys.argv[1:]
listed = {m[1].replace('\\ ', ' ').strip() for l in open(whence, encoding='utf-8') if (m := re.match(r'(?:File|RawFile|Link): *"?([^"\n]+?)"?(?: *-> .*)?$', l))}
ko = [os.path.join(d, f) for d, _, fs in os.walk(mods) for f in fs if f.endswith('.ko')]
names = set()
for i in range(0, len(ko), 200): names |= set(subprocess.run(['modinfo', '-F', 'firmware'] + ko[i:i + 200], capture_output=True, text=True).stdout.split())
# names that drivers put together while they run, or that are looked up by the sound topology
ALWAYS = [r'regulatory\.db', r'intel/sof', r'amd/sof', r'intel/ibt-', r'intel/bt', r'rtl_bt/', r'qca/', r'mediatek/(BT|mt7|bt)', r'mediatek/WIFI', r'ath3k', r'ar3k/', r'cirrus/cs35l(41|56)', r'(ti/|)(TAS2|TIAS|tas2)', r'brcm/', r'cypress/', r'intel/(avs|vsc|fw_sst)', r'rtl_nic/', r'rtw8', r'rtlwifi/', r'ath1[012]k/', r'ath9k_htc/']
keep = re.compile('^(' + '|'.join(ALWAYS) + ')')
have = {}
for d, _, fs in os.walk(fw):
    for f in fs: p = os.path.join(d, f); have[os.path.relpath(p, fw)] = p
bare = lambda n: re.sub(r'\.(zst|xz)$', '', n)
# Intel Wi-Fi drivers try the version they know, then older ones: only the newest that fits is needed
best = {}
for n in names:
    m = re.match(r'^(.*iwlwifi-.*-)(\d+)\.ucode$', n)
    if m: best[m[1]] = max(best.get(m[1], 0), int(m[2]))
want = set()
for n in have:
    b = bare(n)
    if b in names or keep.match(b) or any('*' in x and re.fullmatch(re.escape(x).replace(r'\*', '.*'), b) for x in names if '*' in x): want.add(n)
wifi = {}
for n in have:
    m = re.match(r'^((?:intel/iwlwifi/)?iwlwifi-.*-)(\d+)\.ucode$', bare(n))
    if m:
        k = m[1].split('/')[-1]; top = max([v for p, v in best.items() if p.split('/')[-1] == k] or [0]); want.discard(n)
        if top and int(m[2]) <= top: wifi.setdefault(k, []).append((int(m[2]), n))
    elif re.search(r'iwlwifi-.*\.(pnvm|iml)$', bare(n)): want.add(n)
for k, v in wifi.items(): want.add(max(v)[1])
# what a kept link points to
for n in list(want):
    p = have[n]
    while os.path.islink(p):
        p = os.path.normpath(os.path.join(os.path.dirname(p), os.readlink(p))); r = os.path.relpath(p, fw)
        if r not in have: break
        want.add(r)
# Alpine adds files for the Raspberry Pi and other small boards that are not in the list, so nobody says that they may be handed
# on. The sound firmware (sof) and the radio rules come from projects of their own, with open licences
odd = {n for n in want if bare(n) not in listed and not re.match(r'(intel|amd)/sof|regulatory\.db', n)}; want -= odd
gone = 0
for n, p in have.items():
    if n not in want: gone += 0 if os.path.islink(p) else os.path.getsize(p); os.unlink(p)
for d, ds, fs in os.walk(fw, topdown=False):
    if not os.listdir(d): os.rmdir(d)
print(f'firmware: kept {len(want)} files, removed {gone >> 20} MB, {len(odd)} files without a licence')
