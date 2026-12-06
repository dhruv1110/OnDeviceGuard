# Flutter simulator log-readiness backport

`flutter-simulator-log-readiness.patch` adapts the production portion of
[Flutter commit c3ed85ef987759ee54a6bce275490cde2a238dc1](https://github.com/flutter/flutter/commit/c3ed85ef987759ee54a6bce275490cde2a238dc1)
([PR #193142](https://github.com/flutter/flutter/pull/193142), issue #181771)
to Flutter **3.44.6**, revision `ee80f08bbf97172ec030b8751ceab557177a34a6`.
It waits for the simulator log stream to become ready before launching the app,
so the tool can discover the startup VM-service URL.

The six production hunks change only
`packages/flutter_tools/lib/src/ios/simulators.dart`. The first hunk's context
was adapted because 3.44.6 lacks the upstream `cpuArch` getter. Engine and
runtime dependency pins remain the producer's existing pins.

- Immutable official commit patch SHA-256:
  `31ff005d55f21527520575335ce30627726b11fe12b6672a3b5e98cefe3d1efb`.
- Adapted patch SHA-256:
  `18c7542f1383a9369db113833552c45abd0e31cdbecd6d022f65788c0f0b02eb`.
- Original simulator source SHA-256:
  `06f47d1bf5f51a604f4a90a18e17832af1948798c8922b16976921496a0dd465`.
- Patched simulator source SHA-256:
  `0fcf4bd1ae9c67f13f57d67882f23bed2cf71430cc0c3a2206605bcffb847605`.

Flutter's upstream BSD 3-Clause license is preserved beside the patch as
`FLUTTER_LICENSE`, SHA-256
`a598db94b6290ffbe10b5ecf911057b6a943351c727fdda9e5f2891d68700a20`.
This host-tool patch is kept with contributor tooling rather than copied into
SDK distribution archives.

After cloning the pinned SDK beneath this repository's `.tools`, run
`python3 tools/prepare_flutter_qualification.py --sdk .tools/flutter`.
The helper validates the revision and hashes, applies idempotently, and
invalidates that clone's tool snapshot/stamp so Flutter rebuilds its host tool.
It rejects global/FVM paths and symlinks. Keep the existing artifact-bound
simulator integration test and outer timeout. Retire this backport when the
pinned Flutter tool incorporates the upstream readiness fix.
