#pragma once

#include <cstddef>
#include <cstdint>

namespace conime {

constexpr uint32_t kFormatVersion = 1;
constexpr size_t kHeaderSize = 16;
constexpr size_t kSectionEntrySize = 16;
constexpr uint32_t kSectionCount = 12;

// Keep this order in sync with tools/build_core_data.py.
enum SectionId : uint32_t {
    kCharOrder = 0,
    kSyllables,
    kKeyData,
    kCandidateData,
    kScriptScBmp,
    kScriptScNonBmp,
    kScriptTcBmp,
    kScriptTcNonBmp,
    kS2TPairs,
    kT2SPairs,
    kEnglishMeta,
    kEnglishData,
};

struct SectionEntry {
    uint32_t offset;
    uint32_t size;
    uint32_t count;
    uint32_t reserved;
};
static_assert(sizeof(SectionEntry) == 16, "section entry layout");

struct SyllableEntry {
    uint32_t key_off;   // index into key_data (uint16 units)
    uint16_t key_len;
    uint16_t flags;
    uint32_t cand_off;  // index into candidate_data (uint32 code points)
    uint32_t cand_len;
};
static_assert(sizeof(SyllableEntry) == 16, "syllable entry layout");

struct Pair {
    uint32_t key;
    uint32_t value;
};
static_assert(sizeof(Pair) == 8, "pair layout");

struct EnglishEntry {
    uint32_t offset;    // byte offset into english_data
    uint16_t length;    // byte length
    uint16_t reserved;
};
static_assert(sizeof(EnglishEntry) == 8, "english entry layout");

struct Section {
    const uint8_t* data = nullptr;
    uint32_t size = 0;
    uint32_t count = 0;
};

}  // namespace conime
