# Next SDK beta

The proposed candidate is `0.2.0-beta.1`. The last GitHub release is
[`0.1.0-beta.3`](https://github.com/dhruv1110/OnDeviceGuard/releases/tag/v0.1.0-beta.3).
The pub.dev, Maven Central and Rust indexes returned beta.2 during the local
rehearsal. Recheck registry visibility and package ownership before promotion.
Version slots, binary checksums and release tags belong to the release workflow.

## Changes since beta.3

- Read [engine-local counts](WORKFLOWS.md#local-impact-metrics) for terminal text
  decisions, copies read, JSON operations and streams. Rebuild both sides of
  the Flutter bridge together for the preview flag and new metrics endpoint.

- Open a [bounded workflow](WORKFLOWS.md) for JSON, scoped pseudonyms or a
  paired comparison. Select one of eight preset policies or supply your own.
- Separate English moderation actions or enable Hindi, Hinglish and Spanish
  starter lists. Review exhaustive switches for `threat`, `selfHarmDisclosure`
  and `selfHarmEncouragement`. Schema 3 accepts per-category thresholds and actions.

- Stream token output through dynamic holdback. Choose inline redaction or hold
  on the first match. Hosts must handle partial output and terminal holds.
- Request [contextual profanity and prompt-injection checks](LOCAL_AI.md)
  in one local callback. Update exhaustive switches for the new `profanity`
  category and ensure the adapter returns both verdicts.
- Train optional [sparse classifier heads](BENCHMARKS.md#train-a-sparse-head).
  The engine stores only nonzero weights when that saves space.
- Configure a local semantic callback. Rust enforces input size, privacy profile,
  pre-redaction, deadlines, nonce binding and final action precedence.
- Use the opt-in moderation packs or an app-owned term list. The source catalog
  contains 56 detector definitions and 60 pinned packs, counting revisions.
- Select [contact checks](PACKS.md#choose-contact-checks) for Unicode domains,
  escaped underscores, labeled phone numbers and attached extensions. Older
  pinned selections retain their previous rules. For English call cues and spaced
  extensions try `contact.phone@v2` or `contact.all@v3`.
- Streamed number groups now stay together across chunk boundaries. A match
  crossing emitted text holds the stream.
- The [experimental recall trainer](BENCHMARKS.md#compare-recall-with-a-baseline)
  exports a single calibrated head and compares it against a baseline.
- Export content-free diagnostic bundles and test the shipped APIs from the
  Flutter, iOS and Android labs.
- Experiment with a local compact classifier for selective escalation. The SDK
  ships without learned weights. See [evaluation and limitations](BENCHMARKS.md).

## Migration

Rebuild all native artifacts together. Keep Flutter, Swift, Kotlin and the Rust
core on the same revision. Existing v1 and v2 snapshots retain their behavior.
Use a deterministic plan for streaming and a separate snapshot for full-document
semantic checks. Passing a semantic plan to a stream now returns
`InvalidConfiguration`. Rust callers exhaustively matching `EscalationTrigger`
must handle `CompactCascade`. The enum now owns model data and uses `Clone`
instead of `Copy`.

## Release checklist

1. Review and merge the source changes. Run **Release SDK** on main using
   `release_type=exact`, `version=0.2.0-beta.1` and `dry_run=true`. Check the
   version is still available before choosing it.
2. Verify the candidate checksum, simulator and 16 KB Android emulator results,
   privacy evidence, dependency reports, sanitizers and all four distributions.
3. Follow [the maintainer release procedure](RELEASING.md) for signing,
   promotion and published consumer verification. Review the metadata sync PR
   and published installation instructions for each channel.
4. Keep physical device tests, independent accuracy measurements and integrating
   host privacy reviews separate. The synthetic benchmark cannot qualify these.
