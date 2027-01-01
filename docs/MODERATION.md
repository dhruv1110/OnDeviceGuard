# Profanity and abuse word checks

For context beyond word matching, see [local AI](LOCAL_AI.md#add-context-to-keyword-checks).
The SDK includes word lists and an optional English spelling model.
Apps supply the model for semantic classification.

## English Lite

Select **`moderation.profanityLiteEn@v2`** on complete text snapshots for
the revised experimental classifier. The SDK includes the model. It runs
in Rust with no downloads, callbacks or network requests. Existing packs
and presets keep their behavior. Choose one Lite revision per policy.

| SDK | Pack selector |
| --- | --- |
| Flutter | `GuardPacks.moderation.profanityLiteEn.v2` |
| Swift | `GuardPacks.moderationProfanityLiteEnV2` |
| Kotlin | `GuardPacks.MODERATION_PROFANITY_LITE_EN_V2` |
| Rust | `packs::ids::MODERATION_PROFANITY_LITE_EN_V2` |

Both revisions include `moderation.profanityEn@v2`. Exact keyword hits such
as `sh1t` keep their redaction and do not generate duplicate variant
findings. A supplemental hit such as `shyt` defaults to `needsReview`,
holds the submission and withholds any redacted copy. Blocks take priority.
Keep review enabled while assessing false alarms.

- **Lite v1** uses `profanityVariantEn@v1` with `englishWordClassifier`
  evidence and scores unique trigrams in folded 4–24 letter words. It
  makes no exception for quotations.
- **Lite v2** uses `profanityVariantEn@v2` with `englishSpellingHybrid`
  evidence. It collapses repeated letters in folded 3–24 letter words,
  checks learned prefixes and scores character trigrams. Additional rules
  handle selected masked forms such as `sh!t` and a targeted euphemism.
  A narrow doubled-c fallback checks the original v1 spelling score.
  Update detector overrides and exclusions to use the new ID explicitly.

For the review action only, v2 can skip an isolated, quoted variant near a
spelling, teaching or reporting cue. For example, `An editor reported ‘shyt’.`
can pass, while `You are a ‘shyt’.` requests review. This bounded heuristic
can be fooled and can still miss abuse. Quotation marks alone do not clear
a hit. The exception never clears keyword findings or a separate rule.
Use a separate [semantic rule](LOCAL_AI.md#add-context-to-keyword-checks)
when context matters. It cannot reverse an earlier match.

Names, unfamiliar compounds and dialects can produce errors. Neither
revision reasons about intent or supports incremental streams. Stream
with the keyword pack if needed and evaluate a complete snapshot with
Lite before submission. A streaming configuration containing Lite returns
`InvalidConfiguration`.

On 208 synthetic messages, the keyword pack caught 16 of 88 positives.
Lite v1 caught 51 and Lite v2 caught 78. Both the keyword pack and Lite v2
flagged 8 of 120 benign messages, including quotations. Lite v1 flagged 17.
Use [policy comparison](WORKFLOWS.md#compare-stage-and-roll-back) to measure
the change in review volume on your own representative examples before rollout.
See [training, false alarms and measured overhead](BENCHMARKS.md#english-lite-classifier).

## Granular moderation

The opt-in `moderation.granularEn@v1` pack combines the first six rows.
The opt-in `moderation.multilingual@v1` pack combines all nine. Each row
can also be used alone. All vocabulary below is authored in the
[embedded catalog](../crates/engine/src/packs/catalog.json). Counts are entries
before folding. This is a starter set pending independent language review.

| Pinned pack | Entries | Default action |
| --- | ---: | --- |
| `moderation.mildEn@v1` | 5 | warn |
| `moderation.strongEn@v1` | 51 | redact |
| `moderation.slursEn@v1` | 6 | block |
| `moderation.incitementEn@v1` | 3 | block |
| `moderation.threatsEn@v1` | 6 | needsReview |
| `moderation.harassmentEn@v1` | 4 | needsReview |
| `moderation.profanityHi@v1` | 15 | redact |
| `moderation.profanityHinglish@v1` | 17 | redact |
| `moderation.profanityEs@v1` | 12 | redact |

Choose one English strategy to avoid overlapping rules. Legacy profanity
packs use a single category. Granular packs assign separate actions, with
block taking precedence over review, redaction and warning. Managed submission
holds all four. Direct threats and insults are a few literal phrases. Short
initials such as BC and MC are excluded. A language pack does no language
identification. Validate code-switching, transliteration, local dialects and
false positives with reviewers familiar with the community before deployment.

## Context and intent

A disclosure of distress deserves a different response from encouragement of
self-harm. Use an evaluated local adapter and an app-owned support flow.
This example illustrates a schema 3 rule inside `semanticEscalation`. The
numbers demonstrate configuration only. Calibrate them independently.

```json
{
  "id": "context",
  "categories": ["selfHarmDisclosure", "selfHarmEncouragement", "threat"],
  "onMatch": "needsReview",
  "onUnavailable": "needsReview",
  "categoryPolicies": [
    {"category": "selfHarmDisclosure", "onMatch": "needsReview", "threshold": 0.3},
    {"category": "selfHarmEncouragement", "onMatch": "block", "threshold": 0.8}
  ]
}
```

Each override must name a requested category exactly once and use a finite
threshold strictly between zero and one. Scores at or above the threshold
match. Discrete flags use the chosen action directly. Unlisted categories
inherit the rule defaults. The actions are `warn`, `needsReview` and `block`.
The most restrictive decision wins. Unavailable or incomplete required checks
stay held. An earlier lexical block skips the contextual call, so use a separate
context-only path when intent must decide the response.

## Single-category English revisions

Version 0.2.0 offers `moderation.profanityEn@v2` (60 terms) and
`moderation.all@v2` (that lexicon plus `moderation.promptInjection@v1`).
These require rebuilt native artifacts. The original 25-term `v1` selections
remain available with their original vocabulary. Neither revision is in the
default PII baseline.

## Select the expanded revision

| SDK | Pack constant |
| --- | --- |
| Flutter | `GuardPacks.moderation.profanityEn.v2` |
| Swift | `GuardPacks.moderationProfanityEnV2` |
| Kotlin | `GuardPacks.MODERATION_PROFANITY_EN_V2` |
| Rust | `packs::ids::MODERATION_PROFANITY_EN_V2` |
| Shared policy JSON | `moderation.profanityEn@v2` |

Replace the old selection when upgrading. Review exclusions and overrides:
the new detector ID is `profanityEn@v2`, so `profanityEn@v1` overrides do not
apply to it. `moderation.all@v1` continues to select the old vocabulary.

The added terms cover explicit abusive compounds, missing inflections,
selected British insults, severe racial abuse and the plural form of an
existing self-harm incitement phrase. The complete authored vocabulary is in
[`lexicon.rs`](../crates/engine/src/packs/lexicon.rs). The Rust tests exercise
every addition and confirm that it does not silently change v1 or baseline
behavior.

## Selection criteria and limits

Use whole-word matching, original UTF-8/UTF-16 spans and the existing bounded
obfuscation folding. Explicit inflections are listed rather than enabling
substring matching or automatic stemming. For example, `wankers` and
`d1psh1t` match; `Scunthorpe`, `assessment` and `_wankers` do not.

We exclude ordinary identity terms, clinical anatomy and ambiguous standalone
words such as `gay`, `queer`, `transgender`, `breast`, `sex`, `cock`, `ass`
and `tit` from the additions. This reduces predictable overblocking without
claiming that every included term is offensive in every context.

Both revisions are context-free word filters. Quotations, reports of abuse,
reclaimed slurs and negated instructions can still match. V2 deliberately
retains v1 terms, including context-dependent `retard`, `retarded` and `kys`;
it does not fix their contextual false positives. It is not a complete hate
speech, threat, self-harm or multilingual abuse classifier. Alternate spacing,
punctuation, repetitions and unlisted vocabulary may evade detection. No
real-world precision or recall is established by the synthetic tests.

Use caller-defined `termList@v1` rules for reviewed community-specific words.
Use the [semantic categories and a separately evaluated local model](LOCAL_AI.md)
when meaning, quotation or clinical context should determine the decision.
A blocking word check runs before the model, so it cannot be undone by a
later contextual verdict. Keep incomplete or unavailable checks held.

## Research references

- [Shutterstock / LDNOOBW English list](https://github.com/LDNOOBW/List-of-Dirty-Naughty-Obscene-and-Otherwise-Bad-Words/blob/master/en)
  and [selection guidance](https://github.com/LDNOOBW/List-of-Dirty-Naughty-Obscene-and-Otherwise-Bad-Words):
  a broad autocomplete/recommendation exclusion list under CC BY 4.0. Its
  purpose and inclusion of neutral anatomy make it unsuitable as an automatic
  abuse blocking policy.
- [David Sojevic's profanity-list](https://github.com/dsojevic/profanity-list):
  word families, tags and partial-match exceptions inform coverage review.
  Its README explicitly warns that many initial severity ratings have not
  been substantively classified; we do not treat those ratings as ground truth.
- [HurtLex](https://github.com/valeriobasile/hurtlex):
  useful for reviewing category and language gaps. Its broad categories need
  language- and workflow-specific review before becoming blocking rules.
- [HateCheck, Röttger et al., ACL 2021](https://aclanthology.org/2021.acl-long.4/):
  motivates checking specific behaviors and failure modes rather than claiming
  safety from one aggregate accuracy number.

These references informed manual selection and testing. No external dataset,
list, code, severity labels or test sentences are imported or bundled. The
small common-word additions and synthetic regression sentences are authored
in this repository; there is no new runtime dependency or download.
