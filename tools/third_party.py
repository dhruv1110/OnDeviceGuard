#!/usr/bin/env python3
"""Export auditable Cargo provenance and upstream notices, including build/dev dependencies."""
import json, pathlib, shutil, subprocess, hashlib
root=pathlib.Path(__file__).resolve().parents[1]
output=root/'artifacts/compliance';output.mkdir(parents=True,exist_ok=True)
metadata=json.loads(subprocess.check_output([str(root/'tools/cargo.sh'),'metadata','--locked','--all-features','--format-version','1'],cwd=root))
packages=[]
notices=output/'licenses';notices.mkdir(exist_ok=True)
for p in sorted(metadata['packages'],key=lambda x:(x['name'],x['version'])):
    if not p['source']:continue
    texts=[];folder=pathlib.Path(p['manifest_path']).parent
    for f in folder.iterdir():
        if f.is_file() and f.name.upper().startswith(('LICENSE','COPYING','NOTICE','UNLICENSE')):
            dest=notices/(p['name']+'-'+p['version']);dest.mkdir(exist_ok=True)
            shutil.copy(f,dest/f.name);texts.append(str((dest/f.name).relative_to(output)))
    if not texts and p['license']=='MPL-2.0' and p['name'].startswith('uniffi'):
        dest=notices/(p['name']+'-'+p['version']);dest.mkdir(exist_ok=True)
        shutil.copy(root/'third_party/licenses/MPL-2.0.txt',dest/'MPL-2.0.txt');texts.append(str((dest/'MPL-2.0.txt').relative_to(output)))
    packages.append(dict(name=p['name'],version=p['version'],declaredLicense=p['license'],repository=p['repository'],source=p['source'],licenseTexts=texts,sourceArchive=f"https://crates.io/api/v1/crates/{p['name']}/{p['version']}/download"))
report=dict(schemaVersion=1,scope='Cargo resolution including development/build dependencies; excludes Maven/Flutter transitive closure; not a complete mobile runtime SBOM',cargoLockSha256=hashlib.sha256((root/'Cargo.lock').read_bytes()).hexdigest(),packages=packages,missingLicenseTexts=[p['name'] for p in packages if not p['licenseTexts']])
(output/'cargo-inventory.json').write_text(json.dumps(report,indent=2)+'\n')
print(f"Exported {len(packages)} packages; {len(report['missingLicenseTexts'])} need license-text review. Maven/Flutter review remains separate.")
