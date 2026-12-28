#!/usr/bin/env python3
"""Agents on the real system: boots the disc image in QEMU, with tests/brain.py on this computer standing in for the AI
service (through a proxy and a test certificate, so nothing leaves this machine), and checks the parts that only exist
there: how the key is typed in and kept, who can read it, the emergency stop, the command line, `meridian mcp`, and
whether tasks survive installing to a disk.   vm_agents.py OUT_DIR live|install|installed [--uefi]
Without hardware help for virtual machines (no /dev/kvm) OpenClaw takes minutes to start, so each part takes 15 to 50 minutes."""
import http.server, os, re, subprocess, sys, tempfile, threading, functools
HERE = os.path.dirname(os.path.abspath(__file__)); ISO = os.environ.get('ISO', f'{HERE}/../build/meridian.iso'); KEY = 'sk-test-123'; OUT, PART = sys.argv[1:3]; os.makedirs(OUT, exist_ok=True)
d = tempfile.mkdtemp(prefix='vma-'); brain = subprocess.Popen([sys.executable, '-I', f'{HERE}/brain.py', d], stdout=-1, text=True); port = int(brain.stdout.readline())
LIB = f'''c() {{ if sh -c "$2" >/tmp/c.log 2>&1; then echo "OK   $1"; else echo "FAIL $1: $(head -c 700 /tmp/c.log)"; fi; }}
S=/etc/meridian; [ -e /data/.meridian ] && S=/data/etc; export S
cat > /tmp/u <<'E'
#!/bin/sh
exec su user -c "export XDG_RUNTIME_DIR=/run/user HOME=/home/user; cd; $1"
E
chmod 755 /tmp/u
soon() {{ for i in $(seq $1); do sh -c "$2" >/dev/null 2>&1 && return; sleep 1; done; }}
up() {{ A=$(cut -d. -f1 /proc/uptime); c "OpenClaw starts" "/tmp/u 'agent do hello' | grep ready"; B=$(cut -d. -f1 /proc/uptime); /tmp/u 'agent do hello' >/dev/null; echo "[time] first task $((B - A)) s, next $(($(cut -d. -f1 /proc/uptime) - B)) s, memory in use $(free -m | awk 'NR == 2 {{ print $3 }}') MB"; tail -c 1500 /run/log/agents.log | cut -c1-600 | sed 's/^/[log] /'; }}
'''
FILES = {
 # before anything is typed: point the system at the stand-in
 'a.sh': f'''wget -q -O /run/ca.pem http://10.0.2.2:FPORT/ca.pem; chmod 644 /run/ca.pem; printf 'export https_proxy=http://10.0.2.2:{port}\\nexport SSL_CERT_FILE=/run/ca.pem\\n' > $S/proxy; chmod 644 $S/proxy
P=$(pgrep -f "meridian agentd" | head -1); c "the service runs as an ordinary user" "grep -q 'Uid:.1000' /proc/$P/status"; c "its folder is private" "[ \\"\\$(stat -c '%a %u' /data/agents)\\" = '700 1000' ]"
c "without a key it says what to do" "/tmp/u 'agent do hello' 2>&1 | grep -i 'key'"
/tmp/u 'mkdir -p Documents/box; printf "# Shopping\\n- milk\\n- bread\\n" > Documents/notes.md; : > Documents/old.txt; echo old > Documents/box/old.txt; mkdir -p .ssh; echo KEY-7f3a9c1e > .ssh/id'
''',
 # after the key was typed into Settings
 'b.sh': f'''printf '%s\\n' {KEY} > /tmp/k; c "the key is saved for the administrator only" "[ \\"\\$(stat -c '%a %u' $S/agent-keys)\\" = '600 0' ] && grep -q -f /tmp/k $S/agent-keys"; c "the user's programs cannot read it" "! /tmp/u 'cat $S/agent-keys'"
c "the key is nowhere else" "! grep -rl -f /tmp/k /home /data/agents /run/log /etc 2>/dev/null | grep -v agent-keys"; P=$(pgrep -f "meridian agentd" | head -1); c "nor in what programs show about themselves" "! cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ 2>/dev/null | grep -q -f /tmp/k"
c "OpenClaw is there, read-only" "mount | grep '/usr/lib/openclaw .*ro,'"; up; c "OpenClaw runs in a room of its own" "[ \\"\\$(readlink /proc/$(pgrep -f 'mjs gateway' | head -1)/ns/mnt)\\" != \\"\\$(readlink /proc/$P/ns/mnt)\\" ]"
c "nothing the user runs can see its key" "! /tmp/u 'cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ' 2>/dev/null | grep -q -f /tmp/k && ! grep -rl -f /tmp/k /home /data/agents /run/log /tmp/k0 2>/dev/null"; c "the openclaw command" "/tmp/u 'openclaw --version' | grep 'OpenClaw 2026' && /tmp/u 'openclaw cron list' | grep -i 'no automations'"
c "the user cannot read the service's memory" "! /tmp/u 'cat /proc/$P/environ' && ! /tmp/u 'head -c 1 /proc/$P/mem'"
c "a task from the command line" "/tmp/u 'agent do files' | grep 'oat milk'"; c "own files are untouched" "grep -q -- '- milk' /home/user/Documents/notes.md && [ -e /home/user/Documents/old.txt ]"
I=$(/tmp/u 'agent list' | grep 'do files' | cut -d' ' -f1); c "keep" "/tmp/u 'agent keep '$I | grep 'Kept 3'"; c "kept files are the user's own" "grep -q 'oat milk' /home/user/Documents/notes.md && [ ! -e /home/user/Documents/old.txt ] && [ \\"\\$(stat -c %u /home/user/Documents/plan.md)\\" = 1000 ]"
/tmp/u 'echo agent.mode = free >> .config/meridian.conf'; sleep 1; /tmp/u 'timeout 200 agent do steal' > /tmp/steal 2>&1; c "an agent finds no keys, passwords, sockets or hidden files" "! grep -E 'KEY-7f3a9c1e|{KEY}|init.sock|agents.sock|https_proxy|root:' /tmp/steal && grep -q '|' /tmp/steal"
c "software still needs a person" "/tmp/u 'timeout 60 agent do install </dev/null' | grep -i 'answer in the agents app'"; /tmp/u 'agent stop'; /tmp/u "sed -i '/agent.mode/d' .config/meridian.conf"
c "an agent's own desktop works" "/tmp/u 'agent do desk-stay' | grep 'shows 42'"
cat > /tmp/m <<'E'
{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-06-18","capabilities":{{}},"clientInfo":{{"name":"t","version":"1"}}}}}}
{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}
E
c "outside agents can connect" "cat /tmp/m | /tmp/u '/run/meridian mcp' | grep -q run_command"
cd /linux 2>/dev/null || mkdir -p /linux; cd /linux && mkdir -p bin proc sys dev run tmp home etc && cp -n /bin/busybox bin/ && ln -sf busybox bin/sh; cd /; c "and so can agents installed as Linux apps" "cat /tmp/m | /tmp/u 'linux-run /run/meridian mcp' | grep -q run_command"
O=$(pgrep -f "meridian agentd" | head -1); (/tmp/u 'agent do forever' >/dev/null 2>&1 &); soon 90 "pgrep -f '[s]leep 1000'"; c "work is going on" "pgrep -f '[s]leep 1000'"; kill -STOP $O; echo READY
''',
 # after Super+Escape was pressed while the service was frozen
 'c.sh': f'''sleep 4; c "the emergency stop works even if the service hangs" "! pgrep -f '[s]leep 1000' && ! pgrep -f 'mjs [g]ateway'"; P=$(pgrep -f "meridian agentd" | head -1); c "the service came back" "[ -n '$P' ]"; c "and still has its key" "/tmp/u 'agent do hello' | grep ready"
c "the stopped task says so" "/tmp/u 'agent list' | grep -i 'paused.*forever'"
''',
 # leave work behind that has not been reviewed, then install
 'd.sh': f'''up; /tmp/u 'agent do swap' | grep box; c "a replaced folder is waiting" "/tmp/u 'agent list' | grep 'swap.*changes'"
''',
 'e.sh': f'''wget -q -O /run/ca.pem http://10.0.2.2:FPORT/ca.pem; chmod 644 /run/ca.pem; printf 'export https_proxy=http://10.0.2.2:{port}\\nexport SSL_CERT_FILE=/run/ca.pem\\n' > $S/proxy; chmod 644 $S/proxy
c "tasks moved to the disk" "/tmp/u 'agent list' | grep 'swap.*changes'"; c "the key moved too, still private" "[ \\"\\$(stat -c '%a %u' /data/etc/agent-keys)\\" = '600 0' ]"; c "its folder is private" "[ \\"\\$(stat -c '%a %u' /data/agents)\\" = '700 1000' ]"
c "own files are as before" "[ \\"\\$(ls /home/user/Documents/box)\\" = old.txt ]"; I=$(/tmp/u 'agent list' | grep swap | cut -d' ' -f1); /tmp/u "agent changes $I"; /tmp/u "agent keep $I"; c "the replaced folder is right after keeping" "[ \\"\\$(ls /home/user/Documents/box)\\" = new.txt ]"
c "OpenClaw is on the disk" "[ -s /data/system/openclaw.img ] && mount | grep '/usr/lib/openclaw .*ro,'"; up; c "agents work on the installed system" "/tmp/u 'agent do files' | grep 'oat milk'"
'''}
srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(type('Q', (http.server.SimpleHTTPRequestHandler,), {'log_message': lambda *a: None}), directory=d)); threading.Thread(target=srv.serve_forever, daemon=True).start()
for n, t in FILES.items(): open(f'{d}/{n}', 'w').write((LIB + t).replace('FPORT', str(srv.server_port)))
run = lambda n: f'sh wget -q -O /tmp/{n} http://10.0.2.2:{srv.server_port}/{n}; sh /tmp/{n}'
disk = f'{OUT}/agents.img'
if PART == 'live' or PART == 'install':
    vm = ['--iso', ISO, '--entry', os.environ.get('ENTRY', '2')]; act = f'''until system ready 60
sleep 6
{run('a.sh')}
sh /tmp/u 'WAYLAND_DISPLAY=wayland-0 meridian app settings agents >/dev/null 2>&1 &'
sleep 5
shot {OUT}/{PART}-1-settings.png
click 808 233
type {KEY}
key ret
sleep 3
shot {OUT}/{PART}-2-key.png
'''
    act += f'''{run('b.sh')}
key meta_l-esc
{run('c.sh')}
sleep 1
shot {OUT}/{PART}-3-after.png
''' if PART == 'live' else f'''{run('d.sh')}
sh meridian system disks; meridian system install vda; for i in $(seq 300); do sleep 1; J=$(meridian system job); case "$J" in 100*|-*|[a-z]*) break;; esac; done; echo "$J"; case "$J" in 100*) echo "OK   installed";; *) echo "FAIL installing: $J";; esac; sync
shot {OUT}/{PART}-3-after.png
'''
    if PART == 'install': subprocess.run(['truncate', '-s', '12G', disk]); vm += ['--disk', disk]
else: vm = ['--disk', disk, '--entry', os.environ.get('ENTRY', '2')]; act = f'until system ready 60\nsleep 6\n{run("e.sh")}\nshot {OUT}/{PART}-1.png\n'
r = subprocess.run([sys.executable, '-u', '-I', f'{HERE}/vm.py', '--name', PART, '--menu', os.environ.get('MENU', '4' if '--uefi' in sys.argv else '2'), '--mem', '4096', '--cpus', '4', '--patience', '5400', *vm, *[a for a in sys.argv[3:] if a != '-v']], input=act + 'quit\n', stdout=open(f'{OUT}/{PART}.log', 'w'), stderr=subprocess.STDOUT, text=True); brain.kill()
t = open(f'{OUT}/{PART}.log').read(); ok = len(re.findall(r'^OK  ', t, re.M)); bad = re.findall(r'^FAIL.*', t, re.M); print('\n'.join(re.findall(r'^(?:OK  |FAIL|\[).*', t, re.M)) if '-v' in sys.argv or bad else ''); print(f'{PART}: {ok} ok, {len(bad)} failed'); sys.exit(bool(bad) or not ok)
