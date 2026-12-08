# GitHub Actions CD

Run **Release SDK** manually from `main`. It synchronizes SDK versions, creates a
`codex/release/<version>` branch, builds and commits the Apple checksum, and dispatches
full qualification for that final commit. After qualification it creates the annotated
`v<version>` tag and opens a draft metadata-sync PR. **Publish SDK** consumes that tag's
exact CI run, publishes all four channels, and verifies fresh public consumers.
The annotated tag anchors the qualified package digests and Maven payload hashes before
signing. Every registry step checks those immutable anchors, including on retries.

CD explicitly selects the tracked **hosted** profile for beta and stable versions.
Physical-device qualification is not performed or implied. The standalone preparation
verifier still defaults to its separate `physical` profile. License/provenance,
advisory, reporting, signing, source/tag/asset, native/runtime and privacy checks remain
required. Preparation tools never upload; GitHub mutations live in `cd_release.py` and
registry/release uploads in `publish_release.py`. SDK runtime APIs remain unchanged.
Changes to CD tooling on `codex/**` branches also run all five existing validation lanes
through a reusable workflow, without release credentials or publication. These branch
checks do not replace the exact dispatched candidate qualification used by CD.

## Administrator setup

1. Create a private [GitHub App](https://github.com/settings/apps/new), disable its
   webhook, and grant repository **Contents**, **Pull requests**, and **Actions** read/write.
   Install it on **dhruv1110/OnDeviceGuard only** and generate a private key. Jobs request
   smaller installation-token permissions at each use.
2. Create the **release** GitHub Environment, without required reviewers. Allow the
   `main` branch, `codex/release/*` branches and `v*` tags; exclude arbitrary branches/PRs.
   Use two tag rulesets: deny `v*` updates/deletions without an App bypass; separately
   restrict creation of `v*` with a bypass only for the release App.
3. Add these **environment secrets** through Settings or `gh secret set NAME --env release
   --repo dhruv1110/OnDeviceGuard`, providing values through stdin:

   - `RELEASE_APP_PRIVATE_KEY`: the App PEM private key.
   - `MAVEN_CENTRAL_USERNAME` / `MAVEN_CENTRAL_PASSWORD`: Central Portal user-token credentials.
   - `ONDEVICE_GUARD_SIGNING_KEY` / `ONDEVICE_GUARD_SIGNING_PASSWORD`: armored private
     release key and passphrase.
   - `CRATES_IO_BOOTSTRAP_TOKEN`: a scoped token for initial `ondevice-guard-core` publication.

4. Add these **environment variables**:

   - `RELEASE_APP_ID`: the App ID.
   - `MAVEN_NAMESPACE_VERIFIED=true` after verifying Central control of `io.github.dhruv1110`.
   - `PUB_PUBLISHER_VERIFIED=true` after verifying administrator access to `dhruv.dev`.
   - `CRATES_IO_TRUSTED_PUBLISHING=false` initially. After publishing the first crate,
     configure crates.io to trust this repository's `publish.yml` and `release` environment,
     set this to `true`, and delete the bootstrap token.

Authority variables record account setup, not runtime test results. Actual registry
operations and the observed pub.dev publisher must also succeed. Missing configuration
fails closed. The current public signing identity is tracked in `release/signing-key.asc`
and `release/policy.json`: `39E32FC456FDA671819EF0075AEBFE5610B1B284`. Supply its matching
protected private key in Actions secrets. Key rotation requires a reviewed public-key/
fingerprint change. Private keys, passphrases and credential files never belong in Git.
GnuPG uses disposable mode-0700 homes; its temporary agent is killed before cleanup.

The App creates the tag because GitHub's ordinary `GITHUB_TOKEN` does not trigger a new
tag-push workflow. Publication uses short-lived job credentials and registry OIDC where
available. Signing and Central secrets are passed only to the steps using them.
This is SDK distribution, not App Store/Play submission or independent CocoaPods publishing.

References: [GitHub workflow triggering](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow),
[pub.dev OIDC](https://dart.dev/tools/pub/automated-publishing),
[crates.io authentication](https://github.com/rust-lang/crates-io-auth-action),
[Central Publisher API](https://central.sonatype.org/publish/publish-portal-api/).

## Launch and bootstrap

First run with `dry_run=true`. It creates a separate
`codex/release/<version>-dry-run-<run-id>` branch and exercises the real hosted producer
and qualification jobs, without tagging, publishing or opening a sync PR. A later live
run can use that same version on its normal release branch.

```sh
gh workflow run release.yml --repo dhruv1110/OnDeviceGuard --ref main \
  -f release_type=next-beta -f dry_run=true
```

Use `dry_run=false` for publication. Selection considers the checkout, tags and all three
registries. `next-beta` increments the beta counter, or starts the next patch's beta after
a stable version; `stable` removes the beta suffix; `patch`/`minor`/`major` increment the
numeric base. `exact` requires `version`. Accepted forms are `X.Y.Z` and `X.Y.Z-beta.N`,
without leading zeroes/build metadata. Dependency pins do not change. Existing tags and
assets, including `v0.1.0-beta.1`, are never overwritten. Merge the newest sync PR after
review and close older superseded sync PRs.

**Pub.dev requires a one-time first publication before OIDC can be enabled.** If the
package is absent, the first pipeline pauses at Flutter after GitHub, Maven and Rust
publication; the release remains **incomplete**. Download the verified
`ondevice_guard-<version>-pub-inputs.zip`, check `SHA256SUMS`, extract into a fresh folder
outside any Git checkout, and run `flutter pub publish` there with Flutter 3.44.6 and an
authorized uploader. Ancestor Git ignore rules can otherwise hide the package's files. Use
those exact inputs. Assign the package to `dhruv.dev`; in its Admin settings enable GitHub
publication from `dhruv1110/OnDeviceGuard`, tag pattern `v{{version}}`, required environment
`release`. Rerun the **original tag-push Publish SDK run**. It verifies the manually
published contents and finishes the consumers; no pub.dev credential is stored in GitHub.

### Beta.2 bootstrap verification recovery

The first `0.1.0-beta.2` pub upload retained every one of the 807 qualified files but also
included three example plugin registrants generated by Flutter 3.44.6 during `pub get`.
Their exact hashes and the original source, annotated tag, CI attempt, input ZIP and
published tarball are recorded in `release/flutter-bootstrap-recovery.json`. No SDK
artifact, tag, or version may be replaced to resolve this discrepancy. Later packages
exclude these generated example files through `.pubignore`; normal publication remains
strict about every published file.

The original tag-push workflow is immutable and retains its bootstrap failure history.
Use **Verify beta.2 Flutter bootstrap recovery** on `main` for this recorded case only.
It rechecks the original five-job qualification and artifact/receipt hashes, all Maven
signatures, public registry bytes and publisher ownership. It regenerates the three files
outside a Git checkout using the pinned Flutter SDK and original dependency locks, then
runs fresh SwiftPM, Rust and Flutter/iOS consumers and the Maven-backed Android consumer
on 16 KB pages. A different extra file, any changed/missing input, stale evidence, or a
missing/skipped/failed job fails recovery. No registry token or OIDC permission is used
by this verification workflow.

With `complete_release=false` it only verifies and uploads explicit consumer artifacts
and sanitized receipts. With `complete_release=true`, completion additionally requires
matching consumer receipts from the same recovery attempt. The publisher then attaches
a public recovery receipt and completion checkpoint, links the hosted evidence in release
notes, and releases this preparation's lock. Existing SDK assets are never overwritten.
Retry with **all jobs** so consumer attempts are not mixed. This is not an alternate
manual-dispatch publishing path and does not authorize recovery for another version.

## Recovery and qualification

- `codex/release-lock` serializes preparation and publication across both workflows.
  Failures retain their lock; successful dry runs and fully verified releases release it.
- Rerun the original launcher to resume its saved version/base. Inputs cannot change on
  a retry. Failed qualification is rerun with **all jobs**; mixed run-attempt receipts fail.
- Once tagged, rerun the original tag-push publication run, preserving pub.dev's required
  event. Do not move/re-push a tag or use a manual-dispatch publication path. Matching
  release assets/registry contents are reused; conflicts fail without overwriting.
- GitHub assets become public first so the verifier can download the actual Swift URL.
  Release notes remain **incomplete** until all registry checks and fresh SwiftPM/Rust/
  Flutter consumers, including the Maven-backed release APK on 16 KB pages, pass.
- Central uses `USER_MANAGED`, waits for `VALIDATED`, requests publication, and requires
  `PUBLISHED` plus matching public payloads/signatures. `central-deployment.json` resumes
  that deployment. An ambiguous upload is guarded by `central-upload-intent.json`: locate
  the Portal deployment whose name contains the version and bundle SHA-256, set variable
  `CENTRAL_RECOVERY_DEPLOYMENT_ID`, rerun, then remove the variable. A mismatching ID fails.
- Receipts/advisory evidence expire after seven days. Requalify the exact candidate with
  all jobs when needed. Different artifacts cannot replace published ones; use a new
  version when producer drift prevents reproduction.
- To abandon a failed release, inspect the lock commit's `preparationRunId` and delete
  **only** its `refs/heads/codex/release-lock` via the GitHub API. Do not delete tags/assets.
  A partial publication remains immutable and incomplete, never relabelled as qualified.

iOS observes `connect`/`sendto`/`getaddrinfo` in a standalone debug simulator host using
the Release XCFramework. Android observes UID-attributed IPv4/IPv6 OUTPUT attempts in the
release example on a rooted 16 KB emulator. Both require positive controls, log inspection
and cleanup. The synthetic Android example declares Internet permission so those controls
can exercise its UID; the SDK itself declares no networking permission. These scoped
checks do not qualify physical devices, other integrating apps,
every networking API or OS-mediated side channels. Raw captures stay in ignored `.local/`;
only allowlisted JSON receipts leave it. No private directory is uploaded wholesale.

For CD edits run the Python contributor lane, `python3 tools/check_sources.py` and
`python3 tools/check_workflows.py`, then full hosted qualification/dry run. Workflow
validation uses MIT-licensed **actionlint 1.7.12** from its official release with reviewed
platform SHA-256 pins. It and the host observer helpers are producer-only and never
bundled with the SDKs. External Actions are pinned by full commit SHA. Native packaging
and consumer checks in `CONTRIBUTING.md` remain required at changed boundaries.
