#!/usr/bin/env python3
"""Build the Zhuyin candidate dictionaries bundled with Conime.

Inputs (download once, see README):
  - CC-CEDICT    : https://www.mdbg.net/chinese/export/cedict/cedict_1_0_ts_utf-8_mdbg.txt.gz
  - Unihan       : https://www.unicode.org/Public/UCD/latest/ucd/Unihan.zip
  - Rime essay   : https://github.com/rime/rime-essay (essay.txt, character frequency)

Outputs:
  app/src/main/assets/zhuyin_tc.txt   traditional characters
  app/src/main/assets/zhuyin_sc.txt   simplified characters
  app/src/main/assets/zhuyin_order.txt global character order (by corpus frequency)

File format for the dictionaries:  <bopomofo+tone>\t<char><char><char>...
Tone 1 is unmarked, 2/3/4 use ˊ ˇ ˋ, neutral uses ˙ (appended).

Coverage: CC-CEDICT supplies readings for words (every character in a word is
paired with its syllable) and Unihan's kMandarin / kHanyuPinyin / kXHC1983
supplies readings for characters that never appear in CC-CEDICT.  Every
character with a Mandarin reading is kept, not just the first 48 per syllable.
"""
import gzip
import io
import os
import re
import sys
import unicodedata
from collections import defaultdict

TONE_MARK = {"1": "", "2": "ˊ", "3": "ˇ", "4": "ˋ", "5": "˙"}
TONE_COMBINING = {"\u0304": "1", "\u0301": "2", "\u030c": "3", "\u0300": "4"}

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


def is_cjk(ch):
    cp = ord(ch)
    return (
        0x3400 <= cp <= 0x4DBF
        or 0x4E00 <= cp <= 0x9FFF
        or 0xF900 <= cp <= 0xFAFF
        or 0x20000 <= cp <= 0x323AF
    )


def parse_token(token):
    """Return (plain_pinyin, tone) for a CC-CEDICT or Unihan reading."""
    if not token:
        return None
    token = token.strip().lower()
    # Numeric tone suffix (CC-CEDICT): ji4, lu:4, nv3, ma5.
    m = re.match(r"^([a-zü:ê]+)([1-5])$", token)
    if m:
        plain = m.group(1).replace("u:", "ü").replace("v", "ü")
        return plain, m.group(2)
    # Diacritics (Unihan): jì, lǜ, ê̄, ń.
    decomposed = unicodedata.normalize("NFD", token)
    tone = "5"
    base = []
    for ch in decomposed:
        if ch in TONE_COMBINING:
            tone = TONE_COMBINING[ch]
        elif ch == "\u0308":  # combining diaeresis keeps ü.
            base.append("ü")
        elif ch == "\u0302":  # circumflex on ê.
            base.append("ê")
        elif unicodedata.combining(ch):
            continue
        else:
            base.append(ch)
    plain = "".join(base).replace("u:", "ü").replace("v", "ü")
    return plain, tone


def convert(syllable, tone):
    """Return bopomofo symbols for one pinyin syllable, or None."""
    p = syllable.strip().lower().replace("u:", "ü").replace("v", "ü")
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
            if len(word) == 1 and is_cjk(word):
                try:
                    weights[word] = int(weight)
                except ValueError:
                    pass
    return weights


def load_cedict(path):
    """Yield (traditional, simplified, [(syllable, tone)...]) for one entry."""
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
            tokens = pinyin.split()
            if len(tokens) != len(trad) or len(tokens) != len(simp):
                continue
            readings = []
            ok = True
            for token in tokens:
                parsed = parse_token(token)
                if not parsed:
                    ok = False
                    break
                readings.append(parsed)
            if not ok:
                continue
            yield trad, simp, readings


def load_unihan(path):
    """Yield (character, [(syllable, tone)...]) from Unihan_Readings.txt."""
    fields = {"kMandarin", "kHanyuPinyin", "kXHC1983"}
    with io.open(path, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#") or "\t" not in line:
                continue
            parts = line.rstrip("\n").split("\t")
            if len(parts) != 3:
                continue
            code, field, value = parts
            if field not in fields:
                continue
            try:
                ch = chr(int(code[2:], 16))
            except ValueError:
                continue
            if not is_cjk(ch):
                continue
            readings = []
            if field == "kMandarin":
                raw = value.split()
            else:
                raw = []
                for item in value.split(","):
                    if ":" in item:
                        raw.append(item.rsplit(":", 1)[1])
            for item in raw:
                parsed = parse_token(item)
                if parsed:
                    readings.append(parsed)
            if readings:
                yield ch, readings


def main():
    if len(sys.argv) < 3:
        print("usage: build_zhuyin_dict.py <cedict.txt|.gz> <essay.txt> "
              "[out_dir] [--unihan Unihan_Readings.txt]")
        return 1
    cedict_path, essay_path = sys.argv[1], sys.argv[2]
    args = sys.argv[3:]
    out_dir = os.path.join(os.path.dirname(__file__), "..", "app", "src", "main", "assets")
    unihan_path = None
    i = 0
    while i < len(args):
        if args[i] == "--unihan":
            unihan_path = args[i + 1]
            i += 2
        else:
            out_dir = args[i]
            i += 1
    os.makedirs(out_dir, exist_ok=True)

    weights_tc = load_essay(essay_path)
    weights_sc = dict(weights_tc)

    # Traditional <-> simplified character pairs, also used to share frequency.
    simp_of = {}
    trad_of = {}
    for trad, simp, _ in load_cedict(cedict_path):
        for t, s in zip(trad, simp):
            if t != s and is_cjk(t) and is_cjk(s):
                simp_of.setdefault(t, s)
                trad_of.setdefault(s, t)
    for t, s in simp_of.items():
        if t in weights_tc:
            weights_sc[s] = max(weights_sc.get(s, 0), weights_tc[t])
    for simp, trad in trad_of.items():
        if simp in weights_sc:
            weights_tc[trad] = max(weights_tc.get(trad, 0), weights_sc[simp])

    # Dictionaries: syllable -> {char: weight}
    tc = defaultdict(lambda: defaultdict(int))
    sc = defaultdict(lambda: defaultdict(int))
    failures = defaultdict(int)
    samples = []
    entries = 0
    conversion_failures = 0

    for trad, simp, readings in load_cedict(cedict_path):
        entries += 1
        for index, (syllable, tone) in enumerate(readings):
            key = convert(syllable, tone)
            if key is None:
                failures[syllable] += 1
                conversion_failures += 1
                if len(samples) < 20:
                    samples.append((syllable, tone))
                continue
            t = trad[index]
            s = simp[index]
            if is_cjk(t):
                tc[key][t] = max(tc[key][t], weights_tc.get(t, 0))
            if is_cjk(s):
                sc[key][s] = max(sc[key][s], weights_sc.get(s, 0))

    unihan_chars = 0
    unihan_readings = 0
    if unihan_path:
        for ch, readings in load_unihan(unihan_path):
            unihan_chars += 1
            unihan_readings += len(readings)
            # Traditional-only chars stay out of the simplified list and vice versa.
            only_tc = ch in simp_of and ch not in trad_of
            only_sc = ch in trad_of and ch not in simp_of
            for syllable, tone in readings:
                key = convert(syllable, tone)
                if key is None:
                    failures[syllable] += 1
                    conversion_failures += 1
                    if len(samples) < 20:
                        samples.append((syllable, tone))
                    continue
                if not only_sc:
                    tc[key][ch] = max(tc[key][ch], weights_tc.get(ch, 0))
                if not only_tc:
                    sc[key][ch] = max(sc[key][ch], weights_sc.get(ch, 0))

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

    order = sorted(global_weights, key=lambda c: (-global_weights[c], ord(c)))
    with io.open(os.path.join(out_dir, "zhuyin_order.txt"), "w",
                 encoding="utf-8", newline="\n") as f:
        f.write("".join(order) + "\n")

    def write(mapping, weights, name):
        lines = ["# generated by tools/build_zhuyin_dict.py — do not edit"]
        kept = 0
        max_bin = 0
        bins_over_60 = 0
        for key in sorted(mapping):
            items = sorted(mapping[key].items(),
                           key=lambda kv: (-weights.get(kv[0], 0), ord(kv[0])))
            chars = "".join(ch for ch, _ in items)
            lines.append(key + "\t" + chars)
            kept += len(chars)
            max_bin = max(max_bin, len(chars))
            if len(chars) > 60:
                bins_over_60 += 1
        with io.open(os.path.join(out_dir, name), "w",
                     encoding="utf-8", newline="\n") as f:
            f.write("\n".join(lines) + "\n")
        unique = len({ch for chars in mapping.values() for ch in chars})
        print("%s: %d syllables, %d chars, %d unique, max bin %d, bins >60: %d"
              % (name, len(mapping), kept, unique, max_bin, bins_over_60))

    write(tc, weights_tc, "zhuyin_tc.txt")
    write(sc, weights_sc, "zhuyin_sc.txt")
    print("CC-CEDICT entries: %d, conversion failures: %d"
          % (entries, conversion_failures))
    print("Unihan chars: %d, readings: %d" % (unihan_chars, unihan_readings))
    print("failure samples:", samples)
    print("order:", len(order), "chars")
    return 0


if __name__ == "__main__":
    sys.exit(main())
