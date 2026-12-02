"""Translation sidecar. Reads one JSON request per line, writes one reply per line.

    {"pair": "zh_en", "text": "这个村子里已经没有人了。"}
    {"ok": true, "text": "There's no one in this village anymore."}

Models are CTranslate2 packages from the Argos index; no Python ML stack
beyond ctranslate2 and sentencepiece is needed to run them.
"""

import json
import sys
from pathlib import Path

import ctranslate2
import sentencepiece as spm

MODELS = Path(__file__).resolve().parent.parent / "models"


class Pair:
    def __init__(self, name: str) -> None:
        base = next((MODELS / name).glob("*/")).resolve()
        self.sp = spm.SentencePieceProcessor(model_file=str(base / "sentencepiece.model"))
        self.tr = ctranslate2.Translator(
            str(base / "model"), device="cpu", inter_threads=1, intra_threads=2
        )

    def __call__(self, text: str) -> str:
        tokens = self.sp.encode(text, out_type=str)
        out = self.tr.translate_batch([tokens], beam_size=2, max_batch_size=16)
        return self.sp.decode(out[0].hypotheses[0]).replace("▁", " ").strip()


_pairs: dict[str, Pair] = {}


def get(name: str) -> Pair:
    if name not in _pairs:
        _pairs[name] = Pair(name)
    return _pairs[name]


def main() -> None:
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            reply = {"ok": True, "text": get(req["pair"])(req["text"])}
        except Exception as exc:  # a bad request must not kill the loop
            reply = {"ok": False, "error": str(exc)}
        print(json.dumps(reply, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
