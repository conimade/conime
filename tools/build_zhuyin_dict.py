#!/usr/bin/env python3
"""Build the Zhuyin candidate dictionaries bundled with Conime.

Inputs (download once, see README):
  - CC-CEDICT   : https://www.mdbg.net/chinese/export/cedict/cedict_1_0_ts_utf-8_mdbg.txt.gz
  - Rime essay  : https://github.com/rime/rime-essay (essay.txt, used for character frequency)

Outputs:
  app/src/main/assets/zhuyin_tc.txt   traditional characters
  app/src/main/assets/zhuyin_sc.txt   simplified characters
  app/src/main/assets/zhuyin_order.txt global character order (by corpus frequency)

File format for the dictionaries:  <bopomofo+tone>\t<char><char><char>...
Tone 1 is unmarked, 2/3/4 use ˊ ˇ ˋ, neutral uses ˙ (appended).
"""
import gzip
import io
import os
import re
import sys
from collections import defaultdict

TONE_MARK = {"1": "", "2": "ˊ", "3": "ˇ", "4": "ˋ", "5": "˙"}

INITIALS = ["zh", "ch", "sh", "b", "p", "m", "f", "d", "t", "n", "l",
            "g", "k", "h", "j", "q", "x", "r", "z", "c", "s"]
INITIAL_ZHUYIN = {
    "b": "ㄅ", "p": "ㄆ", "m": "ㄇ", "f": "ㄈ", "d": "ㄉ", "t": "ㄊ", "n": "ㄋ",
    "l": "ㄌ", "g": "ㄍ", "k": "ㄎ", "h": "ㄏ", "j": "ㄐ", "q": "ㄑ", "x": "ㄒ",
    "zh": "ㄓ", "ch": "ㄔ", "sh": "ㄕ", "r": "ㄖ", "z": "ㄗ", "c": "ㄘ", "s": "ㄙ",
}

FINALS = {
    "a": "ㄚ", "o": "ㄛ", "e": "ㄜ", "ê": "ㄝ", "ai": "ㄞ", "ei": "ㄟ",
    "ao": "ㄠ", "ou": "ㄡ", "an": "ㄢ", "en": "ㄣ", "ang": "ㄤ", "eng": "ㄥ",
    "er": "ㄦ", "i": "ㄧ", "ia": "ㄧㄚ", "io": "ㄧㄛ", "ie": "ㄧㄝ",
    "iao": "ㄧㄠ", "iu": "ㄧㄡ", "iou": "ㄧㄡ", "ian": "ㄧㄢ", "in": "ㄧㄣ",
    "iang": "ㄧㄤ", "ing": "ㄧㄥ", "iong": "ㄩㄥ",
    "u": "ㄨ", "ua": "ㄨㄚ", "uo": "ㄨㄛ", "uai": "ㄨㄞ", "ui": "ㄨㄟ",
    "uei": "ㄨㄟ", "uan": "ㄨㄢ", "un": "ㄨㄣ", "uen": "ㄨㄣ", "uang": "ㄨㄤ",
    "ong": "ㄨㄥ", "ueng": "ㄨㄥ",
    "ü": "ㄩ", "üe": "ㄩㄝ", "üan": "ㄩㄢ", "ün": "ㄩㄣ",
}

ZERO_INITIAL = {
    # y-
    "yi": "i", "ya": "ia", "ye": "ie", "yao": "iao", "you": "iou",
    "yan": "ian", "yin": "in", "yang": "iang", "ying": "ing", "yong": "iong",
    "yu": "ü", "yue": "üe", "yuan": "üan", "yun": "ün", "yo": "io",
    # w-
    "wu": "u", "wa": "ua", "wo": "uo", "wai": "uai", "wei": "uei",
    "wan": "uan", "wen": "uen", "wang": "uang", "weng": "ueng",
}

APICAL_INITIALS = {"zh", "ch", "sh", "r", "z", "c", "s"}


def convert(syllable, tone):
    """Return bopomofo symbols for one pinyin syllable, or None."""
    p = syllable.strip().lower().replace("u:", "ü").replace("v", "ü")
    p = p.replace("ê", "ê")
    if not p or p in {"r", "hm", "hng", "m", "n", "ng"}:
        return None
    if tone not in TONE_MARK:
        return None

    # Zero-initial syllables written with y/w.
    if p in ZERO_INITIAL:
        final = ZERO_INITIAL[p]
        symbols = FINALS.get(final)
        return symbols + TONE_MARK[tone] if symbols else None
    if p.startswith("y") or p.startswith("w"):
        return None

    initial = ""
    rest = p
    for candidate in INITIALS:
        if p.startswith(candidate):
            initial = candidate
            rest = p[len(candidate):]
            break

    if initial in APICAL_INITIALS and rest == "i":
        return INITIAL_ZHUYIN[initial] + TONE_MARK[tone]
    if initial in {"j", "q", "x"}:
        if rest.startswith("u"):
            rest = "ü" + rest[1:]
    elif initial == "":
        pass

    final = FINALS.get(rest)
    if final is None:
        return None
    return INITIAL_ZHUYIN.get(initial, "") + final + TONE_MARK[tone]


def load_essay(path):
    weights = {}
    with io.open(path, encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\n")
            if not line:
                continue
            parts = line.split("\t")
            if len(parts) != 2:
                continue
            word, weight = parts
            if len(word) == 1:
                try:
                    weights[word] = int(weight)
                except ValueError:
                    pass
    return weights


def load_cedict(path):
    """Yield (traditional_char, simplified_char, pinyin_syllable, tone)."""
    if path.endswith(".gz"):
        f = gzip.open(path, "rt", encoding="utf-8")
    else:
        f = io.open(path, encoding="utf-8")
    with f:
        for line in f:
            if line.startswith("#") or not line.strip():
                continue
            m = re.match(r"^(\S+)\s+(\S+)\s+\[([^\]]+)\]", line)
            if not m:
                continue
            trad, simp, pinyin = m.group(1), m.group(2), m.group(3)
            if len(trad) != 1 or len(simp) != 1:
                continue
            tokens = pinyin.split()
            if len(tokens) != 1:
                continue
            token = tokens[0]
            tm = re.match(r"^([a-zA-Zü:ê]+)([1-5])$", token)
            if not tm:
                continue
            yield trad, simp, tm.group(1), tm.group(2)


def main():
    if len(sys.argv) < 3:
        print("usage: build_zhuyin_dict.py <cedict.txt|.gz> <essay.txt> [out_dir]")
        return 1
    cedict_path, essay_path = sys.argv[1], sys.argv[2]
    out_dir = sys.argv[3] if len(sys.argv) > 3 else os.path.join(
        os.path.dirname(__file__), "..", "app", "src", "main", "assets")
    os.makedirs(out_dir, exist_ok=True)

    weights = load_essay(essay_path)
    # Dictionaries: syllables -> {char: weight}
    tc = defaultdict(lambda: defaultdict(int))
    sc = defaultdict(lambda: defaultdict(int))
    failures = defaultdict(int)
    samples = []
    count = 0

    for trad, simp, syllable, tone in load_cedict(cedict_path):
        count += 1
        key = convert(syllable, tone)
        if key is None:
            failures[syllable] += 1
            if len(samples) < 20:
                samples.append((syllable, tone))
            continue
        tc[key][trad] = max(tc[key][trad], weights.get(trad, 0))
        sc[key][simp] = max(sc[key][simp], weights.get(simp, 0))

    if not tc:
        print("No entries produced; aborting.")
        return 2

    # Global character order by corpus frequency (used to merge candidates that
    # come from different tone/syllable bins).
    global_weights = {}
    for mapping in (tc, sc):
        for chars in mapping.values():
            for ch, w in chars.items():
                global_weights[ch] = max(global_weights.get(ch, 0), w)

    order = sorted(global_weights, key=lambda c: (-global_weights[c], c))
    with io.open(os.path.join(out_dir, "zhuyin_order.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("".join(order) + "\n")

    def write(mapping, name):
        lines = ["# generated by tools/build_zhuyin_dict.py — do not edit"]
        kept = 0
        for key in sorted(mapping):
            items = sorted(mapping[key].items(), key=lambda kv: (-kv[1], kv[0]))
            chars = "".join(ch for ch, _ in items[:48])
            lines.append(key + "\t" + chars)
            kept += len(chars)
        with io.open(os.path.join(out_dir, name), "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(lines) + "\n")
        print("%s: %d syllables, %d chars" % (name, len(mapping), kept))

    write(tc, "zhuyin_tc.txt")
    write(sc, "zhuyin_sc.txt")
    print("entries: %d, conversion failures: %d" % (count, sum(failures.values())))
    print("failure samples:", samples)
    print("order:", len(order), "chars")
    return 0


if __name__ == "__main__":
    sys.exit(main())
