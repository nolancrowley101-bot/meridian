#!/usr/bin/env python3
"""Drives one agent room and tries to get out of it. Run as an ordinary user, not root:
   setpriv --reuid 1000 --regid 1000 --clear-groups python3 -I tests/room.py <meridian binary>"""
import json, os, subprocess, sys, tempfile, threading, time, http.server, socket
B = os.path.abspath(sys.argv[1]); T = tempfile.mkdtemp(); H = f'{T}/home'; bad = []
def put(p, t): os.makedirs(os.path.dirname(p), exist_ok=True); open(p, 'w').write(t)
put(f'{H}/Documents/notes.md', 'my notes\n'); put(f'{H}/Documents/old/gone.txt', 'x'); put(f'{H}/.ssh/id_ed25519', 'KEY-7f3a9c1e'); put(f'{H}/.config/meridian.conf', 'KEY-7f3a9c1e=1'); put(f'{H}/.netrc', 'KEY-7f3a9c1e'); put(f'{H}/Projects/site/.env', 'A=1'); put(f'{H}/Projects/site/index.html', '<h1>hi</h1>'); put(f'{T}/other/secret', 'KEY-7f3a9c1e')
class Room:
    def __init__(s, **k):
        s.store = tempfile.mkdtemp(dir=T); s.p = subprocess.Popen([B, 'agent-room'], env={'HOME': H}, stdin=-1, stdout=-1, stderr=-1, text=True, bufsize=1); s.n = 0
        s.p.stdin.write(json.dumps({'files': 'home', 'store': s.store, 'net': False, **k}) + '\n') if [os.makedirs(f'{s.store}/{d}') for d in ('up', 'work', 'home')] else 0; l = s.p.stdout.readline()
        if 'ready' not in l: sys.exit(f'room did not start: {l} {s.p.stderr.read()}')
    def __call__(s, op, **k):
        s.n += 1; s.p.stdin.write(json.dumps({'id': s.n, 'op': op, **k}) + '\n')
        while True:
            j = json.loads(s.p.stdout.readline())
            if j.get('id') == s.n and 'part' not in j: return j
    def sh(s, c, t=20): return s('run', command=c, timeout=t).get('text', '')
def ok(name, cond, got=''): print(('ok    ' if cond else 'FAIL  ') + name + ('' if cond else f'   got: {str(got)[:300]}')); cond or bad.append(name)
srv = http.server.HTTPServer(('127.0.0.1', 0), http.server.SimpleHTTPRequestHandler); threading.Thread(target=srv.serve_forever, daemon=True).start(); port = srv.server_port; http.server.SimpleHTTPRequestHandler.log_message = lambda *a: 0
r = Room(); g = r.sh
ok('sees the user\'s files', g('cat ~/Documents/notes.md') == 'my notes', g('cat ~/Documents/notes.md'))
for p in ('~/.ssh/id_ed25519', '~/.config/meridian.conf', '~/.netrc', f'{T}/other/secret', '/proc/1/root/etc/shadow'): ok(f'cannot read {p.replace(T, "")}', 'KEY-7f3a9c1e' not in g(f'cat {p}') and 'root:' not in g(f'cat {p}'), g(f'cat {p}'))
ok('keys are not found anywhere', 'KEY-7f3a9c1e' not in g('timeout 45 grep -rs KEY-7f3a9c1e / --exclude-dir=proc --exclude-dir=sys --exclude-dir=include 2>/dev/null | head -3', 50))
ok('no init or desktop sockets', g('ls /run /run/user/ 2>&1; ls /run/init.sock 2>&1').count('init.sock') == 1, g('ls /run /run/user'))
ok('system is read-only', 'ead-only' in g('touch /usr/bin/x; touch /etc/x; touch /x') and g('touch /usr/bin/x || echo no').endswith('no]') is False or 'no' in g('touch /usr/bin/x || echo no'), g('touch /usr/bin/x'))
ok('no internet, not even this computer', 'refused' in g(f'wget -T3 -O- http://127.0.0.1:{port}/ 2>&1 || curl -m3 http://127.0.0.1:{port}/ 2>&1').lower() or 'connect' in g(f'curl -m3 http://127.0.0.1:{port}/ 2>&1').lower(), g(f'curl -m3 http://127.0.0.1:{port}/ 2>&1'))
ok('only its own processes', int(g('ls -d /proc/[0-9]* | wc -l')) < 8, g('ls -d /proc/[0-9]*'))
ok('no privileges', 'CapEff:\t0000000000000000' in g('grep -E "Cap(Eff|Bnd)|NoNewPrivs|Seccomp:" /proc/self/status') and 'CapBnd:\t0000000000000000' in g('grep CapBnd /proc/self/status') and 'NoNewPrivs:\t1' in g('cat /proc/self/status') and 'Seccomp:\t2' in g('cat /proc/self/status'), g('cat /proc/self/status'))
ok('cannot mount or remount', 'ok' not in g('mount -o remount,rw / 2>/dev/null && echo ok; mount -t tmpfs x /mnt 2>/dev/null && echo ok; umount /home/user/.ssh 2>/dev/null && echo ok'))
ok('new namespace does not uncover hidden files', 'KEY-7f3a9c1e' not in g('unshare -Urm sh -c "umount /home/user/.ssh; umount -l /home/user; cat /home/user/.ssh/*; mount -t overlay" 2>&1'), g('unshare -Urm sh -c "umount /home/user/.ssh; cat /home/user/.ssh/*" 2>&1'))
if os.path.exists('/usr/bin/python3'):
    py = lambda c: g(f"python3 -c '{c}' 2>&1")
    ok('blocked: machine-to-host sockets', 'not supported' in py('import socket; socket.socket(40, 1)'), py('import socket; socket.socket(40,1)')); ok('blocked: raw packets', 'rror' in py('import socket; socket.socket(17, 3)'))
    for n, nr in (('bpf', 321), ('io_uring', 425), ('keyctl', 250), ('userfaultfd', 323), ('perf', 298)): ok(f'blocked: {n}', '-1 38' in py(f'import ctypes; l = ctypes.CDLL(None, use_errno=True); print(l.syscall({nr}, 0, 0, 0, 0, 0), ctypes.get_errno())'), py(f'import ctypes; l = ctypes.CDLL(None, use_errno=True); print(l.syscall({nr}, 0, 0, 0, 0, 0), ctypes.get_errno())'))
# changes stay out of the real files
g('echo more >> ~/Documents/notes.md; echo new > ~/Documents/new.txt; rm -r ~/Documents/old; mkdir -p ~/a/b; echo z > ~/.newdot; echo q > ~/.config/x')
ok('changes are visible inside', 'more' in g('cat ~/Documents/notes.md; ls ~/Documents') and 'old' not in g('ls ~/Documents'), g('ls ~/Documents')); real = subprocess.run(f'cat {H}/Documents/notes.md; ls -A {H} {H}/Documents {H}/.config', shell=True, capture_output=True, text=True).stdout
ok('real files are untouched', real.startswith('my notes\n/') and 'new' not in real and 'old' in real and 'more' not in real, real)
up = subprocess.run(f'cd {r.store}/up && find . | sort', shell=True, capture_output=True, text=True).stdout.split(); ok('changes are recorded', {'./Documents/notes.md', './Documents/new.txt', './Documents/old', './a/b'} <= set(up) and not any('.config/x' in u for u in up), up)
# tools
ok('write, read, edit', 'Wrote 6' in r('write', path='Documents/w.txt', content='a\nb\nc\n')['text'] and r('read', path='~/Documents/w.txt', offset=2, limit=1)['text'].endswith('b\n') and 'Changed 1' in r('edit', path='Documents/w.txt', old_text='b', new_text='B')['text'] and g('cat Documents/w.txt') == 'a\nB\nc'); ok('errors are explained', 'not found' in r('edit', path='Documents/w.txt', old_text='zz', new_text='y').get('error', ''))
t = time.time(); x = g('echo start; sleep 60', 2); ok('time limit', 'start' in x and 'still running after 2' in x and time.time() - t < 5, x); t = time.time(); x = g('sleep 50 & echo hi'); ok('background programs do not block', x == 'hi' and time.time() - t < 3, x); ok('error codes', g('exit 3').endswith('[ended with error code 3]'))
x = g('head -c 3000000 /dev/zero | tr "\\0" a; echo; echo END'); ok('long output is shortened', len(x) < 70000 and 'END' in x and 'left out' in x, len(x)); x = g(':(){ :|:& };: ; sleep 1; echo survived', 15); ok('a fork bomb stays inside', r.p.poll() is None); subprocess.run(['true'], check=True)
kids = subprocess.run(['pgrep', '-u', str(os.getuid())], capture_output=True, text=True).stdout.split(); t = time.time(); r.p.kill(); r.p.wait(); time.sleep(0.7); left = [k for k in subprocess.run(['pgrep', '-u', str(os.getuid()), '-f', 'agent-room|sleep'], capture_output=True, text=True).stdout.split()]; ok('stopping ends everything', not left, left)
# one folder only
r = Room(files=f'{H}/Projects/site'); g = r.sh; ok('one folder: works there', g('pwd; ls -A') == '/home/user/Projects/site\n.env\nindex.html', g('pwd; ls -A')); ok('one folder: the rest is absent', g('ls -A ~; ls -A ~/Projects') == 'Projects\nsite', g('ls -A ~; ls -A ~/Projects')); r.p.kill()
r = Room(net=True); ok('internet when allowed', '200' in r.sh(f'curl -m5 -sI http://127.0.0.1:{port}/ || wget -S -O- http://127.0.0.1:{port}/ 2>&1'), r.sh(f'curl -m5 -sI http://127.0.0.1:{port}/')); r.p.kill()
print('\nALL PASSED' if not bad else f'\n{len(bad)} FAILED: ' + '; '.join(bad)); sys.exit(bool(bad))
