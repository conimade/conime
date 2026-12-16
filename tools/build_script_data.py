#!/usr/bin/env python3
"""Build simplified/traditional display sets and conversion maps for Conime.

Inputs:
  - tools/data/STCharacters.txt   OpenCC simplified -> traditional
  - tools/data/TSCharacters.txt   OpenCC traditional -> simplified
  - tools/data/cedict.txt.gz      CC-CEDICT (evidence for dual-use characters)
  - app/src/main/assets/zhuyin_order.txt  character universe

Outputs:
  app/src/main/assets/script_chars.txt  simplified/traditional display sets
  app/src/main/assets/script_s2t.txt    simplified -> traditional output map
  app/src/main/assets/script_t2s.txt    traditional -> simplified output map

Classification rules:
  - An ST key is normally a simplified display character. It stays in the
    traditional set when OpenCC keeps the same glyph in traditional Chinese
    (first value is itself), or when OpenCC lists itself as a secondary
    traditional value and CC-CEDICT has enough same-form evidence (>= 4
    entries) that it is a genuine dual-use character (后/里/干/面/台/只/才/出/
    克/系/范/谷/斗/舍/卷/准/划... rather than an archaic accident like 万/叶/确/
    广/价/适/腊/据). Rare exceptions where OpenCC lists self first despite no
    same-form evidence (吣/硷) are treated as simplified-only.
  - A TS key that changes under traditional -> simplified is traditional-only;
    a TS key that keeps itself is a same-form character kept in both sets.
    When a character is both an ST and a TS key and both mappings change it
    (苧/緼/藴/輼/醖/麽), the TS mapping wins and it is traditional-only.
  - Characters in neither OpenCC key set are neutral and kept in both sets.
    Traditional variants that only show up as OpenCC ST values are
    traditional-only unless they have enough same-form evidence (座/待/薰).
  - Conversion maps take the first OpenCC value when it differs from the key.
    For display characters, if that value is not in the target display set
    (e.g. the rare chain 薴 -> 苧 -> 苎), the map follows values until it
    reaches a character in the target display set. Keys and values are handled
    as Unicode code points, including non-BMP characters such as 𬭶 (U+2CB76)
    -> 𨭆 (U+28A46).
"""
import gzip
import io
import re
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "tools" / "data"
ASSETS = ROOT / "app" / "src" / "main" / "assets"
ST_PATH = DATA / "STCharacters.txt"
TS_PATH = DATA / "TSCharacters.txt"
CEDICT_PATH = DATA / "cedict.txt.gz"
ORDER_PATH = ASSETS / "zhuyin_order.txt"

# Minimum number of CC-CEDICT entries where traditional == simplified for a
# secondary self-form to count as a genuine dual-use character.
DUAL_USE_MIN_SAME = 4


def load_opencc(path):
    mapping = {}
    for raw in path.read_text(encoding="utf-8").splitlines():
        if not raw or raw.startswith("#") or "\t" not in raw:
            continue
        key, values = raw.split("\t", 1)
        values = values.split()
        if len(key) != 1 or not values:
            continue
        mapping[key] = values
    return mapping


def load_cedict_evidence(path):
    same = Counter()
    simplified_side = Counter()
    with gzip.open(path, "rt", encoding="utf-8") as f:
        for line in f:
            if line.startswith("#") or not line.strip():
                continue
            m = re.match(r"^(\S+)\s+(\S+)\s+\[([^\]]+)\]", line)
            if not m:
                continue
            trad, simp, pinyin = m.group(1), m.group(2), m.group(3)
            if len(trad) != len(simp) or len(pinyin.split()) != len(trad):
                continue
            for t, s in zip(trad, simp):
                if t == s:
                    same[t] += 1
                else:
                    simplified_side[s] += 1
    return same, simplified_side


def classify(characters, st, ts, same, simplified_side):
    simplified = set()
    traditional = set()
    st_keys = set(st)
    ts_keys = set(ts)
    st_values = {value for values in st.values() for value in values}

    for ch in characters:
        if ch in st_keys:
            values = st[ch]
            first = values[0]
            if first == ch:
                simplified.add(ch)
                if not (same[ch] == 0 and simplified_side[ch] > 0):
                    traditional.add(ch)
            elif ch in ts_keys and ts[ch][0] != ch:
                # ST treats this glyph as a variant simplified form, but TS
                # explicitly simplifies it away; it belongs to traditional.
                traditional.add(ch)
            else:
                simplified.add(ch)
                if ch in values and same[ch] >= DUAL_USE_MIN_SAME:
                    traditional.add(ch)
        elif ch in ts_keys:
            if ts[ch][0] != ch:
                traditional.add(ch)
            else:
                simplified.add(ch)
                traditional.add(ch)
        elif ch in st_values:
            # Traditional-only variant that OpenCC can produce as an ST value
            # but does not simplify back on its own.
            if same[ch] >= DUAL_USE_MIN_SAME:
                simplified.add(ch)
                traditional.add(ch)
            else:
                traditional.add(ch)
        else:
            simplified.add(ch)
            traditional.add(ch)
    return simplified, traditional


def resolve_target(key, mapping, target_chars):
    target = mapping[key]
    seen = {key}
    while target not in target_chars:
        next_target = mapping.get(target)
        if next_target is None or next_target == target or target in seen:
            break
        seen.add(target)
        target = next_target
    return target


def write_lines(path, lines):
    with io.open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


def main():
    st = load_opencc(ST_PATH)
    ts = load_opencc(TS_PATH)
    same, simplified_side = load_cedict_evidence(CEDICT_PATH)
    characters = set(ORDER_PATH.read_text(encoding="utf-8").strip())

    simplified, traditional = classify(characters, st, ts, same, simplified_side)
    if simplified | traditional != characters:
        missing = characters - simplified - traditional
        raise SystemExit("unclassified characters: %r" % sorted(missing)[:20])

    s2t = {key: values[0] for key, values in st.items() if values[0] != key}
    t2s = {key: values[0] for key, values in ts.items() if values[0] != key}
    for key in s2t:
        if key in simplified:
            s2t[key] = resolve_target(key, s2t, traditional)
    for key in t2s:
        if key in traditional:
            t2s[key] = resolve_target(key, t2s, simplified)

    write_lines(
        ASSETS / "script_chars.txt",
        [
            "# generated by tools/build_script_data.py — do not edit",
            "sc\t" + "".join(sorted(simplified, key=ord)),
            "tc\t" + "".join(sorted(traditional, key=ord)),
        ],
    )
    write_lines(
        ASSETS / "script_s2t.txt",
        ["# generated by tools/build_script_data.py — do not edit"]
        + [key + "\t" + s2t[key] for key in sorted(s2t, key=ord)],
    )
    write_lines(
        ASSETS / "script_t2s.txt",
        ["# generated by tools/build_script_data.py — do not edit"]
        + [key + "\t" + t2s[key] for key in sorted(t2s, key=ord)],
    )

    print(
        "characters: %d, simplified: %d, traditional: %d, both: %d"
        % (
            len(characters),
            len(simplified),
            len(traditional),
            len(simplified & traditional),
        )
    )
    print(
        "s2t entries: %d (%d non-BMP keys), t2s entries: %d (%d non-BMP keys)"
        % (
            len(s2t),
            sum(1 for key in s2t if ord(key) > 0xFFFF),
            len(t2s),
            sum(1 for key in t2s if ord(key) > 0xFFFF),
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
