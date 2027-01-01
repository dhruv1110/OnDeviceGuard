"""Reproduce the two packed English Lite models using only project synthetic data."""

import argparse
import math
import random
from itertools import groupby, product

import train_profanity as v1

OUT = v1.PACKS / "profanity_tables.rs"
# Development vocabulary includes families from reported errors. No evaluation
# files, host input or downloaded content are used by the fitting procedure.
ROOTS = """
fuck fuk fock fook fack fukk phuck phuk phukk phuckin
shit shiet shyt shite sheit shiit
""".split()
TAILS = """
head heads hole wad stick stain face bag ass mouth storm show load fest
er ers ed ing in ings wit wits boy boys up ups off out all nuts nugget
hat pot house man land burger cake ball balls brain brains forbrains
""".split()
EXTRA = """
asshole azzhole assholes arsehole arseholes dumbazz dumass dumbass dumbasses
bitch biatch biyatch beatch jackass butthead crap crappy dickhead
fkn fkng fkin fking fck fcking fcker fckin fkers fcked
""".split()
CONTROLS = """
accessory asses assent assembly assume assurance assassination associate passbook
documentary flagstone assist passage classic ambassador massachusetts classmate
glasses grassy classes asset lassie bassoon brass compass assistant safe
shift shafts shifty shelf shack shower shortcut shampoo sheltered shoe shore
shirt shirts shirtless shorts sheet short shout shutters sheetrock shiitake
shy shiny shyness shifty shipment shire ashtray flashback cashflow shutdown
dock duck ducklings duckie ducky duckbill buckeye truck food focus folk fork
fountain funky fun fair four fourth firefighting check clock tick lock
function funk funky fjord fiction fictitious friction flickering
flock sight right tonight fit bit hits hitch pitch technical attention
account country counties accounting county bicycle ditch glitch switch
cook cooks cuckoo peacock cockatoo cocktail cockpit clockwork butterfly
dickens dickinson classicism shakespeare hitchcock hancock scunthorpe
dumbbell dumbbells retail dealer design designer stage class study health
assessment commerce committee status identity research speaking hate help
mothers horses horsepower horseman motherhood motherly chicken chowder horse mother
profile button buttonhole headphones heading update user name home work
report abuse review documentation classroom lesson education friend respectful
fuchsia fuchs schmidt schitt fitzgerald sheriff sheffield fulham scott creek
""".split()


def collapse(word):
    return "".join(ch for ch, _ in groupby(word))


# Strong roots receive matched suffixes from both labels. Other families
# require six letters of prefix support (or the entire shorter word).
PRODUCTIVE = "fuck shit fock shyt phuck bitch".split()


def dataset():
    # Repetition is handled by the feature extractor. Learn productive
    # affixes, substitutions and word boundaries from constructed compounds.
    positive, _ = v1.words()
    positive.update(EXTRA)
    positive.update(ROOTS)
    positive.update(a + b for a, b in product(ROOTS, TAILS))
    positive.update(
        a + b
        for a, b in product(
            "bull horse dog dip bat chicken mother cluster dumb jack".split(), ROOTS
        )
    )
    for s in list(positive):
        for old, new in [
            ("ck", "k"),
            ("ck", "kk"),
            ("uck", "ock"),
            ("shi", "shy"),
            ("ass", "azz"),
            ("fuck", "phuk"),
            ("itch", "iatch"),
        ]:
            if old in s:
                positive.add(s.replace(old, new))
    benign = sorted(set(v1.BENIGN.split() + CONTROLS))
    # Mine hard negatives among benign compounds and standalone near neighbours.
    negative = {collapse(a + b) for a, b in product(benign, repeat=2) if len(a + b) <= 24}
    negative.update(map(collapse, benign))
    positive = {collapse(s) for s in positive}
    positive.difference_update(map(collapse, benign))
    negative.difference_update(positive)
    # Expose both classes to the same endings. This stops the classifier
    # treating a neutral suffix as evidence against a strong initial stem.
    for root in PRODUCTIVE + "dickhead dumbass asshole dipshit bullshit motherfuck".split():
        for term in benign:
            if len(root + term) <= 24:
                positive.add(collapse(root + term))
    # Include plausible but unrelated letter patterns. Word-initial
    # fragments on their own should not drive a positive decision.
    rng = random.Random(5033)
    for _ in range(85000):
        n = rng.randrange(4, 13)
        negative.add(collapse("".join(rng.choices("abcdefghijklmnopqrstuvwxyz", k=n))))
    negative.difference_update(positive)
    return positive, negative


def grams(word):
    a = b = 0
    out = []
    for ch in word:
        c = ord(ch) - 96
        if b:
            out.append((a * 27 + b) * 27 + c)
        a, b = b, c
    out.append((a * 27 + b) * 27)
    return out


def fit():
    positive, negative = dataset()
    positives = [grams(w) for w in sorted(positive)]
    negatives = [grams(w) for w in sorted(negative)]
    anchors = [grams(w) for w in sorted(set(map(collapse, v1.BENIGN.split() + CONTROLS)))]
    core = [grams(w) for w in sorted(positive) if len(w) <= 9]
    rng = random.Random(90210)
    weights = [0.0] * v1.WIDTH
    bias = 0.0
    # Revisit hard negatives rather than letting easy compounds swamp short words.
    for epoch in range(28):
        if epoch % 4 == 0:
            hard = [g for g in negatives if bias + sum(weights[i] for i in g) > -5]
        rows = [(g, 0) for g in rng.sample(negatives, 5000) + anchors * 3]
        rows.extend((g, 0) for g in rng.sample(hard, min(5000, len(hard))))
        rows.extend((g, 1) for g in positives + core * 4)
        rng.shuffle(rows)
        rate = 0.24 / math.sqrt(1 + epoch)
        for indices, label in rows:
            score = bias + sum(weights[i] for i in indices)
            delta = rate * (label - 1 / (1 + math.exp(-score)))
            bias += delta
            for i in indices:
                weights[i] += delta
    scale = 127 / max(map(abs, weights))
    print(f"Training: {len(positive)} positive, {len(negative)} negative canonical forms")
    # Apply a recall-oriented cutoff only behind a positive prefix gate.
    return (
        [round(w * scale) if abs(w * scale) >= 3 else 0 for w in weights],
        round((math.log(0.25) - bias) * scale),
        positive,
    )


def pack(weights):
    masks, offsets, values = [], [], []
    for start in range(0, len(weights), 64):
        block = weights[start : start + 64]
        offsets.append(len(values))
        masks.append(sum(1 << i for i, v in enumerate(block) if v))
        values.extend(v for v in block if v)
    return masks, offsets, values


def prefix_key(word):
    # Encode at most six run-collapsed letters into 30 bits. Several productive
    # English stems can take an open set of suffixes.
    k = 0
    for ch in next((root for root in PRODUCTIVE if word.startswith(root)), word[:6]):
        k = (k << 5) + (ord(ch) - 96)
    return k


def render():
    lines = ["// Generated by tools/train_lite.py. Never edit frozen model parameters."]
    weights, threshold, positives = fit()
    prefixes = sorted({prefix_key(w) for w in positives})
    roots = sorted(map(prefix_key, PRODUCTIVE))
    lines.append(f"pub(super) const ROOTS: [u32; {len(roots)}] = {roots};")
    size = (len(prefixes) + len(roots)) * 4
    lines.extend(["#[rustfmt::skip]", f"pub(super) static PREFIXES: [u32; {len(prefixes)}] = ["])
    for k in range(0, len(prefixes), 8):
        lines.append("    " + ", ".join(map(str, prefixes[k : k + 8])) + ",")
    lines.append("];")
    for name, (weights, threshold) in zip(("V1", "V2"), (v1.fit(), (weights, threshold))):
        masks, offsets, values = pack(weights)
        size += len(masks) * 10 + len(values)
        lines.append(f"pub(super) const {name}_THRESHOLD: i32 = {threshold};")
        for what, kind, items in [
            ("MASK", "u64", masks),
            ("BASE", "u16", offsets),
            ("VALUE", "i8", values),
        ]:
            lines.extend(
                ["#[rustfmt::skip]", f"pub(super) static {name}_{what}: [{kind}; {len(items)}] = ["]
            )
            width = 5 if kind == "u64" else 18
            for k in range(0, len(items), width):
                lines.append("    " + ", ".join(map(str, items[k : k + width])) + ",")
            lines.append("];")
    print(f"Both tables: {size} bytes")
    if size > v1.WIDTH:
        raise ValueError("Model storage regression")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    content = render()
    if args.check:
        if OUT.read_text() != content:
            raise SystemExit("English Lite model drift")
    else:
        OUT.write_text(content)
