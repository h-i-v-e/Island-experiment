#!/usr/bin/env python3
"""Check binding metadata, dependencies and native library hashes."""
import hashlib
import json
import re
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
errors, guids = [], {}
for package in sorted((ROOT / 'packages').iterdir()):
    if not package.is_dir(): continue
    manifest = json.loads((package / 'package.json').read_text())
    if manifest['name'] != package.name: errors.append(f'{package}: name mismatch')
    for path in sorted(package.rglob('*')):
        if any(part.endswith('~') for part in path.parts) or path.name.startswith('.'): continue
        if path.suffix == '.meta':
            match = re.search(r'^guid: ([a-f0-9]{32})$', path.read_text(), re.M)
            if not match: errors.append(f'{path}: missing/invalid GUID'); continue
            guid = match[1]
            if guid in guids: errors.append(f'{path}: duplicate GUID with {guids[guid]}')
            guids[guid] = str(path)
        elif not path.with_name(path.name + '.meta').exists(): errors.append(f'{path}: missing metadata')
# The shared assembly must compile without a Unity project or rendering packages.
bindings = ROOT / 'packages/com.motu.bindings'
assembly = json.loads((bindings / 'Runtime/Motu.Bindings.asmdef').read_text())
if assembly.get('references') or json.loads((bindings / 'package.json').read_text()).get('dependencies'):
    errors.append('Motu.Bindings must have no project or package dependencies')
plugins = bindings / 'Runtime/Plugins/macOS'
for filename, manifest in [('libmotu.dylib', 'native-artifact.json'),
                           ('libmotu_building.dylib', 'libmotu_building.dylib.manifest.json')]:
    data = json.loads((plugins / manifest).read_text())
    binary = plugins / filename
    if data.get('library', filename) != filename or not binary.exists() or hashlib.sha256(binary.read_bytes()).hexdigest() != data['sha256']:
        errors.append(f'{binary}: native artifact does not match its recorded hash')
for error in errors: print(error)
print(f'{len(guids)} GUIDs checked; {len(errors)} package errors')
raise SystemExit(bool(errors))
