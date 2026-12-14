#!/usr/bin/env python3
"""Build the English suggestion list from the google-10000-english corpus.

Usage: build_english_words.py <google-10000-english-usa.txt> [out_dir]
"""
import io
import os
import re
import sys


def main():
    if len(sys.argv) < 2:
        print("usage: build_english_words.py <words.txt> [out_dir]")
        return 1
    src = sys.argv[1]
    out_dir = sys.argv[2] if len(sys.argv) > 2 else os.path.join(
        os.path.dirname(__file__), "..", "app", "src", "main", "assets")
    os.makedirs(out_dir, exist_ok=True)

    seen = set()
    words = []
    with io.open(src, encoding="utf-8", errors="ignore") as f:
        for line in f:
            word = line.strip().lower()
            if not word or word in seen:
                continue
            if len(word) < 2 or len(word) > 24:
                continue
            if not re.match(r"^[a-z][a-z']*$", word):
                continue
            seen.add(word)
            words.append(word)
            if len(words) >= 9000:
                break

    path = os.path.join(out_dir, "english_words.txt")
    with io.open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(words) + "\n")
    print("%s: %d words" % (path, len(words)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
