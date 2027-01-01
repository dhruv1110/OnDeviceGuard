"""Reproduce the opt-in English word-shape model. Only coefficients ship."""

import argparse
import math
import random
import re
from pathlib import Path

PACKS = Path(__file__).resolve().parents[1] / "crates/engine/src/packs"
OUTPUT = PACKS / "profanity_weights.rs"
WIDTH = 27**3
# Project-authored synthetic examples. No host, customer or external text.
EXTRA = """
phuck phucking phucker fook fooking fookin fukk fukkin fukker
fack facking fuckery fuckboy fuckface fuckup fuckstick fuckwad
shite shitting shitter shittiest shitless shitshow shitstorm shitload
bullshitter bullshitted dogshit horseshit batshit asshat asswipe
bitching bitchy biatch bitchass dickwad dickface dickweed dumbfuck
jackass badass bullshitters arsewipe pisshead pisspoor motherfuker
"""
BENIGN = """
luck lucky unlucky duck ducks ducking duckling ducked buck bucks bucket
bucking buckle buckled truck trucks trucker trucking pluck plucking stuck
suck sucking struck chuck chucks chucked cluck muck mucking tuck tucked
hockey hockeypuck puck fuchsia function functioning functional flick flicker
focus focused food fox fork forked forks folks folk funky fund fuel full
fact faction face faceoff fast fashion fish fit foot fall fussy flicking
shirt shirts shirtsleeve shut shutting shot shots shoot shooting short
shorts shelter shift shifter shifts shifting shine shiny ship shipping
shipment ships shipped shop shopping shopper show showing suite suit site
sheet sheets sheetrock shell shelter shoes shy shine shed shuttle schist
white write quite kite kitchen sitting hit hitting hitter bitter bitten
bite bit bites beach pitch ditch stitch switch glitch twitch batch birch
butch butcher bench botch hitch watch witch witches which bridge bright
bitcoin black batch batcher butter sketch itch patch hatch badge bleach
bull bulls bulldog bullet bulletin bully building built bill billing
skill skillet kill killer kills skilled skills yourself yourselves kindness
duckling dock dick dickens dickinson richard deck disk ticket ticketing
deckhand pick picking click clicked chicken stick head headers bread
class classroom classic classified classification access account accountancy
last bass brass mass glass compass bypass assist assistance assistant
assemble assessment assume assigned asset assets pass password passage
passing massive association assignment assert assess assault grass gas
cash bash rash flash crash trash hash shiitake shitake adobe whole hole holes
button buttonhole household householding coast badge easy dumb dummy
counter count counting country current cut cuts cute aunt county hunt
court curtain custom customer customer service support request reset
retail return returned restart retardant retired retro retarget retardation
who whom whose where whole store score shore more write writer worth
butterfly batter banquet basket bastardization standard start star started
handle handler handling walkers walker banker bank tank tanker maker
slope slot slots slate shut shuttle slow slide salute salute scunthorpe
night knight bigger digger trigger figure singer nigeria niger nigerian
energy engineering engineer finger ginger snicker sticker flag flags
fog forget forgotten target get forgive regret rabbit bundle number
internet world please help welcome message order send sent open close
time good great happy morning going thanks thank project meeting system
payment support card green blue today tomorrow now later what then this
that another other there here available ready retry failed working done
package app data email phone name test code sale update problem place
text medication health medical dental therapy clinic school safety
book books booking booked look looking cook cooking took room travel
road home house apartment release file link linux hardware server
dashboard accessibility person people family friend respect team player
love hate improve smart delete chat picture photo camera story stop
talk screen screenreader schedule check report quote issue language
document input output user handle username keyboard search everyone
"""


def words():
    source = (PACKS / "lexicon.rs").read_text()
    positives = set(EXTRA.split())
    for name in ("PROFANITY_EN_RAW", "PROFANITY_EN_V2_ADDITIONS"):
        body = source.split(f"const {name}: &[&str] = &[", 1)[1].split("];", 1)[0]
        positives.update(re.findall(r'"([a-z]{4,24})"', body))
    # Apply a single spelling change. Multiple edits and novel compounds
    # are reserved for evaluation. Keep benign neighbours as hard negatives.
    negatives = set(BENIGN.split())
    for word in sorted(positives):
        for i, ch in enumerate(word):
            positives.add(word[:i] + ch + word[i:])
            if len(word) >= 6 and ch in "aeiou":
                positives.add(word[:i] + word[i + 1 :])
    for word in sorted(negatives):
        for i, ch in enumerate(word):
            negatives.add(word[:i] + ch + word[i:])
    return positives - negatives, negatives


def features(word):
    # One sentinel on each side. The alphabet is 0 (boundary) and 1..26.
    padded = [0, *(ord(c) - 96 for c in word), 0]
    return sorted({(a * 27 + b) * 27 + c for a, b, c in zip(padded, padded[1:], padded[2:])})


def fit():
    positive, negative = words()
    rows = [
        (features(w), int(label))
        for label, group in enumerate((negative, positive))
        for w in sorted(group)
    ]
    weights = [0.0] * WIDTH
    bias = 0.0
    rng = random.Random(1729)
    for epoch in range(40):
        rng.shuffle(rows)
        rate = 0.25 / math.sqrt(1 + epoch)
        for indices, label in rows:
            score = bias + sum(weights[i] for i in indices)
            delta = rate * (label - 1.0 / (1.0 + math.exp(-score)))
            bias += delta
            for i in indices:
                weights[i] += delta
    scale = 127 / max(map(abs, weights))
    # Conservative operating point, no runtime floating point.
    return [round(x * scale) for x in weights], round((math.log(4) - bias) * scale)


def render():
    weights, threshold = fit()
    # Only store nonzero coefficients in source. Rust expands this table at compile time.
    pairs = [f"({i},{v})" for i, v in enumerate(weights) if v]
    lines = ["    " + ", ".join(pairs[i : i + 8]) + "," for i in range(0, len(pairs), 8)]
    return "\n".join(
        [
            "// Generated by tools/train_profanity.py. Keep v1 frozen.",
            f"pub(super) const THRESHOLD: i32 = {threshold};",
            "#[rustfmt::skip]",
            "pub(super) static WEIGHTS: [i8; 27 * 27 * 27] = {",
            "    let mut table = [0; 27 * 27 * 27];",
            "    let coefficients: &[(usize, i8)] = &[",
            *lines,
            "    ];",
            "    let mut i = 0;",
            "    while i < coefficients.len() {",
            "        let (key, value) = coefficients[i];",
            "        table[key] = value;",
            "        i += 1;",
            "    }",
            "    table",
            "};",
            "",
        ]
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    if parser.parse_args().check:
        if OUTPUT.read_text() != render():
            raise SystemExit("Profanity model drift")
    else:
        OUTPUT.write_text(render())
