#!/usr/bin/env python3
"""Cheap source invariants; complements execution tests rather than replacing them."""
import hashlib, pathlib, subprocess, sys
root=pathlib.Path(__file__).resolve().parents[1]
def require(condition,message):
    if not condition:raise SystemExit(message)
tracked=subprocess.check_output(['git','ls-files','-z'],cwd=root).decode().split('\0')
require(not any('.local' in pathlib.PurePosixPath(name).parts for name in tracked),'Private local files must not be tracked.')
fixture=root/'fixtures/contract-v1.json'
require(hashlib.sha256(fixture.read_bytes()).hexdigest()==(root/'fixtures/contract-v1.sha256').read_text().split()[0],'Locked corpus hash changed; review and version the corpus.')
require(fixture.read_bytes()==(root/'packages/ondevice_guard/example/assets/contract-v1.json').read_bytes(),'Flutter fixture copy drifted.')
require(fixture.read_bytes()==(root/'crates/engine/tests/data/contract-v1.json').read_bytes(),'Packaged Rust fixture drifted.')
require((root/'generated/PrivacyInfo.xcprivacy').read_bytes()==(root/'packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/PrivacyInfo.xcprivacy').read_bytes(),'Apple privacy manifest copies drifted.')
for name in ['LICENSE-MIT','LICENSE-APACHE']:
    require((root/name).read_bytes()==(root/'crates/engine'/name).read_bytes(),'Packaged Rust license drifted: '+name)
require('getPlatformVersion' not in ''.join(p.read_text() for p in (root/'packages/ondevice_guard/lib').rglob('*.dart')),'Template API remains.')
bindings=(root/'generated/io/github/dhruv1110/ondeviceguard/ondevice_guard.kt').read_text()
require('Native.register(' in bindings,'JNA direct-mapping assumption changed: repeat first-use FFI type safety review.')
for name in ['ios/ondevice_guard/Sources/ondevice_guard/OnDeviceGuard.g.swift','ios/ondevice_guard/Frameworks/OnDeviceGuardFFI.xcframework/Info.plist']:
    if '--artifacts' in sys.argv:require((root/'packages/ondevice_guard'/name).exists(),'Missing Flutter native artifact: '+name)
if '--artifacts' in sys.argv:
    for relative in ['generated/ThirdPartyNotices.txt','packages/ondevice_guard/THIRD_PARTY_NOTICES.txt','packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/ThirdPartyNotices.txt']:
        require((root/relative).read_bytes()==(root/'artifacts/compliance/THIRD_PARTY_NOTICES.txt').read_bytes(),'Packaged notices drifted: '+relative)
    def tree_hashes(folder):
        return {str(p.relative_to(folder)): hashlib.sha256(p.read_bytes()).hexdigest() for p in folder.rglob('*') if p.is_file()}
    require(tree_hashes(root/'artifacts/apple/OnDeviceGuardFFI.xcframework')==tree_hashes(root/'packages/ondevice_guard/ios/ondevice_guard/Frameworks/OnDeviceGuardFFI.xcframework'),'Packaged XCFramework drifted or contains stale files.')
    require((root/'generated/OnDeviceGuard.swift').read_bytes()==(root/'packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/OnDeviceGuard.g.swift').read_bytes(),'Generated Swift packaging drifted.')
    require((root/'generated/io/github/dhruv1110/ondeviceguard/ondevice_guard.kt').read_bytes()==(root/'native/android/guard/src/main/kotlin/ondevice_guard.kt').read_bytes(),'Generated Kotlin packaging drifted.')
print('Source invariants passed.')
