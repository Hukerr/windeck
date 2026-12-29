"""Collect a private Windows UCRT64 video-only runtime in a new directory.

Usage: python stage.py UCRT64_ROOT UXPLAY_EXE NEW_DIRECTORY
The digest printed at the end binds WinDeck to these exact receiver files.
"""
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

root, program, out = (Path(s).resolve() for s in sys.argv[1:])
plugins = out / 'plugins'
plugins.mkdir(parents=True, exist_ok=False)
shutil.copyfile(program, out / 'uxplay.exe')
(out / 'empty.conf').write_bytes(b'')
for plugin in ('app', 'coreelements', 'jpeg', 'openh264', 'videoconvertscale',
               'videoparsersbad', 'typefindfunctions'):
    shutil.copy(root / 'lib/gstreamer-1.0' / f'libgst{plugin}.dll', plugins)

system = Path(os.environ['SystemRoot']) / 'System32'
queue = [out / 'uxplay.exe', *plugins.glob('*.dll')]
while queue:
    image = subprocess.check_output([root / 'bin/objdump.exe', '-p', queue.pop()], text=True, errors='replace')
    for dll in re.findall(r'DLL Name: ([^\r\n]+)', image):
        if (out / dll).exists() or dll.lower().startswith('api-ms-win-'):
            continue
        if (root / 'bin' / dll).is_file():
            shutil.copy(root / 'bin' / dll, out)
            queue.append(out / dll)
        elif not (system / dll).is_file():
            raise RuntimeError(f'Missing {dll}')

manifest = ''.join(f'{hashlib.sha256(file.read_bytes()).hexdigest()}  {file.relative_to(out).as_posix()}\n'
                   for file in sorted(out.rglob('*')) if file.is_file()).encode('ascii')
(out / 'files.sha256').write_bytes(manifest)
print(hashlib.sha256(manifest).hexdigest())
