# GitHub Actions CD

Run **Release SDK** manually from `main`. It acquires `release/lock`, selects the version,
computes the candidate Apple XCFramework checksum on a zero-secret macOS job, commits the
verified `release/<version>` candidate, and dispatches full hosted qualification. When
qualification completes cleanly, **Promote Qualified SDK** (`promote.yml`, triggered from
trusted `main` via `workflow_run`) creates the immutable annotated `v<version>` tag and opens
a draft metadata-sync PR. **Publish SDK** consumes that tag's exact CI run, publishes all four
channels in parallel with per-channel least-privilege isolation, verifies fresh public
consumers, marks the release complete, queues the sync PR for GitHub Auto-Merge, and releases
`release/lock`.

The annotated tag anchors the base commit, preparation run, qualified package digests, and
Maven payload hashes before signing. Every registry step checks those immutable anchors,
including on one-click **Re-run failed jobs** retries.

## Release lifecycle

One launch coordinates four focused, zero-polling workflows:

1. **Select, checksum, and dispatch (`release.yml`).**
   - `select` (`ubuntu-24.04`, `environment: release`, zero builds) acquires `release/lock`
     (or an isolated `release/dry-run-lock-<run-id>` for dry runs) and freezes the next
     version across tags and registries.
   - `prepare-compliance` (`ubuntu-24.04`, zero secrets) and `apple-checksum` (`macos-26`,
     zero secrets, Rust/Xcode only) compute the candidate Apple XCFramework SHA-256 without
     ever exposing release credentials to third-party builds.
   - `commit-and-dispatch` (`ubuntu-24.04`, `environment: release`, zero builds) writes the
     GitHub-Verified candidate commit on `release/<version>` via Git Data API (synchronizing
     the SDK manifests, workspace and fuzz lockfiles and `CHANGELOG.md`), updates the lock with
     `candidateCommit`, dispatches `ci.yml` (`release_candidate=true`), and exits immediately
     with zero polling.
2. **Qualify that exact commit (`ci.yml`).**
   All eight required jobs must succeed in the same run attempt on `head_sha == candidateCommit`:
   `core`, `flutter-source`, `compliance`, `apple`, `android-build`, `android-runtime`,
   `core-sanitizers`, and `assemble`.
   - Compliance, UniFFI generation, JVM consumer tests, OSV/RustSec audits, Android NDK
     builds, Maven staging, and the single candidate release APK build run on `ubuntu-24.04`.
   - `apple` (`macos-26`) runs an Apple-only clean rebuild, fails fast on `--check-checksum`
     to prove cross-VM determinism, and runs `swift test`, core privacy probe, iOS simulator
     integration, and iOS host privacy observation.
   - `android-runtime` (`ubuntu-24.04`) runs in parallel with `apple` and `assemble`,
     verifying the attested APK digest and executing a single firewalled 16 KB emulator
     smoke + UID-scoped network observation.
   - `assemble` (`ubuntu-24.04`) verifies full cross-platform artifacts, validates
     `flutter pub publish --dry-run` outside Git, packages `ondevice-guard-core.crate`, and
     uploads `sdk-local-distributions` and `sdk-native-qualification`.
3. **Promote automatically (`promote.yml`).**
   Triggered by `workflow_run` when `SDK validation` completes cleanly on a `release/*`
   branch, `promote.yml` executes from trusted `main`, checks a strict job-level `if:` gate
   before entering `environment: release`, verifies the run against `release/lock`, and
   re-verifies every candidate artifact and receipt.
   - On `dry_run=true`, it automatically deletes the `release/<version>-dry-run-<run-id>`
     branch and `release/dry-run-lock-<run-id>`.
   - On `dry_run=false`, it creates the immutable annotated `v<version>` tag (schema v3
     JSON anchors) and opens a draft metadata-sync PR targeting `main`.
4. **Publish the tested inputs in parallel (`publish.yml`).**
   The tag push starts `publish.yml`:
   - `stage-github` (`ubuntu-24.04`, PGP key only, no OIDC, zero builds) signs the tested
     Maven payloads without rebuilding them, publishes the public GitHub Release assets
     (`cd-manifest.json`, `SHA256SUMS`, sanitized receipts, and 5 archives), and verifies the
     public Swift URL/SHA-256.
   - Three least-privilege jobs publish in parallel: `publish-maven` (Central Portal secrets
     only; transient Central deployment state is stored atomically in `release/lock` rather
     than polluting the public Release page), `publish-crates` (OIDC only; uses
     `cargo package --locked --no-verify` with zero compilation on the publishing runner), and
     `publish-pub` (OIDC only; runs `flutter pub get --enforce-lockfile` and `--dry-run` with
     all credentials stripped before passing OIDC-only env to `flutter pub publish --force`).
5. **Exercise fresh public consumers in parallel.**
   - `verify-apple-consumers` (`macos-26`, Apple-only) resolves SwiftPM and Flutter iOS
     consumers directly from GitHub and pub.dev.
   - `verify-rust-and-android-build` (`ubuntu-24.04`) resolves the live `crates.io` crate and
     builds a fresh Maven Central + pub.dev Android release APK, followed by
     `verify-android-emulator` (`ubuntu-24.04`) on a 16 KB emulator.
6. **Record completion and auto-sync `main`.**
   Only after every destination and consumer check passes on the same attempt does `complete`
   re-verify all four live channels, attach `publication-complete.json`, flip release notes
   from **incomplete** to **complete**, mark the draft metadata-sync PR ready and enable
   GitHub Auto-Merge (respecting `main` branch protection), and delete `release/lock`.

The four channels are the Flutter `ondevice_guard` package, Maven coordinate
`io.github.dhruv1110:ondevice-guard`, SwiftPM's `OnDeviceGuard` product backed by the
GitHub-hosted XCFramework, and Rust's `ondevice-guard-core` crate. Partial publication remains
visibly incomplete; there is no rollback that removes already published package versions.

CD explicitly selects the tracked **hosted** profile for beta and stable versions.
Physical-device qualification is not performed or implied. The standalone preparation
verifier still defaults to its separate `physical` profile. Preparation tools never upload;
GitHub mutations live in `cd_release.py` and registry/release uploads in `publish_release.py`.
Any pull request to `main` touching `test_apps/**`, `.github/**`, `tools/**`, `release/**`, `third_party/**`,
or `packages/ondevice_guard/example/android/app/src/main/AndroidManifest.xml` automatically
runs full qualification inside `ci.yml` without release credentials.

## Administrator setup

1. Create a private [GitHub App](https://github.com/settings/apps/new), disable its
   webhook, and grant repository **Contents**, **Pull requests**, and **Actions** read/write.
   Install it on **dhruv1110/OnDeviceGuard only** and generate a private key. Jobs request
   smaller installation-token permissions at each use.
2. Create the **release** GitHub Environment, without required reviewers. Allow only the
   `main` branch and `v*` tags; exclude arbitrary branches and PRs.
   Use two tag rulesets: deny `v*` updates/deletions without an App bypass; separately
   restrict creation of `v*` with a bypass only for the release App. Optionally enable
   **Allow auto-merge** in repository settings so `complete` automatically merges the
   verified metadata-sync PR once PR checks pass.
3. Add these **environment secrets** through Settings or `gh secret set NAME --env release
   --repo dhruv1110/OnDeviceGuard`, providing values through stdin:

   - `RELEASE_APP_PRIVATE_KEY`: the App PEM private key.
   - `MAVEN_CENTRAL_USERNAME` / `MAVEN_CENTRAL_PASSWORD`: Central Portal user-token credentials.
   - `ONDEVICE_GUARD_SIGNING_KEY` / `ONDEVICE_GUARD_SIGNING_PASSWORD`: armored private
     release key and passphrase.
   - `CRATES_IO_BOOTSTRAP_TOKEN`: optional fallback only if Trusted Publishing is not yet enabled.

4. Add these **environment variables**:

   - `RELEASE_APP_ID`: the App ID.
   - `MAVEN_NAMESPACE_VERIFIED=true` after verifying Central control of `io.github.dhruv1110`.
   - `PUB_PUBLISHER_VERIFIED=true` after verifying administrator access to `dhruv.dev`.
   - `CRATES_IO_TRUSTED_PUBLISHING=true` once crates.io trusts `publish.yml` and `release`.

The current public signing identity is tracked in `release/signing-key.asc` and
`release/policy.json`: `39E32FC456FDA671819EF0075AEBFE5610B1B284`. Supply its matching
protected private key in Actions secrets. GnuPG uses disposable mode-0700 homes; its
temporary agent is killed before cleanup.

References: [GitHub workflow triggering](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow),
[pub.dev OIDC](https://dart.dev/tools/pub/automated-publishing),
[crates.io authentication](https://github.com/rust-lang/crates-io-auth-action),
[Central Publisher API](https://central.sonatype.org/publish/publish-portal-api/).

## Launch

Merge the intended SDK changes into `main`. In GitHub, open **Actions -> Release SDK ->
Run workflow**, select `main`, choose `release_type`, and choose `dry_run`:

- **`dry_run=true` (default):** Safely qualifies a candidate on an isolated
  `release/<version>-dry-run-<run-id>` branch and `release/dry-run-lock-<run-id>` without
  locking live releases, tagging, or publishing. On success, `promote.yml` automatically
  deletes both the dry-run branch and dry-run lock.
- **`dry_run=false` (live one-click release):** Runs the complete zero-polling pipeline
  through qualification, tagging, parallel registry publishing, fresh consumer verification,
  release completion, Auto-Merge of the metadata-sync PR, and lock cleanup.

```sh
# Rehearse the first stable release from main without publishing
gh workflow run release.yml --repo dhruv1110/OnDeviceGuard --ref main \
  -f release_type=exact -f version=0.2.0 -f dry_run=true
```

See the [candidate notes and migration checklist](NEXT_RELEASE.md). Starting
from `0.1.0-beta.3`, `stable` would select `0.1.0` and `next-beta` would select
`0.1.0-beta.4`. Select `exact` with `version=0.2.0` for this release. Keep authored entries under `## Unreleased`
in the [package changelog](../packages/ondevice_guard/CHANGELOG.md) until CD
moves them into the versioned section and appends the commit history.
CD also synchronizes all nine version files and computes the Swift checksum.
Pre-bumping `main` would cause the exact-version check to reject that version.

A dry run leaves no live tag or reusable publication approval. For an authorized
live launch, select the same exact version on the intended `main` revision
and set `dry_run=false`. CD rechecks availability and qualifies a new candidate.

Selection considers the checkout, tags, and all three registries. `next-beta` increments
the beta counter (or starts the next patch's beta after a stable version); `stable` removes
the beta suffix; `patch`/`minor`/`major` increment the numeric base; `exact` requires
`version`. Accepted forms are `X.Y.Z` and `X.Y.Z-beta.N`. Dependency pins do not change.
The `ondevice_guard` Flutter package is live on pub.dev under `dhruv.dev` with GitHub OIDC
configured for `v{{version}}` in environment `release` (historical `v0.1.0-beta.2` bootstrap
evidence remains preserved on the `v0.1.0-beta.2` GitHub Release).

## Recovery for the tagged 0.2.0 release

The [original tag workflow](https://github.com/dhruv1110/OnDeviceGuard/actions/runs/53224612454)
has a consumer import error. Its history stays intact. Once that run has
failed, the **Publish SDK** workflow accepts a recovery dispatch from
`main` for that exact annotated tag only. It requires the original live
lock, tag object, commit, public release, signed assets and hosted evidence.
The runner uses three reviewed Python files from the selected main commit
in an ignored directory. The entire SDK checkout, including its fingerprinted
tools, stays at the immutable candidate commit.

The tag workflow lacks the Dart authentication step. If the original retry
fails, an authorized publisher may run `resume-flutter-020` locally with
the reviewed `publish_release.py` in the ignored repair directory of the
clean tag checkout, `PYTHONPATH` set to that checkout's `tools`, and
`--folder` pointing to the five original qualification archives and receipts.
This command requires a local Dart publisher login. It checks the same failed
run, live lock, signed manifest, pinned tag, qualification and publisher before
using the existing pub.dev upload and byte verification steps. It rejects CI.

Hosted recovery verifies existing Maven payloads and signatures. It can resume a
recorded deployment but cannot initiate one. It verifies an existing pub.dev
package byte for byte. Tag pushes configure Dart OIDC before publication.
Cargo checks the qualified archive hash before any upload. Already published
versions must match. All publication jobs, clean consumers and final checks
must pass together in the same attempt. Use **Re-run all jobs** for a retry
of the recovery workflow. Once the release lock is cleared, this path
cannot run again.

## Recovery and qualification

- `release/lock` serializes live preparation and publication across workflows. Failures
  retain the lock; completed releases release it automatically. Dry runs use separate
  per-run locks and never block live releases.
- If `ci.yml` flakes during qualification (e.g., transient simulator/emulator startup),
  click **Re-run all jobs** on that `SDK validation` run. Mixed run-attempt receipts fail;
  once all jobs pass, `promote.yml` automatically triggers and promotes the release.
- Once tagged, if a registry or consumer step fails in `publish.yml`, click **Re-run failed
  jobs** on that original tag-push `Publish SDK` run. Already-published channels are skipped
  after verifying matching bytes; `push: tags` OIDC context stays intact. Do not move or
  re-push a tag.
- Maven Central uses `USER_MANAGED`, waits for `VALIDATED`, requests publication, and
  requires `PUBLISHED` plus matching public payloads/signatures. Transient Central state is
  stored atomically inside `release/lock` (never cluttering public Release assets). On an
  ambiguous upload timeout, locate the Portal deployment matching the version and bundle
  SHA-256, set `CENTRAL_RECOVERY_DEPLOYMENT_ID`, re-run failed jobs, then clear the variable.
- Receipts and advisory evidence expire after seven days. Requalify the exact candidate
  with **all jobs** when needed.
- To abandon a failed/inactive live release, run **Actions -> Abandon Release Lock**
  (`abandon-release.yml`) from `main` with the exact `preparation_run_id` owning
  `release/lock`. It verifies no `Publish SDK` run is active, removes any untagged
  `release/<version>` candidate branch, and deletes `release/lock` without touching existing
  tags or releases.

iOS observes `connect`/`sendto`/`getaddrinfo` in a standalone debug simulator host using
the Release XCFramework. Android observes UID-attributed IPv4/IPv6 OUTPUT attempts in the
release example on a rooted 16 KB emulator (combined with the redaction smoke test in one
firewalled pass). Both require positive controls, log inspection, and cleanup. Raw captures
stay in ignored `.local/`; only allowlisted JSON receipts leave it.

For CD edits run the Python contributor lane, `python3 tools/check_sources.py`, and
`python3 tools/check_workflows.py`, then open a PR to `main` (which automatically runs full
hosted qualification). Workflow validation uses MIT-licensed **actionlint 1.7.12** with
reviewed platform SHA-256 pins. External Actions are pinned by full commit SHA.
