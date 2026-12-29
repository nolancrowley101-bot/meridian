"""Meridian's kit for small apps. An app is one function that describes what is in the window. It runs after everything the
user does, and what it describes is what they see. See the guide (the app_guide tool) for all parts."""
import sys, os, json, time, select as _select, base64, hashlib, threading, traceback

# what an app prints goes to its log, not into the conversation with its window
_out = os.fdopen(os.dup(1), 'wb'); os.dup2(2, 1)
STATE = os.path.join(os.path.expanduser('~'), 'state.json')
_root = _stack = None; _ev = {}; _seen = {}; _vals = {}; _base = {}; _rev = {}; _keys = False; _due = {}; _imgs = set(); _jobs = {}; _wake = os.pipe(); _stores = []; _now = 0.0; _wh = [0, 0]; _pass = 0


def _send(d): _out.write(json.dumps(d, ensure_ascii=False, default=str).encode('utf-8', 'replace') + b'\n'); _out.flush()
def _put(t, **k): n = {'t': t, **{a: b for a, b in k.items() if b is not None and b is not False}}; _stack[-1].append(n); return n
def _id(key, label): i = str(label if key is None else key); n = _seen[i] = _seen.get(i, 0) + 1; return i if n == 1 else f'{i}#{n}'
def _is(what, id): return _ev.get('ev') == what and _ev.get('id') == id
def _keep(id, given):
    """What a field holds: what the user put in, unless the app has given it something else since."""
    if id not in _vals or (_base.get(id) != given and _vals[id] != given): _vals[id] = given; _rev[id] = _rev.get(id, 0) + 1
    _base[id] = given; return _vals[id]


class _Box:
    def __init__(self, kind, **k): self.n = _put(kind, c=[], **k)
    def __enter__(self): _stack.append(self.n['c']); return self
    def __exit__(self, *a): _stack.pop()


def row(gap=8): return _Box('row', gap=gap)
def col(weight=1): return _Box('col', weight=weight)
def card(title=None): return _Box('card', s=title and str(title))
def heading(s): _put('text', s=str(s), size=20, bold=True)
def text(s, size=14, bold=False, dim=False, color=None, align=None, mono=False): _put('text', s=str(s), size=size, bold=bold, color=color or ('dim' if dim else None), align=align, mono=mono)
def space(h=12): _put('space', h=h)
def divider(): _put('line')
def progress(value, label=None): _put('progress', v=max(0.0, min(1.0, float(value))), s=label)

def button(label, primary=False, danger=False, icon=None, key=None): i = _id(key, label); _put('button', id=i, s=str(label), primary=primary, danger=danger, icon=icon); return _is('click', i)
def field(label, value='', hint=None, secret=False, key=None): i = _id(key, label); v = _keep(i, str(value)); _put('field', id=i, s=str(label), v=v, r=_rev[i], hint=hint, secret=secret); return v
def area(label, value='', rows=5, hint=None, key=None): i = _id(key, label); v = _keep(i, str(value)); _put('area', id=i, s=str(label), v=v, r=_rev[i], rows=rows, hint=hint); return v
def entered(key): """Whether Enter was pressed in this field just now."""; return _is('enter', str(key))
def put(key, value): """Put something else into a field, switch or choice."""; k = str(key); _vals[k] = value; _rev[k] = _rev.get(k, 0) + 1
def check(label, value=False, key=None): i = _id(key, label); v = bool(_keep(i, bool(value))); _put('check', id=i, s=str(label), v=v); return v
def toggle(label, value=False, key=None): i = _id(key, label); v = bool(_keep(i, bool(value))); _put('toggle', id=i, s=str(label), v=v); return v
def slider(label, value=0, lo=0, hi=100, step=1, key=None):
    i = _id(key, label); v = _keep(i, value); _put('slider', id=i, s=str(label), v=v, lo=lo, hi=hi, step=step); return int(v) if isinstance(step, int) and isinstance(lo, int) else v
def _choice(t, label, options, value, key):
    o = [str(x) for x in options]; i = _id(key, label); v = str(_keep(i, str(options[0] if value is None and o else value))); n = o.index(v) if v in o else 0; _put(t, id=i, s=str(label), o=o, v=n); return options[n] if o else None
def select(label, options, value=None, key=None): return _choice('select', label, options, value, key)
def tabs(options, value=None, key='tabs'): return _choice('tabs', key, options, value, key)
def table(rows, header=None, key='table'): """Returns the number of the row that was clicked, or None."""; i = _id(key, key); _put('table', id=i, h=header and [str(x) for x in header], rows=[[('' if x is None else str(x)) for x in r] for r in rows]); return _ev['v'] if _is('row', i) else None
def chart(values, labels=None, kind='line', height=180):
    """values: a list of numbers, or {'name': [numbers]} for several lines or groups of bars. kind: line, bar or pie."""
    d = values if isinstance(values, dict) else {'': values}; _put('chart', k=kind, h=height, d=[[str(a), [float(x or 0) for x in b]] for a, b in d.items()], l=labels and [str(x) for x in labels])
def image(source, height=None):
    """A PNG: a file next to the app's code or in its own folder, or bytes."""
    b = source
    if not isinstance(b, (bytes, bytearray)):
        p = str(source); q = os.path.join(sys.path[0], p); b = open(q if os.path.exists(q) else p, 'rb').read()
    h = hashlib.sha1(b).hexdigest()
    if h not in _imgs: _imgs.add(h); _send({'img': h, 'b': base64.b64encode(b).decode()})
    _put('image', i=h, h=height)

class Canvas:
    """A place to draw and to play on. Colors are names (text, dim, accent, danger, good, warn, card, line, bg) or '#rrggbb'."""
    def __init__(s, w, h, key, background):
        i = _id(key, key); s.w, s.h = w, h; s._d = _put('canvas', id=i, w=w, h=h, bg=background, d=[])['d']; at = lambda e: (_ev['x'], _ev['y']) if _is(e, i) else None
        s.click = at('down'); s.drag = at('drag'); s.release = at('up')
    def rect(s, x, y, w, h, color='accent', radius=0): s._d.append(['r', x, y, w, h, color, radius])
    def frame(s, x, y, w, h, color='line', radius=0, width=1): s._d.append(['f', x, y, w, h, color, radius, width])
    def circle(s, x, y, r, color='accent'): s._d.append(['c', x, y, r, color])
    def line(s, x1, y1, x2, y2, color='text', width=2): s._d.append(['l', x1, y1, x2, y2, color, width])
    def lines(s, points, color='accent', width=2): s._d.append(['p', [c for p in points for c in p[:2]], color, width])
    def shape(s, points, color='accent'): s._d.append(['s', [c for p in points for c in p[:2]], color])
    def text(s, x, y, string, size=14, color='text', align='left', bold=False): s._d.append(['t', x, y, str(string), size, color, align, bold])
def canvas(w=400, h=300, key='canvas', background='card'): return Canvas(w, h, key, background)
def key():
    """The key that was pressed just now: 'left', 'space', 'enter', 'a', 'ctrl+z' and so on, or None."""
    global _keys; _keys = True; return _ev.get('k') if _ev.get('ev') == 'key' else None

def every(seconds, key=None):
    """True once each time this much time has passed. Keeps the app going by itself."""
    k = _id(key, f'every {seconds}'); d = _due.get(k)
    if d is None or d[1] != seconds or d[2] < _pass - 2: _due[k] = [_now + seconds, seconds, _pass]; return False
    d[2] = _pass
    if _ev.get('ev') == 'tick' and d[0] <= _now: d[0] = max(d[0] + seconds, _now); return True
    return False
class File:
    def __init__(s, name, data): s.name, s.data = name, data
    @property
    def text(s): return s.data.decode('utf-8-sig', 'replace')
def open_file(label='Open…', types=(), primary=False, key=None):
    """A button that lets the user pick a file for the app. Returns a File with name, data and text, once, or None."""
    i = _id(key, label); _put('button', id=i, s=str(label), primary=primary, icon='folder', pick=[str(t).lstrip('.').lower() for t in types] or ['*']); return File(_ev['name'], base64.b64decode(_ev['b'])) if _is('file', i) else None
def save_file(label, name, data, primary=False, key=None):
    """A button that saves something where the user wants it. data: text, bytes, or a function that returns one of them."""
    i = _id(key, label); _put('button', id=i, s=str(label), primary=primary, icon='save')
    if _is('click', i): d = data() if callable(data) else data; _send({'save': str(name), 'b': base64.b64encode(d.encode() if isinstance(d, str) else bytes(d)).decode()}); return True
    return False
def notify(title, text=''): _send({'notify': [str(title), str(text)]})
def copy(s): _send({'copy': str(s)})
def link(label, url): i = _id(None, label); _put('button', id=i, s=str(label), icon='external', url=str(url))
def size(): """Width and height of the window's inside."""; return tuple(_wh)

class _Store(dict): pass
def store(default):
    """The app's memory: a dict that is saved by itself after everything the user does, and is there again next time."""
    s = _Store(json.loads(json.dumps(default)))
    try: s.update(json.load(open(STATE)))
    except FileNotFoundError: pass
    except ValueError: os.replace(STATE, STATE + '.broken')
    _stores[:] = [s, json.dumps(s)]; return s
def _save():
    if not _stores: return
    t = json.dumps(_stores[0], default=str)
    if t != _stores[1]:
        with open(STATE + '.new', 'w') as f: f.write(t)
        os.replace(STATE + '.new', STATE); _stores[1] = t

def background(f, key, every=None):
    """Run f() without holding up the window. Returns what it returned last, or None while it runs for the first time.
    With every, it runs again after that many seconds. Raises what f raised."""
    j = _jobs.setdefault(str(key), {'v': None, 'e': None, 'at': None, 'on': False})
    def go():
        try: v = f(); j['v'], j['e'] = v, None
        except Exception as e: j['e'] = e
        j['at'] = time.monotonic(); j['on'] = False; os.write(_wake[1], b'.')
    if not j['on'] and (j['at'] is None or (every and time.monotonic() - j['at'] >= every)): j['on'] = True; threading.Thread(target=go, daemon=True).start()
    if every: _due[f'bg {key}'] = [(j['at'] or _now) + every, every, _pass]
    if j['e'] is not None and j['v'] is None and not j['on']: raise j['e']
    return j['v']
def refresh(key): """Let background work run again now."""; _jobs.get(str(key), {}).update(at=None)
def fetch(url, every=None, headers=None):
    """The text of a web page or address, fetched in the background: None until it is there. Needs the internet permission."""
    import urllib.request
    def go(): return urllib.request.urlopen(urllib.request.Request(url, headers={'User-Agent': 'MeridianApp/1.0', **(headers or {})}), timeout=20).read().decode('utf-8', 'replace')
    return background(go, url, every)


def run(view):
    """Show the app. Call this last."""
    def once(ev):
        global _root, _stack, _ev, _seen, _keys, _now, _pass
        _pass += 1; _root = []; _stack = [_root]; _ev = ev; _seen = {}; _keys = False; _now = time.monotonic(); view(); return _root
    fd = 0; os.set_blocking(fd, False); buf = b''; n = 0; bad = False
    while True:
        now = time.monotonic(); due = [d[0] for d in _due.values() if d[2] == _pass]; wait = max(0.0, min(due) - now) if due and not bad else None
        r = _select.select([fd, _wake[0]], [], [], wait)[0]; evs = []
        if _wake[0] in r: os.read(_wake[0], 4096); evs.append({'ev': 'done'})
        if fd in r:
            b = os.read(fd, 1 << 20)
            if not b: return
            buf += b; *lines, buf = buf.split(b'\n'); evs += [json.loads(l) for l in lines if l.strip()]
        if not r: evs = [{'ev': 'tick'}]
        if not evs: continue
        try:
            for e in evs:
                n = max(n, e.get('n', 0))
                if e.get('ev') == 'change': _vals[e['id']] = e['v']
                if 'wh' in e: _wh[:] = e['wh']
                once(e)
            t = once({}); bad = False; _save(); _send({'n': n, 'c': t, 'keys': _keys})
        except Exception as e:
            # only what concerns the app: the kit's own lines help nobody
            bad = True; x = traceback.TracebackException.from_exception(e); own = [f for f in x.stack if f.filename != __file__]
            if own: x.stack = traceback.StackSummary.from_list(own)
            _send({'n': n, 'err': ''.join(l for l in ''.join(x.format()).splitlines(True) if set(l.strip()) - set('~^') or not l.strip())})
