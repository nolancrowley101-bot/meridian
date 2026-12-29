"""The AI tools of a version as npm publishes them: where they are, their checksums, and one name for all of it (--id). Reads
devtools/package-lock.json. Meridian's updater downloads them from there itself; they are not Meridian's to pass on."""
import base64, hashlib, json, os, sys, urllib.request
here = os.path.dirname(os.path.abspath(__file__)); lock = json.load(open(os.path.join(here, '../devtools/package-lock.json')))['packages']
WANT = ['@anthropic-ai/claude-code', '@anthropic-ai/claude-code-linux-x64-musl', '@openai/codex', '@openai/codex-linux-x64']
tools = []
for n in WANT:
    p = lock['node_modules/' + n]; alg, sum = p['integrity'].split('-', 1); assert alg == 'sha512'; assert p['resolved'].startswith('https://registry.npmjs.org/')
    tools.append({'path': n, 'url': p['resolved'], 'sha512': sum})
if '--id' in sys.argv: print(hashlib.sha256('\n'.join(t['sha512'] for t in tools).encode()).hexdigest()[:16]); sys.exit()
for t in tools:
    with urllib.request.urlopen(urllib.request.Request(t['url'], headers={'Range': 'bytes=0-0'})) as r: t['size'] = int((r.headers.get('Content-Range') or '/0').split('/')[1])
codex = '@openai/codex-linux-x64/vendor/x86_64-unknown-linux-musl/bin/codex'
print(json.dumps({'ai': tools, 'links': {'claude': '@anthropic-ai/claude-code-linux-x64-musl/claude', 'codex': codex}}))
