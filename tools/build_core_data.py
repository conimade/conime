#!/usr/bin/env python3
"""Build the compact binary dictionary used by the native Conime core.

The text assets remain the source of truth and stay readable in the repository.
This script packs them into one mmap-friendly file so the native engine can start
without parsing UTF-8, building Kotlin HashMaps or copying candidate strings.

Output:
  app/src/main/assets/conime_core.bin

Format (little endian):
  header: magic "CNIM", version, section count, reserved
  section table: offset, size, count, reserved (16 bytes each)
  sections:
    char_order          uint32 code points, most frequent first
    syllables           {key_off u32, key_len u16, flags u16, cand_off u32, cand_len u32}
    key_data            uint16 code points (Bopomofo + tones)
    candidate_data      uint32 code points
    script_sc_bmp       uint8[8192] bitset for U+0000..U+FFFF
    script_sc_nonbmp    uint32 code points
    script_tc_bmp       uint8[8192] bitset
    script_tc_nonbmp    uint32 code points
    s2t_pairs           {key u32, value u32}
    t2s_pairs           {key u32, value u32}
    english_meta        {offset u32, length u16, reserved u16}
    english_data        UTF-8 bytes
  Version 2 sections (appended, keeping all v1 sections intact):
    zhuyin_prefixes     {key_off u32, key_len u16, reserved u16}, sorted by key code units
    english_sorted      {word_off u32, word_len u16, rank u16}, sorted by ASCII bytes
    english_prefix      {start u32, end u32}, ranges into english_sorted for 1-3 letter
                        lowercase ASCII prefixes in length-then-base-26 order

Run:
  uv run python tools/build_core_data.py
"""
from __future__ import annotations

import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "app" / "src" / "main" / "assets"
OUT = ASSETS / "conime_core.bin"

MAGIC = b"CNIM"
VERSION = 2
HEADER_SIZE = 16
SECTION_ENTRY_SIZE = 16
ENGLISH_PREFIX_MAX_LEN = 3
ENGLISH_PREFIX_TABLE_SIZE = sum(26**n for n in range(1, ENGLISH_PREFIX_MAX_LEN + 1))

# Keep this order in sync with rust/conime-core/src/lib.rs and the Windows core.
SECTION_NAMES = [
    "char_order",
    "syllables",
    "key_data",
    "candidate_data",
    "script_sc_bmp",
    "script_sc_nonbmp",
    "script_tc_bmp",
    "script_tc_nonbmp",
    "s2t_pairs",
    "t2s_pairs",
    "english_meta",
    "english_data",
    "zhuyin_prefixes",
    "english_sorted",
    "english_prefix",
]


def cps(text: str) -> list[int]:
    return [ord(ch) for ch in text]


def read_lines(name: str) -> list[str]:
    return (ASSETS / name).read_text(encoding="utf-8").splitlines()


def load_zhuyin() -> list[tuple[list[int], list[int]]]:
    entries: list[tuple[list[int], list[int]]] = []
    for raw in read_lines("zhuyin.txt"):
        if not raw or raw.startswith("#") or "\t" not in raw:
            continue
        key, chars = raw.split("\t", 1)
        key_cps = cps(key)
        char_cps = cps(chars)
        if not key_cps or not char_cps:
            continue
        if any(cp > 0xFFFF for cp in key_cps):
            raise SystemExit("syllable key is not BMP: %r" % key)
        entries.append((key_cps, char_cps))
    # Keep the original file order: candidate ranking ties fall back to the
    # order syllables and characters appear in the dictionary, exactly like the
    # Kotlin implementation did.
    return entries


def load_char_order() -> list[int]:
    lines = [line for line in read_lines("zhuyin_order.txt") if line]
    if len(lines) != 1:
        raise SystemExit("zhuyin_order.txt must contain exactly one line")
    order = cps(lines[0])
    if len(order) != len(set(order)):
        raise SystemExit("zhuyin_order.txt contains duplicate characters")
    return order


def load_script_sets() -> tuple[set[int], set[int]]:
    sets: dict[str, set[int]] = {"sc": set(), "tc": set()}
    for raw in read_lines("script_chars.txt"):
        if not raw or raw.startswith("#") or "\t" not in raw:
            continue
        tag, chars = raw.split("\t", 1)
        if tag not in sets:
            continue
        sets[tag].update(cps(chars))
    return sets["sc"], sets["tc"]


def load_pairs(name: str) -> list[tuple[int, int]]:
    pairs: list[tuple[int, int]] = []
    for raw in read_lines(name):
        if not raw or raw.startswith("#") or "\t" not in raw:
            continue
        key, value = raw.split("\t", 1)
        if len(key) != 1 or len(value) != 1:
            continue
        pairs.append((ord(key), ord(value)))
    pairs.sort()
    return pairs


def load_english() -> list[str]:
    return [line for line in read_lines("english_words.txt") if line]


def pack_u32(values: list[int]) -> bytes:
    return struct.pack("<%dI" % len(values), *values)


def pack_u16(values: list[int]) -> bytes:
    return struct.pack("<%dH" % len(values), *values)


def pack_bitset(values: set[int]) -> tuple[bytes, list[int]]:
    bmp = bytearray(8192)
    non_bmp: list[int] = []
    for cp in values:
        if 0 <= cp <= 0xFFFF:
            bmp[cp >> 3] |= 1 << (cp & 7)
        elif 0 <= cp <= 0x10FFFF:
            non_bmp.append(cp)
        else:
            raise SystemExit("invalid code point: %r" % cp)
    non_bmp.sort()
    return bytes(bmp), non_bmp


def build_sections() -> list[tuple[str, bytes, int]]:
    zhuyin = load_zhuyin()
    char_order = load_char_order()
    sc, tc = load_script_sets()
    s2t = load_pairs("script_s2t.txt")
    t2s = load_pairs("script_t2s.txt")
    english = load_english()

    key_data: list[int] = []
    candidate_data: list[int] = []
    syllables = bytearray()
    # Every non-empty prefix of every syllable (including the full syllable) so
    # prefix checks can binary-search one sorted table.
    zhuyin_prefixes: dict[tuple[int, ...], tuple[int, int]] = {}
    for key_cps, chars in zhuyin:
        key_off = len(key_data)
        key_data.extend(key_cps)
        cand_off = len(candidate_data)
        candidate_data.extend(chars)
        if len(key_cps) > 0xFFFF or len(chars) > 0xFFFFFFFF:
            raise SystemExit("syllable too large")
        syllables += struct.pack(
            "<IHHII", key_off, len(key_cps), 0, cand_off, len(chars)
        )
        for prefix_len in range(1, len(key_cps) + 1):
            prefix = tuple(key_cps[:prefix_len])
            if prefix not in zhuyin_prefixes:
                zhuyin_prefixes[prefix] = (key_off, prefix_len)
    zhuyin_prefix_data = bytearray()
    for prefix in sorted(zhuyin_prefixes):
        off, length = zhuyin_prefixes[prefix]
        zhuyin_prefix_data += struct.pack("<IHH", off, length, 0)

    sc_bmp, sc_nonbmp = pack_bitset(sc)
    tc_bmp, tc_nonbmp = pack_bitset(tc)

    english_data = bytearray()
    english_meta = bytearray()
    english_records: list[tuple[bytes, int, int]] = []
    for rank, word in enumerate(english):
        raw = word.encode("utf-8")
        if len(raw) > 0xFFFF:
            raise SystemExit("english word too long: %r" % word)
        if rank > 0xFFFF:
            raise SystemExit("english word rank exceeds u16")
        word_off = len(english_data)
        english_meta += struct.pack("<IHH", word_off, len(raw), 0)
        english_data += raw
        if not raw or any(b < ord("a") or b > ord("z") for b in raw):
            raise SystemExit("english word must be lowercase ASCII: %r" % word)
        english_records.append((raw, word_off, rank))

    english_records.sort(key=lambda item: item[0])
    english_sorted = bytearray()
    for raw, word_off, rank in english_records:
        english_sorted += struct.pack("<IHH", word_off, len(raw), rank)

    prefix_starts = [len(english_records)] * ENGLISH_PREFIX_TABLE_SIZE
    prefix_ends = [0] * ENGLISH_PREFIX_TABLE_SIZE
    for sorted_index, (raw, _, _) in enumerate(english_records):
        for prefix_len in range(1, min(ENGLISH_PREFIX_MAX_LEN, len(raw)) + 1):
            value = 0
            for b in raw[:prefix_len]:
                value = value * 26 + (b - ord("a"))
            offset = sum(26**n for n in range(1, prefix_len))
            slot = offset + value
            if prefix_starts[slot] > sorted_index:
                prefix_starts[slot] = sorted_index
            if prefix_ends[slot] < sorted_index + 1:
                prefix_ends[slot] = sorted_index + 1
    english_prefix = bytearray()
    for slot in range(ENGLISH_PREFIX_TABLE_SIZE):
        start = prefix_starts[slot]
        end = prefix_ends[slot]
        if end < start:
            end = start
        english_prefix += struct.pack("<II", start, end)

    return [
        ("char_order", pack_u32(char_order), len(char_order)),
        ("syllables", bytes(syllables), len(zhuyin)),
        ("key_data", pack_u16(key_data), len(key_data)),
        ("candidate_data", pack_u32(candidate_data), len(candidate_data)),
        ("script_sc_bmp", sc_bmp, len(sc_bmp)),
        ("script_sc_nonbmp", pack_u32(sc_nonbmp), len(sc_nonbmp)),
        ("script_tc_bmp", tc_bmp, len(tc_bmp)),
        ("script_tc_nonbmp", pack_u32(tc_nonbmp), len(tc_nonbmp)),
        ("s2t_pairs", b"".join(struct.pack("<II", k, v) for k, v in s2t), len(s2t)),
        ("t2s_pairs", b"".join(struct.pack("<II", k, v) for k, v in t2s), len(t2s)),
        ("english_meta", bytes(english_meta), len(english)),
        ("english_data", bytes(english_data), len(english_data)),
        ("zhuyin_prefixes", bytes(zhuyin_prefix_data), len(zhuyin_prefixes)),
        ("english_sorted", bytes(english_sorted), len(english_records)),
        ("english_prefix", bytes(english_prefix), ENGLISH_PREFIX_TABLE_SIZE),
    ]


def validate_layout(blob: bytes, sections: list[tuple[str, bytes, int]]) -> None:
    if blob[:4] != MAGIC:
        raise SystemExit("bad magic")
    version, count, _ = struct.unpack_from("<III", blob, 4)
    if version != VERSION or count != len(sections):
        raise SystemExit("header section count/version mismatch")
    table_end = HEADER_SIZE + SECTION_ENTRY_SIZE * count
    if table_end > len(blob):
        raise SystemExit("section table exceeds file")
    for index, (name, data, entry_count) in enumerate(sections):
        offset, size, count_in_table, _ = struct.unpack_from(
            "<IIII", blob, HEADER_SIZE + index * SECTION_ENTRY_SIZE
        )
        if offset % 8 != 0:
            raise SystemExit("section %s offset %d not 8-byte aligned" % (name, offset))
        if size != len(data) or count_in_table != entry_count:
            raise SystemExit("section %s table entry mismatch" % name)
        if offset < table_end or offset + size > len(blob):
            raise SystemExit("section %s range out of bounds" % name)
        if blob[offset : offset + size] != data:
            raise SystemExit("section %s payload mismatch" % name)


def main() -> int:
    sections = build_sections()
    if [name for name, _, _ in sections] != SECTION_NAMES:
        raise SystemExit("section order mismatch")

    table_size = SECTION_ENTRY_SIZE * len(sections)
    offset = HEADER_SIZE + table_size
    payload = bytearray()
    table = bytearray()
    for name, data, count in sections:
        pad = (-offset) % 8
        if pad:
            payload += b"\0" * pad
            offset += pad
        table += struct.pack("<IIII", offset, len(data), count, 0)
        payload += data
        offset += len(data)
        print("%-20s %8d bytes, %8d entries" % (name, len(data), count))

    header = MAGIC + struct.pack("<III", VERSION, len(sections), 0)
    blob = header + bytes(table) + bytes(payload)
    validate_layout(blob, sections)
    OUT.write_bytes(blob)
    print("wrote %s (%d bytes)" % (OUT, OUT.stat().st_size))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
