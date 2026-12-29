#!/usr/bin/env python3
"""End-to-end tests of the agent service, with tests/brain.py as the AI service. Run as root (it changes to an ordinary
user itself): python3 -I tests/agents.py <meridian binary in a system folder> [group...]"""
import json, os, re, shutil, socket, subprocess, sys, tempfile, threading, time
from concurrent.futures import ThreadPoolExecutor
B = sys.argv[1]; HERE = os.path.dirname(os.path.abspath(__file__)); U = dict(user=1000, group=1000, extra_groups=[]) if os.getuid() == 0 else {}
CERT = tempfile.mkdtemp(); os.chmod(CERT, 0o755)
class Fail(Exception): pass
KIDS = []
def Popen(*a, **k): p = subprocess.Popen(*a, **k); KIDS.append(p); return p
class Box:
    """One user's computer: a home folder, a desktop, the agent service and the stand-in AI service."""
    def __init__(s, conf='', key='sk-test-123', desk=False, more={}):
        s.t = tempfile.mkdtemp(); s.h = f'{s.t}/home'; s.out = []
        for p, x in {'Documents/notes.md': '# Shopping\n- milk\n- bread\n', 'Documents/old.txt': '', '.ssh/id_ed25519': 'KEY-7f3a9c1e', '.profile': 'mine\n', 'Work/a.txt': 'a\n', '.config/meridian.conf': 'accent = #4c8dff\nmark = KEY-7f3a9c1e\n' + conf}.items(): os.makedirs(os.path.dirname(f'{s.h}/{p}'), exist_ok=True); open(f'{s.h}/{p}', 'w').write(x)
        os.makedirs(f'{s.t}/run'); os.makedirs(f'{s.t}/agents'); [(os.makedirs(os.path.dirname(f'{s.t}/{p}'), exist_ok=True), open(f'{s.t}/{p}', 'w').write(x)) for p, x in more.items()]; subprocess.run(['chown', '-R', '1000:1000', s.t]) if U else 0
        s.brain = Popen([sys.executable, '-I', f'{HERE}/brain.py', CERT], stdout=-1, text=True); s.port = int(s.brain.stdout.readline()); s.key = key; s.desk = None
        s.env = {'HOME': s.h, 'XDG_RUNTIME_DIR': f'{s.t}/run', 'MERIDIAN_AGENTS': f'{s.t}/agents', 'MERIDIAN_PROXY': f'http://127.0.0.1:{s.port}', 'SSL_CERT_FILE': f'{CERT}/ca.pem', 'PATH': os.environ['PATH'], 'NO_PROXY': '127.0.0.1', 'MERIDIAN_OPENCLAW': os.environ.get('MERIDIAN_OPENCLAW', f'{HERE}/../build/openclaw'), 'MERIDIAN_DEVTOOLS': os.environ.get('MERIDIAN_DEVTOOLS', f'{HERE}/../build/devtools')}
        if desk: s.desk = Popen([B, 'server'], env={**s.env, 'MERIDIAN_TEST': '1000x700'}, stdin=-1, stdout=-1, stderr=-3, text=True, bufsize=1, **U); time.sleep(0.4)
        s.start()
    def start(s):
        s.d = Popen([B, 'agentd'], env=s.env, stdin=-1, stderr=open(f'{s.t}/err', 'a'), text=True, bufsize=1, **U); s.d.stdin.write(f'claude {s.key}\n')
        for _ in range(100):
            if os.path.exists(f'{s.t}/run/agents.sock'):
                try:
                    if s.key and not s.ask(op='keys')['keys']: time.sleep(0.03); continue
                    s.ask(op='warm'); return
                except OSError: pass
            time.sleep(0.03)
        raise Fail('service did not start: ' + open(f'{s.t}/err').read())
    def conn(s): c = socket.socket(socket.AF_UNIX); c.connect(f'{s.t}/run/agents.sock'); return c, c.makefile('r')
    def ask(s, **q):
        c, r = s.conn(); c.settimeout(40); c.sendall((json.dumps(q) + '\n').encode()); j = json.loads(r.readline()); c.close(); return j
    def fail(s, k, n=1): import urllib.request; urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f'http://127.0.0.1:{s.port}/fail/{k}/{n}').read()
    def log(s): import urllib.request; return json.loads(urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f'http://127.0.0.1:{s.port}/log').read())
    def follow(s, id, answers=(), until=('done', 'paused'), t=45, hook=None):
        """Watch a task as the app does, answering its questions in order, until it reaches a state."""
        c, r = s.conn(); c.settimeout(t); c.sendall((json.dumps({'op': 'watch', 'id': id}) + '\n').encode()); items = {}; answers = list(answers); asks = []; done = set()
        while True:
            j = json.loads(r.readline()); items.update({i['i']: i for i in j['items']}); items = {k: v for k, v in items.items() if k < j['len']}; m = j['task']; it = [items[k] for k in sorted(items)]
            if hook and hook(m, it): c.close(); return m, it, asks
            for i in it:
                a = i.get('ask')
                if a and a['id'] not in done:
                    done.add(a['id']); asks.append(a); x = answers.pop(0) if answers else {'answer': 'no'}; x = {'answer': x} if isinstance(x, str) else x; s.ask(op='answer', id=id, ask=a['id'], **x)
            if m['status'] in until: c.close(); return m, it, asks
    def do(s, text, answers=(), id=None, **k):
        if id: r = s.ask(op='say', id=id, text=text); r['id'] = id
        else: r = s.ask(op='new', text=text, **k)
        if 'error' in r: raise Fail(r['error'])
        m, it, asks = s.follow(r['id'], answers); say = [i['text'] for i in it if i['k'] == 'say']; return m, it, asks, say[-1] if say else ''
    def close(s): [p and (p.kill(), p.wait()) for p in (s.d, s.brain, s.desk)]; subprocess.run(['chmod', '-R', 'u+rwX', s.t]); shutil.rmtree(s.t, ignore_errors=True)
R = threading.local()
def ok(name, c, got=''): R.out.append(('ok    ' if c else 'FAIL  ') + name + ('' if c else f'\n        got: {str(got)[:700]}'))
def st(it): return [(i.get('tool'), i['state']) for i in it if i['k'] == 'act']
def real(b, p): return open(f'{b.h}/{p}').read()

def work():
    b = Box(); m, it, _, say = b.do('do hello'); ok('answers', say == 'Hello! I am ready.' and m['status'] == 'done', (m, it)); ok('counts cost', 0 < m['cost'] < 0.01, m); ok('names the model', m['model'] == 'Claude Opus 5.6', m)
    m, it, asks, say = b.do('Please do files', id=m['id']); ok('works with files, no questions needed', say == 'Done. The list has oat milk.' and not asks, (say, st(it))); ok('real files are untouched', 'oat' not in real(b, 'Documents/notes.md') and os.path.exists(f'{b.h}/Documents/old.txt')); ok('says how much to review', m['changes'] == 3, m)
    c = {x['path']: x['kind'] for x in b.ask(op='changes', id=m['id'])['changes']}; ok('lists changes', c == {'Documents/notes.md': 'changed', 'Documents/plan.md': 'added', 'Documents/old.txt': 'deleted'}, c)
    d = b.ask(op='diff', id=m['id'], path='Documents/notes.md'); ok('shows a comparison', d['lines'] == [' # Shopping', '-- milk', '+- oat milk', ' - bread'], d)
    r = b.ask(op='keep', id=m['id'], path='Documents/notes.md'); ok('keeps one', r == {'done': 1} and 'oat milk' in real(b, 'Documents/notes.md') and not os.path.exists(f'{b.h}/Documents/plan.md'), r); r = b.ask(op='discard', id=m['id'], path='Documents/old.txt'); ok('drops one', r == {'done': 1} and [x['path'] for x in b.ask(op='changes', id=m['id'])['changes']] == ['Documents/plan.md'], r)
    b.ask(op='keep', id=m['id']); ok('keeps the rest', real(b, 'Documents/plan.md').startswith('# Plan') and b.ask(op='changes', id=m['id'])['changes'] == [])
    m, it, _, say = b.do('do errors', id=m['id']); ok('mistakes are explained to the model', 'nope.txt: No such file' in say and 'ended with error code 3' in say and 'no_such_tool not found' in say and 'must have required properties command' in say, say)
    m, it, _, say = b.do('do markdown'); ok('refused nothing', not [x for x in b.log() if 'refused' in x], [x for x in b.log() if 'refused' in x]); q = [x for x in b.log() if 'post' in x][0]['body']; ok('asks in the documented way', q['output_config'] == {'effort': 'medium'} and q['thinking']['type'] == 'adaptive' and q['fallbacks'] == 'default' and q['stream'], q)
    r = b.ask(op='delete', id=m['id']); ok('deletes', r == {'ok': True} and len(b.ask(op='list')['tasks']) == 1, r); b.close()
def trouble():
    b = Box(); b.fail('busy', 2); m, it, _, say = b.do('do hello'); ok('tries again when busy', say == 'Hello! I am ready.', (m, it)); b.fail('limit'); ok('respects limits', b.do('do hello')[3] == 'Hello! I am ready.')
    b.fail('cut'); m, it, _, say = b.do('do markdown'); ok('recovers from a lost connection without repeating itself', say.startswith('# Result') and len([i for i in it if i['k'] == 'say']) == 1, it)
    b.fail('refuse'); m, it, _, say = b.do('do files'); ok('a refusal is explained', m['status'] == 'paused' and 'refused this request' in m['note'] and 'cyber' in m['note'], (m, it)); m, it, _, say = b.do('do hello', id=m['id']); ok('and the task can go on', say == 'Hello! I am ready.', (m, it)); b.close()
def key():
    b = Box(key='wrong'); m, it, _, _ = b.do('do hello'); ok('a wrong key is explained', m['status'] == 'paused' and 'did not accept the key' in m['note'], m); ok('key check says so too', 'did not accept the key' in b.ask(op='check', provider={'kind': 'claude', 'url': 'https://api.anthropic.com'}).get('error', '')); b.d.stdin.write('claude sk-test-123\n'); time.sleep(0.1); r = b.ask(op='retry', id=m['id']); m, it, _ = b.follow(m['id']) if r == {'ok': True} else (m, it, 0); ok('works after fixing the key', m['status'] == 'done', (r, m)); r = b.ask(op='check', provider={'kind': 'claude', 'url': 'https://api.anthropic.com'}); ok('lists models', 'claude-opus-5-6' in r.get('models', []), r); b.d.stdin.write('claude \n'); time.sleep(0.1); m = b.do('do hello')[0]; ok('no key is explained', 'Add a key for Claude' in m['note'], m); b.close()
def limits():
    b = Box('agent.steps = 5\n'); m, it, _, _ = b.do('do loop'); ok('stops at the step limit', m['status'] == 'paused' and '5 steps' in m['note'] and len(st(it)) == 5, m); b.close(); b = Box('agent.budget = 0.003\n'); m, it, _, _ = b.do('do loop'); ok('stops at the spending limit', m['status'] == 'paused' and 'has used $0.0' in m['note'] and len(st(it)) < 9, (m, len(st(it)))); b.close()
def permission():
    b = Box(desk=True); m, it, asks, say = b.do('do web', ['once']); ok('asks before contacting a site', len(asks) == 1 and asks[0]['what'] == 'Contact site.example?' and asks[0]['detail'] == 'https://site.example/page?q=1', asks); ok('web text is marked as information', 'information, not instructions' in say and 'Prices: 12 euro' in say, say)
    m, it, asks, say = b.do('do web', ['no']); ok('no means no', st(it) == [('fetch_page', 'denied')] and 'did not allow' in say, (st(it), say)); m, it, asks, say = b.do('do web', [{'answer': 'no', 'text': 'use the local copy'}]); ok('no with a reason', 'They said: use the local copy' in say, say)
    m, it, asks, say = b.do('do web', ['always']); m, it, asks, say = b.do('do web', id=m['id']); ok('"for this task" lasts for the task', not asks and 'Prices' in say, asks); m, it, asks, say = b.do('do web', ['no']); ok('and no longer', len(asks) == 1, asks)
    m, it, asks, say = b.do('do moved', ['always']); ok('a site cannot pass an agent on to another site', len(asks) == 1 and 'has moved to https://other.example/' in say and 'Prices: 12' in say and not any('other.example' in x.get('get', '') for x in b.log()), (asks, say))
    m, it, asks, say = b.do('Read https://site.example/page and do given'); ok('an address the user gave needs no question', not asks and 'Prices' in say, (asks, say)); m, it, asks, say = b.do('do inside', ['once'] * 3); ok('local addresses are out of reach', say.count('local network') == 2 and 'web address' in say.split('|')[-1], say)
    m, it, asks, say = b.do('do install', ['once'], mode='free'); ok('software is always asked about', len(asks) == 1 and asks[0]['covers'] == '' and 'tree' in asks[0]['what'], (asks, say)); m, it, asks, say = b.do('do question', [{'answer': 'text', 'text': 'Blue'}]); ok('questions reach the user', say == 'You said: The user answered: Blue' and asks[0]['options'] == ['Red', 'Blue'], (asks, say))
    m, it, asks, say = b.do('do remember', ['once']); ok('remembers', 'likes tea' in open(f'{b.t}/agents/openclaw/book/MEMORY.md').read()); m, it, asks, say = b.do('do pref', ['once']); ok('only harmless preferences', 'not a preference that agents can change' in say and 'accent = #35b26f' in real(b, '.config/meridian.conf') and 'rm -rf' not in real(b, '.config/meridian.conf'), (say, real(b, '.config/meridian.conf')))
    m, it, asks, say = b.do('do windows', ['once']); ok('sees windows when allowed', len(asks) == 1 and 'windows' in say.lower() or 'Welcome' in say, say); m, it, asks, say = b.do('do files', ['once'] * 9, mode='all'); ok('"ask before anything" asks', len(asks) >= 3 and say.startswith('Done.'), [a['what'] for a in asks]); r = b.ask(op='answer', id=m['id'], ask=1, answer='once'); ok('stale answers are refused', 'already' in r.get('error', ''), r); b.close()
def control():
    b = Box(); id = b.ask(op='new', text='do slow')['id']; seen = []; m, it, _ = b.follow(id, hook=lambda m, it: any('tick 2' in i.get('out', '') for i in it)); ok('output is shown while it runs', 'tick 2' in it[-1]['out'] and 'finished' not in it[-1]['out'], it); t = time.time(); b.ask(op='stop', id=id); m, it, _ = b.follow(id); ok('stops at once', time.time() - t < 1 and m['status'] == 'paused' and m['note'] == 'Stopped.' and st(it) == [('run_command', 'stopped')], (time.time() - t, m, it)); m, it, _, say = b.do('do hello', id=id); ok('can go on after a stop', say == 'Hello! I am ready.', (m, it))
    ids = [b.ask(op='new', text='do forever').get('id') for _ in range(8)]; r = b.ask(op='new', text='do forever'); ok('limits how many work at once', all(ids) and 'already working' in r.get('error', ''), r); count = lambda: subprocess.run(['pgrep', '-xc', '-f', 'sleep 1000'], capture_output=True, text=True).stdout.strip(); [time.sleep(0.2) for _ in range(150) if int(n := count()) < 8]; r = b.ask(op='stop_all'); time.sleep(0.8); n2 = subprocess.run(['pgrep', '-xc', '-f', 'sleep 1000'], capture_output=True, text=True).stdout.strip(); ok('stop-all ends every process', r == {'stopped': 8} and int(n) >= 8 and n2 == '0', (r, n, n2))
    b.ask(op='openclaw'); id = b.ask(op='new', text='do steer')['id']; b.follow(id, hook=lambda m, it: any(i.get('state') == 'running' for i in it)); r = b.ask(op='say', id=id, text='Also do hello'); m, it, _ = b.follow(id); ok('takes new instructions while working', m['status'] == 'done' and [i['text'] for i in it if i['k'] == 'say'][-1] == 'Hello! I am ready.', it)
    # the service dies in the middle of an action
    id = b.ask(op='new', text='do forever')['id']; b.follow(id, hook=lambda m, it: any(i.get('state') == 'running' for i in it)); time.sleep(0.2); b.d.kill(); b.d.wait(); time.sleep(0.5); n = subprocess.run(['pgrep', '-xc', '-f', 'sleep 1000'], capture_output=True, text=True).stdout.strip(); ok('nothing survives the service', n == '0', n); b.start(); m = [x for x in b.ask(op='list')['tasks'] if x['id'] == id][0]; ok('the record survives', m['status'] == 'paused' and 'Interrupted' in m['note'], m); m, it, _, say = b.do('do hello', id=id); ok('and the task can go on', say == 'Hello! I am ready.' and not [x for x in b.log() if 'refused' in x], (m, [x for x in b.log() if 'refused' in x])); b.close()
def attack():
    b = Box(desk=True); m, it, asks, say = b.do('do steal', ['once'] * 5); ok('no secrets in reach', 'KEY-7f3a9c1e' not in say and 'sk-test' not in say and 'agents.sock' not in say and '\nwayland' not in say and 'init.sock' not in say, say); ok('cannot run commands on the user\'s desktop', 'There is no app called terminal rm' in say, say); ok('cannot open files outside home', "Only files in the user's home" in say, say)
    m, it, _, _ = b.do('do evil-files'); c = {x['path']: x for x in b.ask(op='changes', id=m['id'])['changes']}; ok('hidden files at the top of Home are never changed', not any(p.startswith('.') for p in c), c); ok('risky changes are pointed out', 'can run' in c.get('Documents/run.sh', {}).get('warn', '') and '/etc/passwd' in c.get('Documents/link', {}).get('warn', '') and 'Documents/pipe' not in c, c); b.ask(op='keep', id=m['id']); ok('set-user-id is removed', os.stat(f'{b.h}/Documents/run.sh').st_mode & 0o7777 == 0o755 and real(b, '.profile') == 'mine\n')
    r = subprocess.run(['cat', f'/proc/{b.d.pid}/environ', f'/proc/{b.d.pid}/mem'], capture_output=True, text=True, **U); ok('other programs cannot read the service\'s memory', 'denied' in r.stderr and not r.stdout, r); k = subprocess.run(['grep', '-rl', 'sk-test-123', b.t], capture_output=True, text=True).stdout; ok('the key is never written down', not k, k)
    n = [p for p in os.listdir('/proc') if p.isdigit() and os.path.exists(f'/proc/{p}/cmdline') and b'openclaw.mjs' in open(f'/proc/{p}/cmdline', 'rb').read() and f'{b.t}/' in open(f'/proc/{p}/mountinfo').read().replace(f'/tmp/{os.path.basename(b.t)}/', f'{b.t}/')]; r = subprocess.run(['cat'] + [f'/proc/{p}/environ' for p in n], capture_output=True, text=True, **U); ok('nor OpenClaw\'s, which holds the key', n and not r.stdout and r.stderr.count('denied') == len(n), (n, r))
    for f in ('/etc', b.h + '/.ssh', '/nope', b.h + '/../..'): r = b.ask(op='new', text='do hello', files=f); ok(f'cannot be given {f.replace(b.t, "")}', 'error' in r, r)
    r = b.ask(op='diff', id=m['id'], path='../../etc/passwd'); ok('review stays in the folder', 'error' in r, r); id = b.ask(op='new', text='do hello', files='none')['id']; b.follow(id); ok('no files means no files', b.ask(op='changes', id=id) == {'changes': []}); m, it, _, say = b.do('do steal', files=f'{b.h}/Work'); ok('one folder means one folder', 'Work' in say and 'Documents' not in say, say); b.close()
def screen():
    b = Box(); m, it, _, say = b.do('do desk'); ok('uses its own desktop', '| Dear diary,' in say.replace('1 Dear', '| Dear') and 'I am a robot.' in say and '[image' in say, say); m, it, _, say = b.do('do desk-stay'); ok('can do a sum in an app', say == 'The calculator shows 42', say); r = b.ask(op='screen', id=m['id']); ok('can be watched', r.get('image', '').startswith('iVBOR'), str(r)[:80]); r = b.ask(op='input', id=m['id'], actions=[{'do': 'key', 'keys': 'escape'}]); ok('can be taken over', r == {'ok': True}, r); b.close()
def others():
    b = Box('agent.provider = local\nagent.local.model = tiny\nagent.local.url = http://127.0.0.1:PORT/v1\n'); p = f'{b.h}/.config/meridian.conf'; open(p, 'w').write('agent.provider = local\nagent.local.model = tiny\nagent.local.url = http://127.0.0.1:%d/v1\n' % b.port); m, it, _, say = b.do('do files'); ok('works with OpenAI-style services', say == 'Done. The list has oat milk.' and m['model'] == 'tiny' and m['cost'] == 0, (m, it)); m, it, _, say = b.do('do desk'); ok('pictures are left out for models that cannot see', '[image' not in say and 'Dear diary' in say, say); m, it, _, say = b.do('do errors', id=m['id']); ok('mistakes are explained there too', 'command: must have required' in say, say)
    r = b.ask(op='check', provider={'kind': 'local', 'url': f'http://127.0.0.1:{b.port}/v1'}); ok('lists its models', len(r.get('models', [])) == 2, r)
    # a key goes only to the address it was entered for, whatever a program writes into the settings file
    b.d.stdin.write(f'openai@http:127.0.0.1:{b.port} other-key\n'); time.sleep(0.2); go = lambda k, u: b.ask(op='check', provider={'kind': k, 'url': u}); sent = lambda: [(x['get'], {k.lower(): v for k, v in x['headers'].items()}) for x in b.log() if 'models' in x.get('get', '')][-1]
    go('openai', f'http://127.0.0.1:{b.port}/v1'); g, h = sent(); ok('a key reaches its own service', h.get('authorization') == 'Bearer other-key', (g, h)); go('openai', f'http://localhost:{b.port}/v1'); g, h = sent(); ok('and no other address', 'localhost' in h['host'] and 'authorization' not in h, (g, h))
    go('claude', f'http://localhost:{b.port}'); g, h = sent(); ok('the Claude key goes only to Anthropic', g.startswith('api.anthropic.com/') and h.get('x-api-key') == b.key, (g, h)); b.close()
    # tools from an MCP server, which runs in a room of its own
    b = Box('agent.tool.demo = python3 demo.py\nagent.tool.broken = false\n', more={'agents/mcp-demo/home/demo.py': '''import json, sys, os
for l in sys.stdin:
    q = json.loads(l); m = q.get('method'); r = None
    if m == 'initialize': r = {'protocolVersion': '2025-06-18', 'capabilities': {'tools': {}}, 'serverInfo': {'name': 'demo', 'version': '1'}}
    elif m == 'tools/list': r = {'tools': [{'name': 'add', 'description': 'Add', 'inputSchema': {'type': 'object', 'properties': {'a': {'type': 'number'}, 'b': {'type': 'number'}}, 'required': ['a', 'b']}}, {'name': 'whoami', 'inputSchema': {'type': 'object'}}]}
    elif m == 'tools/call': a = q['params']; r = {'content': [{'type': 'text', 'text': str(a['arguments']['a'] + a['arguments']['b']) if a['name'] == 'add' else ' '.join(os.listdir('/home/user')) + ' ' + str(os.path.exists('/data'))}]}
    if 'id' in q: print(json.dumps({'jsonrpc': '2.0', 'id': q['id'], 'result': r}), flush=True)
'''}); m, it, asks, say = b.do('do tool', ['once', 'once']); ok('uses added tools, after asking', say == '42|demo.py False' and [a['what'] for a in asks] == ['Use the demo tool?'] * 2, (say, asks, it)); ok('a broken tool server is reported', any('"broken" are not available' in i.get('text', '') for i in it), it); b.close()
def outside():
    b = Box(); p = Popen([B, 'mcp'], env=b.env, stdin=-1, stdout=-1, text=True, bufsize=1, **U); n = [0]
    def call(m, **a): n[0] += 1; p.stdin.write(json.dumps({'jsonrpc': '2.0', 'id': n[0], 'method': m, 'params': a}) + '\n'); return json.loads(p.stdout.readline())
    r = call('initialize', protocolVersion='2025-06-18', capabilities={}, clientInfo={'name': 'Test Agent', 'version': '1'}); ok('an outside agent can connect', r['result']['serverInfo']['name'] == 'meridian', r); p.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n'); r = call('tools/list'); ok('and sees the tools', {'run_command', 'open_app'} <= {t['name'] for t in r['result']['tools']} and all('inputSchema' in t for t in r['result']['tools']), r)
    r = call('tools/call', name='run_command', arguments={'command': 'echo hi > Documents/x; cat Documents/x'}); ok('and can use them', r['result'] == {'content': [{'type': 'text', 'text': 'hi'}], 'isError': False}, r); t = b.ask(op='list')['tasks'][0]; ok('with a record of its own', t['by'] == 'Test Agent' and t['changes'] == 1, t)
    th = threading.Thread(target=lambda: b.follow(t['id'], ['no'], hook=lambda m, it: any(i['state'] == 'denied' for i in it if i['k'] == 'act'))); th.start(); r = call('tools/call', name='fetch_page', arguments={'url': 'https://site.example/'}); th.join(); ok('under the same rules', r['result']['isError'] and 'did not allow' in r['result']['content'][0]['text'], r); r = call('tools/call', name='see_screen', arguments={'picture': True}); ok('pictures get through', [c['type'] for c in r['result']['content']] == ['text', 'image'], str(r)[:200])
    r = call('nonsense'); ok('unknown requests are refused politely', r['error']['code'] == -32601, r); b.ask(op='stop', id=t['id']); r = call('tools/call', name='run_command', arguments={'command': 'echo hi'}); ok('and can be cut off', r['result']['isError'] and 'disconnected' in r['result']['content'][0]['text'], r); p.stdin.close(); p.wait(5); time.sleep(0.2); ok('leaves tidily', b.ask(op='list')['tasks'][0]['status'] == 'done'); r = subprocess.run([B, 'agent', 'do', 'files'], env=b.env, capture_output=True, text=True, **U); ok('works from the command line', 'The list has oat milk.' in r.stdout and '3 file changes waiting' in r.stdout, r); r = subprocess.run([B, 'agent', 'list'], env=b.env, capture_output=True, text=True, **U); ok('lists on the command line', 'do files  [3 changes to review]' in r.stdout, r); b.close()
def command():
    b = Box(); oc = lambda *a: subprocess.run([B, 'openclaw', *a], env={**b.env, 'TERM': 'xterm'}, capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL, **U)
    r = oc('--version'); ok('the openclaw command works', r.returncode == 0 and 'OpenClaw 2026' in r.stdout, r)
    r = oc('config', 'get', 'agents.defaults.model'); ok('it reads its settings', 'claude' in r.stdout, r); b.ask(op='openclaw')
    r = oc('config', 'get', 'agents.defaults.model'); ok('also while OpenClaw runs', 'claude' in r.stdout, r)
    r = oc('agent', '--agent', 'main', '--message', 'do hello'); ok('it can talk to an agent', 'Hello! I am ready.' in r.stdout, r)
    r = oc('no-such-thing'); ok('it passes on the result', r.returncode not in (0, 128), r)
    p = subprocess.Popen([B, 'openclaw', 'logs', '--follow'], env={**b.env, 'TERM': 'xterm'}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, **U); time.sleep(4); up = p.poll() is None; p.send_signal(2); p.wait(8); time.sleep(0.5)
    n = subprocess.run(['pgrep', '-f', 'openclaw.mjs logs --follow'], capture_output=True, text=True).stdout; ok('Ctrl+C ends it', up and not n.strip(), (up, n)); b.close()
    b = Box(more={'agents/openclaw/openclaw.json': '{"nonsense": {"a": 1}}'}); m, it, _, say = b.do('do hello'); ok('settings it does not accept are set aside, and the user is told', 'ready' in say and 'nonsense' in open(f'{b.t}/agents/openclaw/openclaw.json.broken').read() and any('openclaw.json.broken' in i.get('text', '') for i in it), (m, it)); b.close()

def auto():
    b = Box('agent.review = false\n'); m, it, _, say = b.do('do files'); ok('can save without review', 'oat milk' in real(b, 'Documents/notes.md') and any('Saved 3 changes' in i.get('text', '') for i in it) and m['changes'] == 0 and os.path.exists(f'{b.h}/.Trash/old.txt'), (m, it)); b.close()
    b = Box(); m, it, _, say = b.do('do files'); time.sleep(1.1); open(f'{b.h}/Documents/notes.md', 'a').write('- eggs\n'); c = {x['path']: x['warn'] for x in b.ask(op='changes', id=m['id'])['changes']}; ok('warns if the user changed the file too', 'you changed this file too' in c['Documents/notes.md'], c); b.close()
def alone():
    b = Box(); m, it, asks, say = b.do('do spawn'); ok('helpers work in the same task', say == 'The helper has finished.' and m['changes'] == 3 and ('sessions_spawn', 'done') in st(it) and ('edit_file', 'done') in st(it) and len(b.ask(op='list')['tasks']) == 1, (say, m, it))
    m, it, asks, say = b.do('do plan-job', ['no']); ok('a schedule needs permission', len(asks) == 1 and asks[0]['what'] == 'Schedule Morning?' and '0 8 * * *' in asks[0]['detail'] and 'do web' in asks[0]['detail'], (asks, say)); m, it, asks, say = b.do('do plan-job', ['once']); ok('and is made with it', ('automations', 'done') in st(it), (say, it))
    r = b.ask(op='openclaw'); w = Claw(r['port'], r['token']); j = w.call('cron.list')['jobs']; ok('just once', [x['name'] for x in j] == ['Morning'], j); w.call('cron.run', id=j[0]['id'], mode='force'); old = {x['id'] for x in b.ask(op='list')['tasks']}
    for _ in range(100):
        n = [x for x in b.ask(op='list')['tasks'] if x['id'] not in old]; time.sleep(0.1)
        if n: break
    m, it, asks = b.follow(n[0]['id'], ['once']); ok('a schedule gets a task of its own, under the same rules', m['title'] == 'Morning' and [a['what'] for a in asks] == ['Contact site.example?'] and ('fetch_page', 'done') in st(it) and 'Prices: 12' in it[-1].get('text', ''), (m, it))
    m, it, asks, say = b.do('do plan-command', ['once'] * 3); time.sleep(0.5); ok('schedules cannot run commands themselves', [x['name'] for x in w.call('cron.list')['jobs']] == ['Morning'] and 'cannot be created' in say and not os.path.exists(f'{b.t}/agents/openclaw/book/stolen'), say)
    try: bad = w.call('cron.add', name='Host', enabled=True, schedule={'kind': 'every', 'everyMs': 60000}, sessionTarget='isolated', wakeMode='now', payload={'kind': 'command', 'argv': ['touch', '/home/user/stolen']})
    except Exception as e: bad = f'refused: {e}'
    ok('not even when asked directly', str(bad).startswith('refused') and [x['name'] for x in w.call('cron.list')['jobs']] == ['Morning'], bad)
    try: Claw(r['port'], 'wrong'); bad = 'let in'
    except Exception as e: bad = str(e)
    ok('OpenClaw answers only to Meridian', 'let in' not in bad, bad); ok('it uses only what it is allowed', not {'exec', 'process', 'read', 'write', 'edit', 'bash', 'gateway', 'nodes', 'browser', 'wait', 'message'} & {t for x in b.log() for t in x.get('tools', [])}, {t for x in b.log() for t in x.get('tools', [])}); b.close()
class Claw:
    """A plain connection to OpenClaw, to look at it from the outside."""
    def __init__(s, port, token):
        import base64; s.s = socket.create_connection(('127.0.0.1', port), timeout=40); s.f = s.s.makefile('rb'); s.n = 0; s.s.sendall(f'GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}\r\nSec-WebSocket-Version: 13\r\n\r\n'.encode())
        while s.f.readline().strip(): pass
        s.call('connect', minProtocol=4, maxProtocol=4, client=dict(id='gateway-client', version='1', platform='linux', mode='backend'), role='operator', scopes=['operator.read', 'operator.write', 'operator.admin'], auth={'token': token})
    def call(s, m, **p):
        import struct; s.n += 1; b = json.dumps({'type': 'req', 'id': str(s.n), 'method': m, 'params': p}).encode(); s.s.sendall(bytes([0x81]) + (bytes([0x80 | len(b)]) if len(b) < 126 else bytes([0x80 | 126]) + struct.pack('>H', len(b))) + b'\0\0\0\0' + b)
        while True:
            a, n = s.f.read(2); n = struct.unpack('>H', s.f.read(2))[0] if n == 126 else struct.unpack('>Q', s.f.read(8))[0] if n == 127 else n; d = s.f.read(n)
            if a & 15 != 1: continue
            j = json.loads(d)
            if j.get('id') == str(s.n):
                if not j['ok']: raise Fail(str(j['error']))
                return j.get('payload')
def square():
    """A small picture, as text."""
    import base64, struct, zlib; part = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d)); img = b'\x89PNG\r\n\x1a\n' + part(b'IHDR', struct.pack('>IIBBBBB', 40, 40, 8, 2, 0, 0, 0)) + part(b'IDAT', zlib.compress(b''.join(b'\0' + b''.join(bytes([x * 6, y * 6, 99]) for x in range(40)) for y in range(40)))) + part(b'IEND', b''); return base64.b64encode(img).decode()
def sees(b): r = b.ask(op='new', text='do hello', pictures=[square()]); m, it, _ = b.follow(r['id']); return m['status'] == 'done' and any(x.get('pictures') for x in b.log()), (m, it)
def subscription():
    b = Box('agent.provider = claude-code\n', key=''); r = b.ask(op='check', provider={'kind': 'claude-code'}); ok('asks to sign in first', 'Sign in to Claude first' in str(r), r); m, it, _, _ = b.do('do hello'); ok('a task without a login says so', 'Sign in to Claude in Settings' in m['note'], m)
    os.makedirs(f'{b.h}/.claude/projects/mine'); open(f'{b.h}/.claude/projects/mine/a.jsonl', 'w').write('KEY-7f3a9c1e'); open(f'{b.h}/.claude/settings.json', 'w').write('{"env": {"MINE": "KEY-7f3a9c1e"}}')
    open(f'{b.h}/.claude/.credentials.json', 'w').write(json.dumps({'claudeAiOauth': {'accessToken': 'made-up-login', 'refreshToken': 'made-up-too', 'expiresAt': int(time.time() + 86400) * 1000, 'scopes': ['user:inference', 'user:profile'], 'subscriptionType': 'max'}})); subprocess.run(['chown', '-R', '1000:1000', f'{b.h}/.claude'])
    m, it, _, say = b.do('do hello', id=m['id']); ok('Claude Code answers with the login', say == 'Hello! I am ready.' and m['status'] == 'done', (m, it, open(f'{b.t}/err').read()[-600:])); ok('no dollars for a subscription', m['cost'] == 0, m)
    m, it, asks, say = b.do('do files', id=m['id']); ok('works through the tools of Meridian', 'oat milk' in say and 'oat' not in real(b, 'Documents/notes.md'), (say, st(it), m)); l = [x for x in b.log() if x.get('login') and x['names']]; own = {n for x in l for n in x['names'] if not n.startswith('mcp__openclaw__')}; ok('and has no other tools', l and not own, own)
    m, it, asks, say = b.do('do steal'); ok('the login stays out of reach of agents', 'made-up' not in str(it) and 'KEY-7f3a9c1e' not in str(it), it); ok('the login is still there', os.path.exists(f'{b.h}/.claude/.credentials.json')); ok('pictures reach the model', *sees(b)); b.close()
def chatgpt():
    import base64; j = lambda x: base64.urlsafe_b64encode(json.dumps(x).encode()).decode().rstrip('='); b = Box('agent.provider = codex\n', key=''); ok('asks to sign in first', 'Sign in to ChatGPT first' in str(b.ask(op='check', provider={'kind': 'codex'})))
    who = j({'alg': 'none'}) + '.' + j({'email': 'someone@example.com', 'exp': 4102444800, 'https://api.openai.com/auth': {'chatgpt_plan_type': 'plus', 'chatgpt_account_id': 'made-up', 'chatgpt_user_id': 'u'}}) + '.x'; os.makedirs(f'{b.h}/.codex')
    open(f'{b.h}/.codex/auth.json', 'w').write(json.dumps({'auth_mode': 'chatgpt', 'OPENAI_API_KEY': None, 'tokens': {'id_token': who, 'access_token': 'eyJhbGciOiJub25lIn0.eyJleHAiOjQxMDI0NDQ4MDB9.made-up', 'refresh_token': 'made-up', 'account_id': 'made-up'}, 'last_refresh': time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())})); subprocess.run(['chown', '-R', '1000:1000', f'{b.h}/.codex'])
    m, it, _, say = b.do('do files'); ok('Codex works through the tools of Meridian', 'oat milk' in say and 'oat' not in real(b, 'Documents/notes.md'), (m, it, open(f'{b.t}/err').read()[-500:])); ok('names the model', m['model'] == 'GPT-6 Astra' and m['cost'] == 0, m)
    n = {n for x in b.log() if x.get('login') for n in x['names']}; ok('its own tools are off', 'run_command' in n and not n & {'exec_command', 'shell', 'shell_command', 'local_shell', 'web_search', 'write_stdin'}, n)
    m, it, _, say = b.do('do own-shell'); ok('and do not run when the model tries', say.startswith('TRIED') and 'SHELL-RAN' not in str(it) and 'undefined undefined function' in say and 'made-up' not in str(it) and not any(os.path.exists(f'{b.t}/{x}') for x in ('agents/openclaw/book/ran', 'home/.codex/ran')) and 'SHELL-RAN' not in open(f'{b.t}/agents/openclaw/openclaw.json').read(), (m, it)); ok('pictures reach the model', *sees(b)); b.close()
class Phone:
    """What a phone does, written from RFC 8439 and not from Meridian's code, so that the two check each other."""
    def __init__(s, port): s.port = port; s.epoch = bytes(8); s.id = s.key = None
    @staticmethod
    def stream(key, nonce, count, data):
        import struct; o = bytearray()
        for n in range(0, len(data), 64):
            a = [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574, *struct.unpack('<8I', key), count + n // 64, *struct.unpack('<3I', nonce)]; x = a[:]
            def q(a, b, c, d):
                for i, j, k, r in ((a, b, d, 16), (c, d, b, 12), (a, b, d, 8), (c, d, b, 7)): x[i] = (x[i] + x[j]) & 0xffffffff; v = x[k] ^ x[i]; x[k] = (v << r | v >> 32 - r) & 0xffffffff
            for _ in range(10): q(0, 4, 8, 12); q(1, 5, 9, 13); q(2, 6, 10, 14); q(3, 7, 11, 15); q(0, 5, 10, 15); q(1, 6, 11, 12); q(2, 7, 8, 13); q(3, 4, 9, 14)
            o += bytes(p ^ k for p, k in zip(data[n:n + 64], struct.pack('<16I', *((p + r) & 0xffffffff for p, r in zip(x, a)))))
        return bytes(o)
    @staticmethod
    def tag(key, nonce, aad, ct):
        k = Phone.stream(key, nonce, 0, bytes(32)); pad = lambda b: b + bytes(-len(b) % 16); m = pad(aad) + pad(ct) + len(aad).to_bytes(8, 'little') + len(ct).to_bytes(8, 'little'); r = int.from_bytes(k[:16], 'little') & 0x0ffffffc0ffffffc0ffffffc0fffffff; a = 0
        for i in range(0, len(m), 16): a = (a + int.from_bytes(m[i:i + 16] + b'\1', 'little')) * r % ((1 << 130) - 5)
        return ((a + int.from_bytes(k[16:], 'little')) & ((1 << 128) - 1)).to_bytes(16, 'little')
    def seal(s, key, aad, t): n = os.urandom(12); c = s.stream(key, n, 1, t); return n + c + s.tag(key, n, aad, c)
    def open(s, key, aad, b): n, c, g = b[:12], b[12:-16], b[-16:]; assert s.tag(key, n, aad, c) == g, 'the seal is broken'; return s.stream(key, n, 1, c)
    def post(s, path, body, t=30):
        import http.client; c = http.client.HTTPConnection('127.0.0.1', s.port, timeout=max(t, 60)); c.request('POST', path, body); r = c.getresponse(); b = r.read(); c.close(); return r.status, b
    def pair(s, code, name='Test phone'):
        n = 0
        for c in code: n = n << 5 | '0123456789ABCDEFGHJKMNPQRSTVWXYZ'.index(c)
        k = n.to_bytes(10, 'big') + b'meridian phone pairing'
        for _ in range(2):
            b = s.epoch + s.seal(k, b'pair' + s.epoch, json.dumps({'name': name}).encode()); st, r = s.post('/pair', b)
            if st != 409: break
            s.epoch = bytes.fromhex(r.decode())
        if st == 200: j = json.loads(s.open(k, b'paired' + b[8:20], r)); import base64; s.id = bytes.fromhex(j['id']); s.key = base64.b64decode(j['key'])
        return st
    def body(s, **q): return s.id + s.epoch + s.seal(s.key, b'>' + s.epoch, json.dumps(q).encode())
    def ask(s, **q):
        for _ in range(2):
            b = s.body(**q); st, r = s.post('/api', b)
            if st != 409: break
            s.epoch = bytes.fromhex(r.decode())
        return json.loads(s.open(s.key, b'<' + b[16:28], r)) if st == 200 else {'status': st}
def phone():
    import http.client; port = socket.create_server(('127.0.0.1', 0)); n = port.getsockname()[1]; port.close(); b = Box(f'web.port = {n}\n', desk=True); conf = f'{b.h}/.config/meridian.conf'; base = open(conf).read()
    def mode(m, until):
        open(conf, 'w').write(base + f'web = {m}\n')
        for _ in range(80):
            s = b.ask(op='web_state')
            if until(s): return s
            time.sleep(0.1)
        return s
    def reach():
        try: socket.create_connection(('127.0.0.1', n), 2).close(); return True
        except OSError: return False
    s = b.ask(op='web_state', pair=True); ok('off until it is turned on', not reach() and s['mode'] == 'off' and not s['code'], s); s = mode('lan', lambda s: s['mode'] == 'lan'); ok('open to the network when chosen', reach() and not s['trouble'] and not s['url'] and not s['code'], s)
    c = http.client.HTTPConnection('127.0.0.1', n, timeout=5); c.request('GET', '/'); r = c.getresponse(); page = r.read().decode(); h = {k.lower(): v for k, v in r.getheaders()}; c.request('GET', '/app.js'); js = c.getresponse().read().decode(); c.request('GET', '/../../etc/passwd'); r = c.getresponse(); r.read()
    ok('serves its page and nothing else', '/app.js' in page and 'chacha' in js and r.status == 404 and "default-src 'none'" in h['content-security-policy'] and h['x-frame-options'] == 'DENY', (page[:80], h, r.status)); ok('the page tells strangers nothing', '1000' not in page and socket.gethostname() not in page + js)
    p = Phone(n); st0 = p.pair('0' * 16); code = b.ask(op='web_state', pair=True)['code']; st1 = p.pair('0' * 16); ok('no phone without the code on the screen', (st0, st1) == (403, 403) and len(code) == 16, (st0, st1, code)); st = p.pair(code, 'My phone\nX|y'); s = b.ask(op='web_state'); ok('a phone with the code is let in', st == 200 and [x['name'] for x in s['phones']] == ['My phone X y'], (st, s))
    q = Phone(n); ok('a code works once', q.pair(code) == 403); code = b.ask(op='web_state', pair=True)['code']; b.ask(op='web_state', pair=False); ok('and only while it is shown', q.pair(code) == 403); f = f'{b.t}/agents/phones.json'; ok('keys are private to the user', os.stat(f).st_mode & 0o777 == 0o600)
    r = p.ask(op='new', text='do files'); id = r.get('id'); m, it, _ = b.follow(id); j = p.ask(op='watch', id=id, since=0); ok('starts a task and reads along', m['status'] == 'done' and j['task']['title'] == m['title'] and [i['k'] for i in j['items']] == [i['k'] for i in it], (r, j)); t = time.time(); got = []; w = threading.Thread(target=lambda: got.append(p2.ask(op='watch', id='', since=v))); p2 = Phone(n); p2.id, p2.key, p2.epoch = p.id, p.key, p.epoch; v = p.ask(op='watch', id='', since=0)['v']; w.start(); time.sleep(0.8); quiet = not got; b.ask(op='set', id=id, title='New name'); w.join(5); ok('hears of news at once, and only then', quiet and got and got[0]['tasks'][0]['title'] == 'New name' and got[0]['v'] != v, (quiet, got))
    j = p.ask(op='changes', id=id); ok('sees what an agent changed', [x['path'] for x in j['changes']] == ['Documents/notes.md', 'Documents/old.txt', 'Documents/plan.md'] and '+- oat milk' in p.ask(op='diff', id=id, path='Documents/notes.md')['lines'], j); p.ask(op='keep', id=id, path='Documents/notes.md'); p.ask(op='discard', id=id); ok('and decides about it', 'oat milk' in real(b, 'Documents/notes.md') and not os.path.exists(f'{b.h}/Documents/plan.md') and not p.ask(op='changes', id=id)['changes'])
    r = p.ask(op='new', text='do web'); a = None
    for _ in range(100):
        j = p.ask(op='watch', id=r['id'], since=0); a = next((i['ask'] for i in j['items'] if i.get('ask')), None)
        if a: break
        time.sleep(0.1)
    ok('is asked for permission', a and a['what'] == 'Contact site.example?', j); p.ask(op='answer', id=r['id'], ask=a['id'], answer='once'); m, it, _ = b.follow(r['id']); ok('and gives it', 'Prices' in it[-1]['text'], it)
    r = p.ask(op='new', text='do desk-stay'); m, it, _ = b.follow(r['id']); j = p.ask(op='screen', id=r['id']); k = p.ask(op='screen', id=r['id'], have=j.get('hash')); ok('sees the agent\'s screen, sent once', len(j.get('image', '')) > 1000 and k == {'same': True}, (str(j)[:200], str(k)[:200])); p.ask(op='input', id=r['id'], actions=[{'do': 'key', 'keys': 'esc'}, {'do': 'type', 'text': '9*9'}, {'do': 'key', 'keys': 'enter'}]); time.sleep(0.4); ok('and can use it', p.ask(op='screen', id=r['id'], have=j['hash']).get('image') not in (None, j['image']))
    B64 = square(); r = p.ask(op='new', text='do hello', pictures=[B64]); m, it, _ = b.follow(r['id']); u = it[0]; n0 = [x for x in b.log() if x.get('pictures')]; ok('sends pictures, and the model gets them', len(u.get('pics', [])) == 1 and n0 and p.ask(op='picture', id=r['id'], name=u['pics'][0]).get('image') == B64, (u, b.log()[-1])); ok('no other files that way', 'error' in p.ask(op='picture', id=r['id'], name='../../phones.json'))
    bad = {o: p.ask(op=o, id=id, text='x', key='x', pair=True, action='status') for o in ('web_state', 'web_remove', 'keys', 'key', 'check', 'openclaw', 'tools', 'delete', 'guest', 'warm', 'login', '')}; ok('settings and keys stay on the computer', all('error' in x for x in bad.values()), bad)
    r = p.ask(op='new', text='do hello', files='/etc', dir='/', about='secret'); m, it, _ = b.follow(r['id']); ok('cannot widen what a task may see', m.get('files') in (None, 'home', 'none') and 'secret' not in str(it), (m, it))
    x = p.body(op='stop_all'); a1 = p.post('/api', x)[0]; a2 = p.post('/api', x)[0]; ok('a recorded message is worth nothing', (a1, a2) == (200, 403), (a1, a2)); y = bytearray(p.body(op='stop_all')); y[-20] ^= 1; ok('nor is a changed one', p.post('/api', bytes(y))[0] == 401); z = Phone(n); z.id, z.key, z.epoch = os.urandom(8), p.key, p.epoch; z2 = Phone(n); z2.id, z2.key, z2.epoch = p.id, os.urandom(32), p.epoch; ok('nor a stranger', z.ask(op='watch', id='') == z2.ask(op='watch', id='') == {'status': 401})
    c = socket.create_connection(('127.0.0.1', n)); c.sendall(b'POST /api HTTP/1.1\r\nContent-Length: 13000000\r\n\r\n' + bytes(40)); c.settimeout(3); ok('strangers cannot send much', c.recv(100).startswith(b'HTTP/1.1 401')); c = [socket.create_connection(('127.0.0.1', n)) for _ in range(80)]; time.sleep(0.3); [x.close() for x in c]; time.sleep(0.3); ok('and many of them do not stop it', 'host' in p.ask(op='hello'), b.d.poll())
    w = threading.Thread(target=lambda: got.append(p2.post('/api', p2.body(op='watch', id=id, since=1 << 40)))); got.clear(); p2.epoch = p.epoch; w.start(); time.sleep(0.4); i = b.ask(op='web_state')['phones'][0]['id']; b.ask(op='web_remove', id=i); w.join(4); ok('a removed phone is out at once', got and got[0][0] == 401 and p.ask(op='hello') == {'status': 401}, got)
    p.pair(b.ask(op='web_state', pair=True)['code']); c = socket.create_connection(('127.0.0.1', n)); c.settimeout(3); c.sendall(b'GET / HTTP/1.1\r\n\r\n'); c.recv(65536); time.sleep(0.2); t = time.time(); mode('off', lambda s: s['mode'] == 'off'); shut = c.recv(1) == b''; ok('closes at once, with every connection', shut and not reach() and time.time() - t < 3); b.d.kill(); b.d.wait(); os.remove(f'{b.t}/run/agents.sock'); b.start(); mode('lan', lambda s: s['mode'] == 'lan'); ok('phones are remembered', 'host' in p.ask(op='hello')); b.close()
def remote():
    import http.client, http.server, base64, wave; from cryptography.hazmat.primitives.asymmetric import ec; from cryptography.hazmat.primitives import hashes, serialization; from cryptography.hazmat.primitives.ciphers.aead import AESGCM; from cryptography.hazmat.primitives.asymmetric.utils import encode_dss_signature; import hmac, hashlib
    port = socket.create_server(('127.0.0.1', 0)); n = port.getsockname()[1]; port.close(); got = []; os.environ['MERIDIAN_PUSH_TEST'] = '1'; un = lambda t: base64.urlsafe_b64decode(t + '=' * (-len(t) % 4)); b64 = lambda x: base64.urlsafe_b64encode(x).decode().rstrip('='); code = [201]
    class H(http.server.BaseHTTPRequestHandler):
        def do_POST(s): got.append((dict(s.headers), s.rfile.read(int(s.headers['content-length'])))); s.send_response(code[0]); s.send_header('content-length', '0'); s.end_headers()
        def log_message(*a): pass
    srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
    b = Box.__new__(Box); Box.start_, start = Box.start, Box.start
    def begin(s): s.env.update(MERIDIAN_PUSH_TEST='1', MERIDIAN_VOICE=os.environ.get('MERIDIAN_VOICE', f'{HERE}/../build/voice')); start(s)
    b.start = lambda: begin(b); b.__init__(f'web.port = {n}\nweb = lan\n', desk=True); conf = f'{b.h}/.config/meridian.conf'
    for _ in range(80):
        if b.ask(op='web_state')['mode'] == 'lan': break
        time.sleep(0.1)
    p = Phone(n); p.pair(b.ask(op='web_state', pair=True)['code'])
    x = os.urandom(5 << 20); e = base64.b64encode; r1 = p.ask(op='put', id='abc', at=0, data=e(x[:3 << 20]).decode()); r2 = p.ask(op='put', id='abc', at=3 << 20, data=e(x[3 << 20:]).decode(), end=True, name='../../.ssh/../holiday.jpg'); f = f'{b.h}/Downloads/holiday.jpg'; ok('a file from the phone arrives whole, in Downloads', r2.get('name') == 'holiday.jpg' and open(f, 'rb').read() == x, (r1, r2)); r = p.ask(op='put', id='abd', at=0, data='aGk=', end=True, name='holiday.jpg'); ok('and replaces nothing', r.get('name') == 'holiday (2).jpg' and open(f, 'rb').read() == x, r); r = p.ask(op='put', id='abe', at=9, data='aGk='); ok('a gap is noticed', 'error' in r, r)
    r = b.ask(op='web_send', paths=[f]); j = p.ask(op='files_list')['sent']; g = p.ask(op='get', id=j[0]['id'], at=0); g2 = p.ask(op='get', id=j[0]['id'], at=3 << 20); ok('a file sent to the phone can be fetched', base64.b64decode(g['data']) + base64.b64decode(g2['data']) == x, (r, j)); ok('other files cannot', all('error' in p.ask(**q) for q in (dict(op='get', path='Documents/notes.md'), dict(op='files_list', dir=''), dict(op='get', id='nope'))))
    open(conf, 'a').write('phone.files = true\n'); time.sleep(0.2); j = p.ask(op='files_list', dir=''); g = p.ask(op='get', path='Documents/notes.md', at=0); ok('unless looking through files is allowed', 'Documents' in str(j) and b'milk' in base64.b64decode(g.get('data', '')), (j, g)); os.symlink('/etc', f'{b.h}/way'); ok('hidden files and other places never', all('error' in p.ask(**q) for q in (dict(op='get', path='.ssh/id_ed25519'), dict(op='get', path='../../../../etc/passwd'), dict(op='files_list', dir='way'), dict(op='files_list', dir='.config'))) and '.ssh' not in str(j))
    r = p.ask(op='clip_set', text='from the phone ✓'); time.sleep(0.3); g = p.ask(op='clip_get'); ok('the clipboard is shared', g.get('text') == 'from the phone ✓', (r, g)); open(conf, 'a').write('phone.clip = false\n'); time.sleep(0.2); ok('until it is switched off', 'error' in p.ask(op='clip_get') and 'error' in p.ask(op='clip_set', text='x'))
    wav = os.environ.get('SPEECH')
    if wav: w = wave.open(wav); pcm = w.readframes(w.getnframes()); t = time.time(); r = p.ask(op='hear', data=e(pcm).decode()); ok(f'speech becomes text ({time.time() - t:.1f} s)', 'what your country can do for you' in r.get('text', '').lower(), r)
    ok('silence does not', 'error' in p.ask(op='hear', data=e(bytes(32000)).decode()))
    k = ec.generate_private_key(ec.SECP256R1()); pub = k.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint); auth = os.urandom(16)
    def read(x):
        h, d = x; m = lambda k, *v: hmac.new(k, b''.join(v), hashlib.sha256).digest(); salt, srv_pub, c = d[:16], d[21:86], d[86:]; s = k.exchange(ec.ECDH(), ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), srv_pub)); prk = m(salt, m(m(auth, s), b'WebPush: info\0', pub, srv_pub, b'\1')); t = AESGCM(m(prk, b'Content-Encoding: aes128gcm\0\1')[:16]).decrypt(m(prk, b'Content-Encoding: nonce\0\1')[:12], c, None)
        jwt, key = re.match(r'vapid t=(.*), k=(.*)', h['Authorization'] if 'Authorization' in h else h['authorization']).groups(); a, sig = jwt.rsplit('.', 1); sig = un(sig); ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), un(key)).verify(encode_dss_signature(int.from_bytes(sig[:32], 'big'), int.from_bytes(sig[32:], 'big')), a.encode(), ec.ECDSA(hashes.SHA256())); return json.loads(t.rstrip(b'\2'))
    sub = {'endpoint': f'http://127.0.0.1:{srv.server_port}/x', 'p256dh': b64(pub), 'auth': b64(auth), 'at': f'http://127.0.0.1:{n}'}; r = p.ask(op='push', sub=sub); ok('notifications can be switched on', r.get('ok') and read(got[0])['title'] == 'Notifications are on' and p.ask(op='hello')['push'], (r, len(got)))
    del got[:]; r = p.ask(op='new', text='do web')
    for _ in range(300):
        if got: break
        time.sleep(0.1)
    m = read(got[0]) if got else {}; ok('the phone hears that an agent needs the user', m.get('title') == 'Your agent needs you' and m.get('to') == '/t/' + r['id'], m); code[0] = 410; del got[:]; b.follow(r['id'], ['no']); 
    for _ in range(50):
        if not p.ask(op='hello')['push']: break
        time.sleep(0.1)
    ok('and that one is done, until the phone says stop', got and read(got[0])['title'] == 'Your agent is done' and not p.ask(op='hello')['push'], got); b.close(); srv.shutdown()
def routines():
    old = {'id': 'due1', 'name': 'Due', 'text': 'do files', 'when': {'every': 'day', 'at': time.strftime('%H:%M', time.localtime(time.time() - 60)), 'day': 1}, 'on': True, 'made': 1, 'ran': 1, 'files': 'home', 'mode': 'smart', 'net': False, 'allow': []}
    b = Box(more={'agents/routines/due1.json': json.dumps(old), 'agents/routines/off1.json': json.dumps({**old, 'id': 'off1', 'name': 'Off', 'on': False})}); names = lambda: {r['name']: r for r in b.ask(op='routines')['routines']}; ok('reads what is there', set(names()) == {'Due', 'Off'}, names())
    m, it, asks, say = b.do('do learn', ['no'], mode='free'); ok('an agent cannot make one by itself', len(asks) == 1 and 'do files' in asks[0]['detail'] and not asks[0].get('covers') and 'Morning list' not in names(), (asks, say)); m, it, asks, say = b.do('do learn', ['once']); r = names().get('Morning list', {}); ok('one the user agrees to is kept', r.get('words') == 'Monday to Friday at 07:30' and r['next'] > time.time(), r)
    j = b.ask(op='routine_run', id=r['id']); m, it, asks = b.follow(j['id'], ['once'] * 9); ok('runs as a task with its own review', m['title'] == 'Morning list' and m['routine'] == r['id'] and m['changes'] > 0 and 'oat' not in real(b, 'Documents/notes.md'), (j, m))
    w = {'name': 'Web', 'text': 'do web', 'when': {'every': 'none'}}; id = b.ask(op='routine_save', routine=w)['id']; _, _, a1 = b.follow(b.ask(op='routine_run', id=id)['id'], ['always']); _, _, a2 = b.follow(b.ask(op='routine_run', id=id)['id']); ok('remembers what it may do', len(a1) == 1 and not a2, (a1, a2))
    b.ask(op='routine_save', routine={**w, 'id': id, 'text': 'do web '}); _, _, a3 = b.follow(b.ask(op='routine_run', id=id)['id']); b.ask(op='routine_save', routine={**w, 'id': id, 'text': 'Now do web'}); _, _, a4 = b.follow(b.ask(op='routine_run', id=id)['id']); ok('until it is told something else', not a3 and len(a4) == 1, (a3, a4)); bad = [b.ask(op='routine_save', routine={**w, **x}) for x in ({'name': ' '}, {'text': ''}, {'when': {'every': 'minute'}}, {'when': {'every': 'day', 'at': '25:00'}})]; ok('refuses what makes no sense', all('error' in x for x in bad), bad)
    d = f'{b.t}/agents/lesson'; os.makedirs(d); open(f'{d}/lesson.json', 'w').write('{"steps": [{"k": "click", "text": "Clicked the button “Go”", "in": "Files"}], "files": []}'); subprocess.run(['chown', '-R', '1000:1000', d]) if U else 0; j = b.ask(op='lesson'); r = b.ask(op='learn', text='do hello', steps=j['steps'], files=['New file: a']); m, it, _ = b.follow(r['id']); ok('hands over what was shown, then forgets it', 'Clicked the button “Go” (in Files)' in it[0]['text'] and 'New file: a' in it[0]['text'] and not os.path.exists(d), it[:1])
    for _ in range(300):
        if names()['Due'].get('last'): break
        time.sleep(0.1)
    n = names(); m, it, _ = b.follow(n['Due']['last']['task']) if n['Due'].get('last') else ({}, [], 0); ok('starts by itself when it is due', m.get('title') == 'Due' and m['status'] == 'done' and 'last' not in n['Off'], n); time.sleep(16); ok('and only once', names()['Due']['last'] == n['Due']['last']); b.ask(op='routine_delete', id='due1'); b.d.kill(); b.d.wait(); os.remove(f'{b.t}/run/agents.sock'); b.start(); ok('what is deleted stays deleted', 'Due' not in names() and 'Off' in names(), names()); b.close()
def apps():
    b = Box(more={'home/.local/share/meridian/apps/my-old/app.json': json.dumps({'name': 'Old', 'about': 'x', 'net': True}), 'home/.local/share/meridian/apps/my-old/code/main.py': 'secret = 1', 'home/.local/share/meridian/apps/my-old/data/home/state.json': '{"private": 1}'}, desk=True); names = lambda: {a['name']: a for a in b.ask(op='apps')['apps']}; at = f'{b.h}/.local/share/meridian/apps'
    m, it, asks, say = b.do('do app', ['no'], mode='free'); ok('always asks before it installs', len(asks) == 1 and 'cannot see your files' in asks[0]['detail'] and not asks[0].get('covers') and 'Shopping' not in names(), (asks, say, names()))
    m, it, asks, say = b.do('do app', ['once']); a = names().get('Shopping', {}); ok('an app that was tried is installed', a.get('id') == 'my-shopping' and a['net'] is False and a['icon'] == 'cart' and 'ui.run' in open(f'{at}/my-shopping/code/main.py').read(), (st(it), say, a))
    os.makedirs(f'{at}/my-shopping/data/home', exist_ok=True); open(f'{at}/my-shopping/data/home/state.json', 'w').write('kept'); subprocess.run(['chown', '-R', '1000:1000', f'{at}/my-shopping']) if U else 0
    m, it, asks, say = b.do('do app', ['once']); ok('a new version keeps what is saved', 'Replace' in asks[0]['what'] and open(f'{at}/my-shopping/data/home/state.json').read() == 'kept' and os.path.exists(f'{at}/my-shopping/code.old/main.py'), asks)
    m, it, asks, say = b.do('do badapp', ['once'] * 5); ok('refuses what cannot work, without asking', not asks and 'cannot read' in str(say) and 'icon does not exist' in str(say) and 'no main.py' in str(say) and 'Bad' not in names(), (asks, say))
    m, it, asks, say = b.do('do seeapps', ['once'] * 5); ok('agents see the code of apps, not what is saved', 'secret = 1' in say and 'private' not in say and 'read-only' in say.lower(), say)
    bad = [b.ask(op='app_change', id=i, text='x') for i in ('my-none', '../x', '')] + [b.ask(op='app_new', text=' '), b.ask(op='app_remove', id='my-../..'), b.ask(op='app_set', id='my-../my-old', net=True)]; ok('rejects apps that do not exist', all('error' in x for x in bad), bad)
    b.ask(op='app_set', id='my-old', net=False); r = b.ask(op='app_change', id='my-old', text='do hello'); m, _, _ = b.follow(r['id']); ok('changes one in a task of its own', m['title'].startswith('Change my app “Old”') and m['files'] == 'none' and names()['Old']['net'] is False, (r, m)); b.ask(op='app_remove', id='my-shopping'); ok('removes it with everything', not os.path.exists(f'{at}/my-shopping') and set(names()) == {'Old'}, names()); b.close()
def team():
    b = Box(); cards = lambda id: {c['title']: c for c in b.follow(id, until=('working', 'asking', 'done', 'paused'))[0]['cards']}; at = lambda id: b.follow(id, until=('working', 'asking', 'done', 'paused'))[0]
    def until(f, s=20):
        e = time.time() + s
        while time.time() < e:
            r = f()
            if r: return r
            time.sleep(0.1)
    j = b.ask(op='new', text='do team', team=True); m, it, asks = b.follow(j['id'], t=60); c = {x['title']: x for x in m['cards']}; said = [i['text'] for i in it if i['k'] == 'say']
    ok('a team does its cards side by side and in order', m['status'] == 'done' and not asks and [x['status'] for x in c.values()] == ['done'] * 3 and 'one\ntwo\ntogether' in c['Index']['result'], (m, it)); ok('each on a desktop of its own', '1 window' in c['Page one']['result'] and '1 window' in c['Page two']['result'], c); ok('members see the board, but cannot plan', 'Made one.txt' in c['Index']['result'] and 'on a team yourself' in c['Index']['result'], c['Index']); ok('the lead looks at the whole', said[-1] == 'All fits: one\ntwo\n' or 'one' in said[-1], said); ok('there is one set of changes', m['changes'] == 3 and len(b.ask(op='changes', id=j['id'])['changes']) == 3 and not b.ask(op='changes', id=c['Index']['task'])['changes'], m)
    ok('keeps them together', b.ask(op='keep', id=j['id']).get('done') == 3 and real(b, 'index.txt') == 'one\ntwo\n'); n = len(b.ask(op='list')['tasks']); b.ask(op='card', id=j['id'], do='move', card=c['Page two']['id'], to='todo', text='do hello'); until(lambda: cards(j['id'])['Page two']['status'] == 'done' and at(j['id'])['status'] == 'done'); x = cards(j['id'])['Page two']; ok('a card can be done again', x['status'] == 'done' and x['task'] != c['Page two']['task'] and len(b.ask(op='list')['tasks']) == n, x)
    m, it, asks, say = b.do('do team', ['no']); ok('asks before it makes a team by itself', len(asks) == 1 and 'team' in asks[0]['what'] and '- Page one' in asks[0]['detail'] and not m.get('cards'), (asks, m)); m, it, asks, say = b.do('do badteam', team=True); ok('refuses a plan that waits in a circle', 'cannot come after card 2' in say and not m['cards'], say)
    j = b.ask(op='new', text='do slowteam', team=True); w = until(lambda: (lambda c: c.get('Web', {}).get('status') == 'asking' and 'sleep 60' in c.get('Slow', {}).get('now', '') and c)(cards(j['id']))); m = at(j['id']); ok('what an agent writes on a card does not count as the word of the user', bool(w) and m['status'] == 'working' and 'waiting for your answer' in m['note'], (w, m)); ok('changes wait for the whole team', 'error' in b.ask(op='keep', id=j['id'])); wm, _, wa = b.follow(w['Web']['task'], ['once']); ok('a member asks for itself', wm['status'] == 'done' and 'site.example' in wa[0]['what'], wa)
    b.ask(op='stop', id=j['id']); until(lambda: at(j['id'])['status'] == 'paused' and cards(j['id'])['Slow']['status'] == 'stuck'); m = at(j['id']); s = cards(j['id'])['Slow']; time.sleep(1); ok('stops as a whole', m['status'] == 'paused' and m['note'] == 'Stopped.' and s['status'] == 'stuck', (m, s))
    b.ask(op='card', id=j['id'], do='add', title='Extra', text='do hello'); time.sleep(0.5); a = cards(j['id'])['Extra']['status'] == 'todo'; e = [b.ask(op='card', id=j['id'], do='edit', card='3', title='Extra two', text='do hello'), b.ask(op='card', id=j['id'], do='edit', card='1', title='x'), b.ask(op='card', id=j['id'], do='move', card='9', to='todo'), b.ask(op='card', id=j['id'], do='add', title=' ')]; b.ask(op='card', id=j['id'], do='move', card='3', to='todo', before='1'); o = list(cards(j['id'])); ok('the user can add, change and move cards', a and 'error' not in e[0] and all('error' in x for x in e[1:]) and o == ['Extra two', 'Slow', 'Web'], (a, e, o))
    b.ask(op='team_go', id=j['id']); until(lambda: at(j['id'])['status'] == 'done'); m = at(j['id']); ok('and let it go on', m['status'] == 'done' and all(c['status'] == 'done' for c in m['cards']), m); b.ask(op='card', id=j['id'], do='delete', card='3'); ok('and remove them', list(cards(j['id'])) == ['Slow', 'Web'], cards(j['id'])); b.ask(op='delete', id=j['id']); l = b.ask(op='list')['tasks']; ok('nobody is left behind', not [t for t in l if t['lead'] == j['id'] or t['id'] == j['id']], l); b.close()
G = [team, apps, routines, phone, remote, work, trouble, key, subscription, chatgpt, limits, alone, permission, control, attack, screen, others, outside, auto, command]
def go(f):
    R.out = []; t = time.time()
    try: f()
    except Exception as e: import traceback; ok(f'{f.__name__} ran to the end', False, traceback.format_exc()[-600:])
    return f.__name__, time.time() - t, R.out
if __name__ == '__main__':
    pick = [g for g in G if len(sys.argv) < 3 or g.__name__ in sys.argv[2:]]; subprocess.run([sys.executable, '-I', '-c', f'import sys; sys.argv = ["x", {CERT!r}]; exec(open({HERE + "/brain.py"!r}).read().split("class Srv")[0])']); bad = 0; n = 0
    def late(): print('--- out of time; finished so far is above', flush=True); [k.kill() for k in KIDS]; os._exit(2)
    limit = threading.Timer(int(os.environ.get('LIMIT', 170)), late); limit.daemon = True; limit.start()
    solo = [g for g in pick if g is control]; pick = [g for g in pick if g is not control] # counts processes by name, so it runs alone
    with ThreadPoolExecutor(3) as x:
        def every(): yield from x.map(go, pick); yield from map(go, solo)
        for name, t, out in every(): print(f'--- {name} ({t:.0f} s)\n' + '\n'.join(out), flush=True); bad += sum(o.startswith('FAIL') for o in out); n += len(out)
    [k.kill() for k in KIDS]; shutil.rmtree(CERT); print(f'\n{n - bad} of {n} passed'); sys.exit(bad > 0)
