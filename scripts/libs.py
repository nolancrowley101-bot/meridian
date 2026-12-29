"""Copies a program out of an Alpine tree together with every shared library it needs: libs.py TREE PROGRAM FOLDER"""
import os, shutil, subprocess, sys
tree, prog, out = sys.argv[1:]
def find(n):
    for d in ('lib', 'usr/lib'):
        p = os.path.join(tree, d, n)
        if os.path.exists(p): return p
        # a link can point to a full path inside the tree
        if os.path.islink(p): return os.path.join(tree, os.readlink(p).lstrip('/'))
    sys.exit(f'{n} is not in {tree}')
todo, seen = [os.path.join(tree, prog)], set()
while todo:
    p = todo.pop()
    for l in subprocess.run(['readelf', '-d', p], capture_output=True, text=True, check=True).stdout.splitlines():
        if '(NEEDED)' in l:
            n = l.split('[')[1].split(']')[0]
            # musl's library and its loader are one file
            n = 'ld-musl-x86_64.so.1' if n.startswith('libc.musl') else n
            if n not in seen: seen.add(n); todo.append(find(n))
for n in seen: shutil.copy(find(n), os.path.join(out, n)); os.chmod(os.path.join(out, n), 0o755)
shutil.copy(os.path.join(tree, prog), out); os.chmod(os.path.join(out, os.path.basename(prog)), 0o755)
print(f'  {os.path.basename(prog)} with {len(seen)} libraries')
