#!/usr/bin/env python3
"""Assemble local, inspectable prebuilt SDK distributions. Never uploads anything."""
import hashlib, json, pathlib, shutil, subprocess, zipfile
root=pathlib.Path(__file__).resolve().parents[1]
version='0.1.0-beta.1'
subprocess.run(['python3',str(root/'tools/check_sources.py'),'--artifacts'],check=True)
output=root/'artifacts/distribution';output.mkdir(parents=True,exist_ok=True)
spm=output/'spm/OnDeviceGuard'
if spm.exists():shutil.rmtree(spm)
for name in ['Package.swift','README.md','LICENSE-MIT','LICENSE-APACHE']:
    target=spm/name;target.parent.mkdir(parents=True,exist_ok=True);shutil.copy(root/name,target)
for name in ['generated','native/apple/Tests','fixtures']:
    shutil.copytree(root/name,spm/name,dirs_exist_ok=True)
for name in ['docs/COVERAGE.md','docs/THIRD_PARTY.md']:
    target=spm/name;target.parent.mkdir(parents=True,exist_ok=True);shutil.copy(root/name,target)
shutil.copytree(root/'artifacts/apple/OnDeviceGuardFFI.xcframework',spm/'artifacts/apple/OnDeviceGuardFFI.xcframework',dirs_exist_ok=True)
compliance=root/'artifacts/compliance'
if not (compliance/'cargo-inventory.json').exists():raise SystemExit('Run tools/third_party.py first.')
shutil.copytree(compliance,spm/'ThirdParty',dirs_exist_ok=True)
files=[]
def archive(folder,name):
    path=output/name
    with zipfile.ZipFile(path,'w',zipfile.ZIP_DEFLATED,compresslevel=9) as z:
        for f in sorted(folder.rglob('*')):
            if f.is_file():z.write(f,f.relative_to(folder))
    files.append(dict(name=name,bytes=path.stat().st_size,sha256=hashlib.sha256(path.read_bytes()).hexdigest()))
archive(spm,f'OnDeviceGuard-SPM-{version}.zip')
maven=root/'native/android/build/maven'
if not maven.exists():raise SystemExit('Stage the Maven publication before assembling distributions.')
archive(maven,f'OnDeviceGuard-Maven-{version}.zip')
source_fingerprint=hashlib.sha256()
for f in sorted([root/'Cargo.lock',root/'Cargo.toml',*list((root/'crates').rglob('*.rs')),*list((root/'crates').rglob('Cargo.toml'))]):
    source_fingerprint.update(str(f.relative_to(root)).encode());source_fingerprint.update(f.read_bytes())
manifest=dict(schemaVersion=1,version=version,status='local-unpublished',coreSourceFingerprint=source_fingerprint.hexdigest(),artifacts=files,limitations=['Not a production qualification','Physical-device/16 KB execution and minimum-OS gates remain separate','Maven/Flutter license review and registry ownership are required before publication'])
(output/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
print(json.dumps(manifest,indent=2))
