"""Run StreamLeakBench with verified byte boundaries from a local tokenizer.json."""

import hashlib
import json
import subprocess
import sys
from pathlib import Path


def main():
    from tokenizers import Tokenizer

    path = Path(sys.argv[1])
    runner = Path("target/release/examples/stream_leak_bench")
    text = subprocess.check_output([runner, "--sample"]).decode("ascii")
    tok = Tokenizer.from_file(str(path))
    ids = tok.encode(text, add_special_tokens=False).ids
    parts = [tok.decode([i], skip_special_tokens=False) for i in ids]
    if any(not part for part in parts) or "".join(parts) != text:
        raise SystemExit("Tokenizer did not preserve the complete ASCII sample")
    from itertools import accumulate

    print(
        json.dumps(
            {"tokenizerSha256": hashlib.sha256(path.read_bytes()).hexdigest(), "tokens": len(ids)}
        ),
        flush=True,
    )
    subprocess.run([runner, json.dumps(list(accumulate(map(len, parts))))], check=True)


if __name__ == "__main__":
    main()
