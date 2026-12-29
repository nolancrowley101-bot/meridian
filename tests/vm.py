#!/usr/bin/env python3
"""Boots an image in QEMU and drives it like a person would. Commands on stdin, one per line:
  sleep N | until <text> [timeout] (serial log) | shot FILE.png | click X Y | dbl X Y | rclick X Y | move X Y | drag X Y X2 Y2
  plug NAME FILE | unplug NAME (a USB stick) | key ctrl-c | type TEXT | sh COMMAND (root shell on the serial port; needs the Troubleshoot boot entry) | reset | quit
Coordinates are for a 1280x800 screen unless --size is given."""
import argparse, json, os, re, shutil, socket, subprocess, sys, tempfile, time, zlib, struct
p = argparse.ArgumentParser(); p.add_argument('--iso'); p.add_argument('--disk'); p.add_argument('--sound'); p.add_argument('--direct'); p.add_argument('--uefi', action='store_true'); p.add_argument('--vga', default='virtio-vga'); p.add_argument('--mem', default='2048'); p.add_argument('--size', default='1280x800'); p.add_argument('--name', default='vm'); p.add_argument('--entry', type=int, default=0); p.add_argument('--bus', default='virtio'); p.add_argument('--cpus', default='2'); p.add_argument('--net', default='user'); p.add_argument('--patience', type=float, default=60, help='seconds a command may take'); p.add_argument('--menu', type=float, default=4, help='seconds until the boot menu shows')
a = p.parse_args(); W, H = map(int, a.size.split('x')); d = tempfile.mkdtemp(prefix='vm-'); log = f'{d}/serial'
q = ['qemu-system-x86_64', '-machine', 'q35', '-cpu', 'max', '-accel', 'tcg,thread=multi', '-smp', a.cpus, '-m', a.mem, '-display', 'none', '-qmp', f'unix:{d}/qmp,server=on,wait=off', '-chardev', f'socket,id=s,path={d}/ser,server=on,wait=off,logfile={log}', '-serial', 'chardev:s', '-device', f'{a.vga},xres={W},yres={H}' if a.vga != 'VGA' else 'VGA', '-device', 'qemu-xhci', '-device', 'usb-tablet', '-device', 'usb-kbd']
q += ['-nic', f'{a.net},model=virtio-net-pci'] if a.net != 'none' else ['-nic', 'none']
if a.uefi:
    shutil.copy('/usr/share/OVMF/OVMF_VARS_4M.fd', f'{d}/vars'); q += ['-drive', 'if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd', '-drive', f'if=pflash,format=raw,file={d}/vars']
if a.disk: q += ['-drive', f'if=none,id=hd,format=raw,file={a.disk}', '-device', {'virtio': 'virtio-blk-pci,drive=hd', 'sata': 'ide-hd,drive=hd', 'nvme': 'nvme,drive=hd,serial=1', 'usb': 'usb-storage,drive=hd'}[a.bus]]
# --direct ARGS starts build/vmlinuz and build/system.img without a boot menu; --sound FILE.wav keeps what is played
if a.direct is not None: q += ['-kernel', 'build/vmlinuz', '-initrd', os.environ.get('INITRD', 'build/system.img'), '-append', a.direct]
if a.sound: q += ['-audiodev', 'none,id=au' if a.sound == 'none' else f'wav,id=au,path={a.sound}', '-device', 'intel-hda', '-device', 'hda-duplex,audiodev=au']
if a.iso: q += ['-cdrom', a.iso, '-boot', 'd']
vm = subprocess.Popen(q, stderr=open(f'{d}/err', 'w')); t0 = time.time()
def conn(n):
    for _ in range(100):
        try: s = socket.socket(socket.AF_UNIX); s.connect(f'{d}/{n}'); return s
        except OSError: time.sleep(0.1)
    sys.exit(open(f'{d}/err').read())
qs = conn('qmp'); f = qs.makefile('rw'); f.readline(); ser = conn('ser')
import threading
def drain():  # an unread serial port would fill up and stall the guest
    try:
        while ser.recv(65536): pass
    except OSError: pass
if not os.environ.get('NO_DRAIN'): threading.Thread(target=drain, daemon=True).start()
def qmp(c, **k):
    f.write(json.dumps({'execute': c, 'arguments': k}) + '\n'); f.flush()
    while True:
        r = json.loads(f.readline())
        if 'return' in r: return r['return']
        if 'error' in r: print('qmp', r['error']['desc']); return None
qmp('qmp_capabilities')
def text(): return open(log, errors='replace').read() if os.path.exists(log) else ''
def ev(*e): qmp('input-send-event', events=list(e))
def move(x, y): ev({'type': 'abs', 'data': {'axis': 'x', 'value': int(x * 32767 / W)}}, {'type': 'abs', 'data': {'axis': 'y', 'value': int(y * 32767 / H)}}); time.sleep(0.08)
def btn(b, dn): ev({'type': 'btn', 'data': {'button': b, 'down': dn}}); time.sleep(0.06)
NAMES = {' ': 'spc', '-': 'minus', '=': 'equal', '/': 'slash', '.': 'dot', ',': 'comma', ';': 'semicolon', "'": 'apostrophe', '\\': 'backslash', '`': 'grave_accent', '[': 'bracket_left', ']': 'bracket_right', '\n': 'ret'}
SH = dict(zip('!@#$%^&*()_+{}|:"<>?~', ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0', 'minus', 'equal', 'bracket_left', 'bracket_right', 'backslash', 'semicolon', 'apostrophe', 'comma', 'dot', 'slash', 'grave_accent']))
def keys(l): qmp('send-key', keys=[{'type': 'qcode', 'data': k} for k in l], **{'hold-time': 60}); time.sleep(0.12)
def shot(o):
    qmp('screendump', filename=f'{d}/s.ppm'); time.sleep(0.2); b = open(f'{d}/s.ppm', 'rb').read(); m = re.match(rb'P6\s+(\d+)\s+(\d+)\s+255\s', b); w, h = int(m[1]), int(m[2]); px = b[m.end():]
    raw = b''.join(b'\0' + px[y * w * 3:(y + 1) * w * 3] for y in range(h)); c = lambda t, x: struct.pack('>I', len(x)) + t + x + struct.pack('>I', zlib.crc32(t + x))
    open(o, 'wb').write(b'\x89PNG\r\n\x1a\n' + c(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + c(b'IDAT', zlib.compress(raw, 6)) + c(b'IEND', b'')); print(f'[{a.name}] shot {o} {w}x{h}')
def until(s, t, start=0):
    e = time.time() + t
    while time.time() < e:
        if s in text()[start:]: print(f'[{a.name}] "{s}" after {time.time() - t0:.0f}s'); return True
        if vm.poll() is not None: print(f'[{a.name}] VM exited'); return False
        time.sleep(0.25)
    print(f'[{a.name}] TIMEOUT waiting for "{s}"; serial tail:\n' + text()[-1500:]); return False
if a.entry:
    time.sleep(a.menu)
    for _ in range(a.entry): keys(['down'])
    keys(['ret'])
n = 0
for l in sys.stdin:
    l = l.rstrip('\n'); c, _, r = l.partition(' '); v = r.split()
    if vm.poll() is not None and c != 'log': print(f'[{a.name}] VM has exited at {time.time() - t0:.0f}s'); break
    if c == 'sleep': time.sleep(float(r))
    elif c == 'until': m = re.match(r'(.*?)(?: (\d+))?$', r); until(m[1], int(m[2] or 60)) or vm.poll() is None or sys.exit(1)
    elif c == 'shot': shot(r)
    elif c == 'move': move(*map(float, v))
    elif c in ('click', 'rclick', 'dbl'):
        move(*map(float, v)); b = 'right' if c == 'rclick' else 'left'
        for _ in range(2 if c == 'dbl' else 1): btn(b, True); btn(b, False)
    elif c == 'drag':
        x, y, X, Y = map(float, v); move(x, y); btn('left', True)
        for i in range(1, 9): move(x + (X - x) * i / 8, y + (Y - y) * i / 8)
        btn('left', False)
    elif c == 'key': keys(r.split('-') if r != '-' else ['minus'])
    elif c == 'type':
        for ch in r: keys(['shift', SH[ch]] if ch in SH else ['shift', ch.lower()] if ch.isupper() else [NAMES.get(ch, ch)])
    elif c == 'sh':
        n += 1; s0 = len(text()); ser.sendall(f'{r}; echo END{n}""X\r'.encode()); ok = until(f'END{n}X', a.patience, s0); o = text()[s0:]; print(f'[{a.name}] $ {r}\n' + '\n'.join(x for x in o.replace('\r', '').split('\n')[1:] if f'END{n}X' not in x)[-3500:])
    elif c == 'plug': who, _, z = r.partition(' '); qmp('blockdev-add', **{'node-name': who, 'driver': 'raw', 'file': {'driver': 'file', 'filename': z}}); qmp('device_add', driver='usb-storage', id=who, drive=who, removable=True)
    elif c == 'unplug': qmp('device_del', id=r); time.sleep(1.5); qmp('blockdev-del', **{'node-name': r})
    elif c == 'reset': qmp('system_reset')
    elif c == 'wake': print(f'[{a.name}]', qmp('query-status')); qmp('system_wakeup')
    elif c == 'wait-exit':
        try: vm.wait(float(r)); print(f'[{a.name}] VM powered off at {time.time() - t0:.0f}s')
        except subprocess.TimeoutExpired: print(f'[{a.name}] VM did not power off')
    elif c == 'log': print(text()[-int(r or 3000):])
    elif c == 'quit': break
if vm.poll() is None: vm.terminate(); vm.wait()
shutil.rmtree(d)
