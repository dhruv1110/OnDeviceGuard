# SDK qualification

Source tests and runtime qualification answer different questions. No phone is needed to
contribute code, run source CI, or exercise the SDK on an emulator. A simulator/emulator
result does not establish physical-device behavior or real-world detection accuracy.

## Hosted checks

Pushes to `main` (when non-documentation paths change), pull requests modifying CI/release
tooling, and manual runs of **SDK validation** execute the full parallel hosted qualification
lanes:

- `compliance`: pinned Linux UniFFI generation, JVM consumer tests, cross-ecosystem license
  inventory (`third_party.py --write-manifest`), OSV and RustSec advisory audits.
- `apple`: Apple-only `macos-26` build, Swift consumer tests, core privacy probe, iOS
  simulator integration corpus, and standalone iOS host privacy observation.
- `android-build`: Linux NDK Android builds, Maven staging, single candidate release APK
  built from the staged Central bundle, ABI/16 KB alignment checks, and bridge unit tests.
- `android-runtime`: verifies the attested candidate APK, boots the official Android API 36
  16 KB x86_64 emulator, and runs the release example redaction smoke + UID-scoped network
  observation in one firewalled pass.
- `core-sanitizers`: AddressSanitizer and ThreadSanitizer core contracts, including an
  instrumented standard library and deliberate-fault positive controls.
- `assemble`: verifies cross-platform artifacts, runs outside-Git `flutter pub publish --dry-run`,
  packages `ondevice-guard-core.crate`, and exports `sdk-local-distributions` and
  `sdk-native-qualification`.

The diagnostic compiler is `nightly-2026-12-04`; SDK production stays on Rust 1.100.1.
Flutter stays at 3.44.6 with a reviewed tool-only backport of
[Flutter's simulator log-readiness fix](https://github.com/flutter/flutter/pull/193142).
The preparation helper verifies the base revision and patch/source hashes, applies only
inside a repository-owned `.tools/` SDK clone, and rebuilds its CLI snapshot. See
[backport provenance](https://github.com/dhruv1110/OnDeviceGuard/tree/main/tools/patches).
Sanitized executables are never included in SDK distributions. The controls intentionally
contain a bug in an isolated generated test program so a missing diagnostic runtime cannot
produce a false passing qualification.

Apple production uses `strip -D` to normalize static-archive metadata and sorts the
XCFramework's library descriptors before attestation. This prevents timestamps and Xcode's
descriptor ordering from changing the checksum between builds on the same producer stack.

Cargo builds the selected test executables without running them. The diagnostic runner
executes those binaries directly and requires nonempty, unfiltered test results, so a
configured Cargo target runner cannot silently skip the contracts.

The public release verifier requires both source jobs (`core` and `flutter-source`)
and all six qualification jobs above for the exact candidate commit. Release CD
pins these eight results to one workflow attempt. Public verification also
resolves the source tag to that commit and downloads
the public Swift binary asset to verify its size and SHA-256. A maintainer-provided success
flag cannot replace these remote observations. Missing resources, skipped jobs and unavailable
verification keep publication blocked.

## Local diagnostic and simulator checks

```sh
python3 tools/sanitizers.py --kind address --install
python3 tools/sanitizers.py --kind thread
python3 tools/prepare_flutter_qualification.py --sdk .tools/flutter
python3 tools/ios_integration.py --flutter "$PWD/.tools/flutter/bin/flutter"
```

The sanitizer command isolates compilation under `.tools/sanitizer-target`; it does not
change the default Rust toolchain. The iOS command creates its own simulator from an
available runtime, runs the shared synthetic corpus and deletes only that simulator in
cleanup. It verifies the producer attestation and Flutter's copied XCFramework before and
after execution, and records hashes of the integration test and fixture. These checks do
not qualify minimum OS support or an entire integrating host app.

## Android runtime checks

Use an explicitly selected test emulator running the official 16 KB image. Confirm the
kernel, rather than relying on the image name:

```sh
adb -s emulator-5584 shell getconf PAGE_SIZE  # must print 16384
python3 tools/android_runtime.py --device emulator-5584
```

The default APK and candidate manifest come from the producer recipe. `--apk`,
`--candidate-manifest` and `--adb` accept explicit paths when testing extracted producer
artifacts. The check requires a matching source commit and native engine digest, exercises
the release example with synthetic data, and requires both the redaction result and
completed handle cleanup. Fresh accessibility captures and the original process identity
must survive through completion. App-PID logs are inspected for synthetic markers even
when that process exits; targeted crash diagnostics contain only signal numbers, exception
types and native module/PC locations. Raw logs remain private. Missing log inspection or
process continuity fails the check. It records `deviceClass`, actual page size, ABI and
artifact hashes. No full-host network assurance is inferred from this smoke test.

A physical test device is used only when explicitly selected with `--allow-physical`.
Connect one when ready for hardware qualification, not during ordinary development. The
command installs/runs the synthetic example on that selected device; do not select a device
whose existing example-app data must be preserved.

## Evidence and promotion

Local diagnostic logs and qualification receipts stay in ignored `.local/`. Candidate
artifacts and distribution manifests stay under ignored `artifacts/`. Keep internal plans,
private datasets and adoption evidence out of public source and CI artifact uploads.

`tools/prepare_release.py --online` prepares local inputs and records unresolved checks;
`--verify-publication` fails until every applicable publication gate is verified. Neither
command uploads. Review and commit the prepared Swift checksum before promotion.

For a signed Maven candidate, pass `--pgp-public-key /path/to/public-key.asc` to
`tools/assemble_distribution.py --online`. The assembler forwards that public key
to the release verifier and preserves the cryptographic result in the four-SDK
distribution manifest. Private signing keys are never inputs to the assembler.

Account authority and OpenPGP signing retain their own evidence gates. CD explicitly
selects the hosted profile for beta and stable versions and requires simulator/emulator
and candidate-specific test-host privacy receipts, without inventing physical evidence.
The standalone verifier's default physical profile remains strict. Physical iOS/Android
execution and each integrating host's egress/log review remain separate qualification.
Representative annotated data and independent pilots are also separate evaluation work.
See [CD setup, hosted privacy scope and recovery](RELEASING.md). Do not infer physical or
general host assurance from a corpus, sanitizer, emulator, alignment audit or source CI.

References: [Android 16 KB testing](https://developer.android.com/guide/practices/page-sizes#test),
[Rust sanitizer support](https://doc.rust-lang.org/unstable-book/compiler-flags/sanitizer.html),
[pub.dev automated publishing](https://dart.dev/tools/pub/automated-publishing).

## Workflow and distribution parity

The source lane checks the SDK version slots and locked catalog revisions.
The workflow benchmark checks the compiled public inventory against Flutter.
The staging gate also verifies the Maven group, name and version, generated
binding and shared Kotlin files against the sources JAR. These supplement
the existing native binary and producer checks.

A disposable rehearsal with the checkout's version metadata produced
a 10,253,863-byte XCFramework ZIP, 12,591,743-byte local SPM ZIP,
4,535,147-byte unsigned Central ZIP, 12,985,346-byte Flutter input ZIP and
137,189-byte Rust crate. These are compressed archives with differing contents.
Record fresh sizes and checksums on the release commit. The crate used a
local dirty-source packaging check. The staged Swift package ran 14 tests
and the staged Flutter package ran 22. See the
[workflow timings](BENCHMARKS.md#native-workflow-lab) for the distinct device
checks. No tag, upload, signing approval or registry parity is implied.

The archive-based Flutter publication dry run completed with zero warnings.
Both Android engine binaries in the release example matched the staged
manifest. All eight APK native libraries passed the ABI and alignment checks.
An isolated metadata-only rehearsal synchronized the nine version files to
`0.2.0-beta.1`. Calling `release_version.check` on this copy 100 times took
1.75 ms at p50 and 1.84 ms at p95. The archive sizes above use the source
checkout's existing version, not the proposed release version.
