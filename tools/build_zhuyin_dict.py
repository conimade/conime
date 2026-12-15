#!/usr/bin/env python3
"""Build the Zhuyin candidate dictionary bundled with Conime.

Inputs (download once, see README):
  - CC-CEDICT    : https://www.mdbg.net/chinese/export/cedict/cedict_1_0_ts_utf-8_mdbg.txt.gz
  - pinyin-data  : https://github.com/mozillazg/pinyin-data (pinyin.txt, one line per code point)
  - Rime essay   : https://github.com/rime/rime-essay (essay.txt, character frequency)
  - Modern char frequency (optional): 现代汉语汉字频率表.csv, see README

Outputs:
  app/src/main/assets/zhuyin.txt       syllable+tone -> characters
  app/src/main/assets/zhuyin_order.txt global character order

File format:  <bopomofo+tone>\t<char><char><char>...
Tone 1 is unmarked, 2/3/4 use ˊ ˇ ˋ, neutral uses ˙ (appended).

Ranking: when the modern frequency table is provided, characters it covers are
ordered by that modern count; characters it does not cover fall back to the
Rime essay corpus. Simplified and traditional twins share the same evidence so
either script ranks the same. Nothing is truncated per syllable.
"""
import csv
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
    "yi": "i", "ya": "ia", "ye": "ie", "yao": "iao", "you": "iou",
    "yan": "ian", "yin": "in", "yang": "iang", "ying": "ing", "yong": "iong",
    "yu": "ü", "yue": "üe", "yuan": "üan", "yun": "ün", "yo": "io",
    "wu": "u", "wa": "ua", "wo": "uo", "wai": "uai", "wei": "uei",
    "wan": "uan", "wen": "uen", "wang": "uang", "weng": "ueng",
}

APICAL_INITIALS = {"zh", "ch", "sh", "r", "z", "c", "s"}


def is_cjk(ch):
    cp = ord(ch)
    return (
        0x3007 == cp
        or 0x3400 <= cp <= 0x4DBF
        or 0x4E00 <= cp <= 0x9FFF
        or 0xF900 <= cp <= 0xFAFF
        or 0x20000 <= cp <= 0x323AF
    )


def encodable(ch, codec):
    try:
        ch.encode(codec)
        return True
    except UnicodeEncodeError:
        return False


def script_rank(ch):
    """0 = simplified (GBK), 1 = traditional only (Big5), 2 = neither.

    Simplified characters are listed before traditional ones at equal frequency,
    which is what the candidate bar shows first.
    """
    if encodable(ch, "gbk"):
        return 0
    if encodable(ch, "big5"):
        return 1
    return 2


def parse_token(token):
    """Return (plain_pinyin, tone) for a CC-CEDICT or pinyin-data reading."""
    if not token:
        return None
    token = token.strip().lower()
    m = re.match(r"^([a-zü:ê]+)([1-5])$", token)
    if m:
        plain = m.group(1).replace("u:", "ü").replace("v", "ü")
        return plain, m.group(2)
    decomposed = unicodedata.normalize("NFD", token)
    tone = "5"
    base = []
    for ch in decomposed:
        if ch in TONE_COMBINING:
            tone = TONE_COMBINING[ch]
        elif ch == "\u0308":
            # ü decomposes into u + diaeresis: fold it back instead of appending.
            if base and base[-1] in ("u", "U"):
                base[-1] = "ü"
            else:
                base.append("ü")
        elif ch == "\u0302":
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

    if p in ZERO_INITIAL:
        symbols = FINALS.get(ZERO_INITIAL[p])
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
    if initial in {"j", "q", "x"} and rest.startswith("u"):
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


def load_char_freq(path):
    """Load 现代汉语汉字频率表 (char,count) rows: modern corpus frequency.

    The file is a CSV with a 汉字 column and an 出现次数 column; other columns are
    ignored so exports that add pinyin/HSK notes still work.
    """
    counts = {}
    with io.open(path, encoding="utf-8-sig") as f:
        for row in csv.DictReader(f):
            ch = row.get("汉字", "")
            if len(ch) != 1 or not is_cjk(ch):
                continue
            try:
                counts[ch] = int(row.get("出现次数", ""))
            except ValueError:
                pass
    return counts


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


def load_pinyin_data(path):
    """Yield (character, [(syllable, tone)...]) from mozillazg/pinyin-data."""
    pattern = re.compile(r"^U\+([0-9A-Fa-f]+):\s*([^#]*)")
    with io.open(path, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#"):
                continue
            m = pattern.match(line)
            if not m:
                continue
            try:
                ch = chr(int(m.group(1), 16))
            except ValueError:
                continue
            if not is_cjk(ch):
                continue
            readings = []
            for item in m.group(2).split(","):
                parsed = parse_token(item)
                if parsed:
                    readings.append(parsed)
            if readings:
                yield ch, readings


def main():
    if len(sys.argv) < 4:
        print("usage: build_zhuyin_dict.py <cedict.txt|.gz> <essay.txt> <pinyin.txt> "
              "[charfreq.csv] [out_dir]")
        return 1
    cedict_path, essay_path, pinyin_path = sys.argv[1], sys.argv[2], sys.argv[3]
    charfreq_path = None
    out_dir = os.path.join(os.path.dirname(__file__), "..", "app", "src", "main", "assets")
    for extra in sys.argv[4:]:
        if extra.lower().endswith(".csv"):
            charfreq_path = extra
        else:
            out_dir = extra
    os.makedirs(out_dir, exist_ok=True)

    weights = load_essay(essay_path)
    modern = load_char_freq(charfreq_path) if charfreq_path else {}

    # Share frequency between a character and its simplified/traditional twin so
    # both forms rank together.
    simp_of = {}
    trad_of = {}
    for trad, simp, _ in load_cedict(cedict_path):
        for t, s in zip(trad, simp):
            if t != s and is_cjk(t) and is_cjk(s):
                simp_of.setdefault(t, s)
                trad_of.setdefault(s, t)
    for t, s in simp_of.items():
        if t in weights:
            weights[s] = max(weights.get(s, 0), weights[t])
    for s, t in trad_of.items():
        if s in weights:
            weights[t] = max(weights.get(t, 0), weights[s])

    # The modern corpus only lists the forms actually used today, so its counts
    # are copied to the missing twin instead of taking the maximum: 鸡 has an
    # explicit 0 in the traditional corpus and must inherit 雞's evidence.
    for t, s in simp_of.items():
        if t in modern and s not in modern:
            modern[s] = modern[t]
    for s, t in trad_of.items():
        if s in modern and t not in modern:
            modern[t] = modern[s]

    # syllable+tone -> {char: weight}
    bins = defaultdict(lambda: defaultdict(int))
    chars = set()
    failures = defaultdict(int)
    samples = []
    entries = 0
    conversion_failures = 0

    def add(ch, syllable, tone):
        key = convert(syllable, tone)
        if key is None:
            failures[syllable] += 1
            return False
        if is_cjk(ch):
            bins[key][ch] = max(bins[key][ch], weights.get(ch, 0))
            chars.add(ch)
        return True

    for trad, simp, readings in load_cedict(cedict_path):
        entries += 1
        for index, (syllable, tone) in enumerate(readings):
            if not add(trad[index], syllable, tone) and len(samples) < 20:
                samples.append((syllable, tone))
            if not add(simp[index], syllable, tone) and len(samples) < 20:
                samples.append((syllable, tone))

    pinyin_chars = 0
    pinyin_readings = 0
    for ch, readings in load_pinyin_data(pinyin_path):
        pinyin_chars += 1
        for syllable, tone in readings:
            if convert(syllable, tone) is None:
                failures[syllable] += 1
                conversion_failures += 1
                continue
            pinyin_readings += 1
            if is_cjk(ch):
                bins[convert(syllable, tone)][ch] = max(
                    bins[convert(syllable, tone)].get(ch, 0), weights.get(ch, 0)
                )
                chars.add(ch)

    if not bins:
        print("No entries produced; aborting.")
        return 2

    def sort_key(ch, weight):
        # Characters covered by the modern corpus come first, ordered by their
        # modern frequency; everything else keeps the essay-corpus ranking.
        if ch in modern:
            return (0, -modern[ch], script_rank(ch), ord(ch))
        return (1, -weight, script_rank(ch), ord(ch))

    # Global ordering used to merge candidates coming from several tone bins.
    order = sorted(chars, key=lambda c: sort_key(c, weights.get(c, 0)))
    with io.open(os.path.join(out_dir, "zhuyin_order.txt"), "w",
                 encoding="utf-8", newline="\n") as f:
        f.write("".join(order) + "\n")

    lines = ["# generated by tools/build_zhuyin_dict.py — do not edit"]
    total = 0
    for key in sorted(bins):
        items = sorted(bins[key].items(), key=lambda kv: sort_key(kv[0], kv[1]))
        text = "".join(ch for ch, _ in items)
        lines.append(key + "\t" + text)
        total += len(text)
    with io.open(os.path.join(out_dir, "zhuyin.txt"), "w",
                 encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")

    print("syllables: %d, entries: %d, unique chars: %d" % (len(bins), total, len(chars)))
    print("CC-CEDICT entries: %d, pinyin-data chars: %d, readings: %d"
          % (entries, pinyin_chars, pinyin_readings))
    print("conversion failures: %d" % (conversion_failures))
    print("failure samples:", samples)
    print("largest bins:",
          [(k, len(v)) for k, v in sorted(bins.items(), key=lambda kv: -len(kv[1]))[:5]])
    return 0


if __name__ == "__main__":
    sys.exit(main())
