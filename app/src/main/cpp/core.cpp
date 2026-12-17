#include "core.h"

#include <algorithm>
#include <cstring>
#include <limits>

#if defined(__aarch64__)
#include <arm_neon.h>
#endif

namespace conime {
namespace {

constexpr uint32_t kMagic = 0x4D494E43u;  // "CNIM" little endian
constexpr int32_t kUnknownRank = 100000;
constexpr uint16_t kNoRank = 0xFFFF;
constexpr size_t kScriptBitsetBytes = 8192;

inline bool IsTone(char16_t value) {
    return value == u'\u02CA' || value == u'\u02C7' || value == u'\u02CB' ||
           value == u'\u02D9';
}

// Compares n UTF-16 units. NEON compares eight units per instruction; the
// dictionaries are tiny, but this also runs for every key on every keystroke.
inline bool PrefixMatch(const char16_t* text, const char16_t* prefix, size_t length) {
#if defined(__aarch64__)
    size_t index = 0;
    for (; index + 8 <= length; index += 8) {
        const uint16x8_t a = vld1q_u16(reinterpret_cast<const uint16_t*>(text + index));
        const uint16x8_t b = vld1q_u16(reinterpret_cast<const uint16_t*>(prefix + index));
        if (vminvq_u16(vceqq_u16(a, b)) != 0xFFFFu) return false;
    }
    for (; index < length; ++index) {
        if (text[index] != prefix[index]) return false;
    }
    return true;
#else
    for (size_t index = 0; index < length; ++index) {
        if (text[index] != prefix[index]) return false;
    }
    return true;
#endif
}

// ASCII prefix compare, sixteen bytes at a time. Words and the prefix are
// already lowercased by the caller.
inline bool AsciiPrefixMatch(const char* word, const char* prefix, size_t length) {
#if defined(__aarch64__)
    size_t index = 0;
    for (; index + 16 <= length; index += 16) {
        const uint8x16_t a = vld1q_u8(reinterpret_cast<const uint8_t*>(word + index));
        const uint8x16_t b = vld1q_u8(reinterpret_cast<const uint8_t*>(prefix + index));
        if (vminvq_u8(vceqq_u8(a, b)) != 0xFFu) return false;
    }
    for (; index < length; ++index) {
        if (word[index] != prefix[index]) return false;
    }
    return true;
#else
    for (size_t index = 0; index < length; ++index) {
        if (word[index] != prefix[index]) return false;
    }
    return true;
#endif
}

inline void AppendUtf16(uint32_t code_point, std::u16string* out) {
    if (code_point <= 0xFFFF) {
        out->push_back(static_cast<char16_t>(code_point));
        return;
    }
    code_point -= 0x10000;
    out->push_back(static_cast<char16_t>(0xD800 + (code_point >> 10)));
    out->push_back(static_cast<char16_t>(0xDC00 + (code_point & 0x3FF)));
}

}  // namespace

std::unique_ptr<Core> Core::Create(const uint8_t* data, size_t size) {
    auto core = std::unique_ptr<Core>(new Core());
    if (!core->Load(data, size)) return nullptr;
    return core;
}

bool Core::Load(const uint8_t* data, size_t size) {
    if (data == nullptr || size < kHeaderSize) return false;

    uint32_t magic = 0;
    uint32_t version = 0;
    uint32_t count = 0;
    uint32_t reserved = 0;
    std::memcpy(&magic, data, 4);
    std::memcpy(&version, data + 4, 4);
    std::memcpy(&count, data + 8, 4);
    std::memcpy(&reserved, data + 12, 4);
    (void)reserved;
    if (magic != kMagic || version != kFormatVersion || count != kSectionCount) {
        return false;
    }

    const size_t table_end = kHeaderSize + size_t(count) * kSectionEntrySize;
    if (table_end > size) return false;

    base_ = data;
    size_ = size;

    for (uint32_t index = 0; index < count; ++index) {
        SectionEntry entry{};
        std::memcpy(&entry, data + kHeaderSize + size_t(index) * kSectionEntrySize,
                    sizeof(entry));
        if (entry.offset > size || entry.size > size - entry.offset) return false;
        sections_[index].data = data + entry.offset;
        sections_[index].size = entry.size;
        sections_[index].count = entry.count;
    }

    const Section& char_order = sections_[kCharOrder];
    const Section& syllables = sections_[kSyllables];
    const Section& key_data = sections_[kKeyData];
    const Section& candidate_data = sections_[kCandidateData];
    const Section& sc_bmp = sections_[kScriptScBmp];
    const Section& sc_non_bmp = sections_[kScriptScNonBmp];
    const Section& tc_bmp = sections_[kScriptTcBmp];
    const Section& tc_non_bmp = sections_[kScriptTcNonBmp];
    const Section& s2t = sections_[kS2TPairs];
    const Section& t2s = sections_[kT2SPairs];
    const Section& english_meta = sections_[kEnglishMeta];
    const Section& english_data = sections_[kEnglishData];

    if (char_order.size != size_t(char_order.count) * 4) return false;
    if (syllables.size != size_t(syllables.count) * sizeof(SyllableEntry)) return false;
    if (key_data.size != size_t(key_data.count) * 2) return false;
    if (candidate_data.size != size_t(candidate_data.count) * 4) return false;
    if (sc_bmp.size < kScriptBitsetBytes || tc_bmp.size < kScriptBitsetBytes) return false;
    if (sc_non_bmp.size != size_t(sc_non_bmp.count) * 4) return false;
    if (tc_non_bmp.size != size_t(tc_non_bmp.count) * 4) return false;
    if (s2t.size != size_t(s2t.count) * sizeof(Pair)) return false;
    if (t2s.size != size_t(t2s.count) * sizeof(Pair)) return false;
    if (english_meta.size != size_t(english_meta.count) * sizeof(EnglishEntry)) return false;
    (void)english_data;

    // Validate every dictionary entry once so hot lookups never need bounds
    // checks and a corrupt asset can never read outside the mapping.
    const auto* entries = reinterpret_cast<const SyllableEntry*>(syllables.data);
    for (uint32_t index = 0; index < syllables.count; ++index) {
        const SyllableEntry& entry = entries[index];
        if (uint64_t(entry.key_off) + entry.key_len > key_data.count) return false;
        if (uint64_t(entry.cand_off) + entry.cand_len > candidate_data.count) return false;
    }
    const auto* english_entries = reinterpret_cast<const EnglishEntry*>(english_meta.data);
    for (uint32_t index = 0; index < english_meta.count; ++index) {
        const EnglishEntry& entry = english_entries[index];
        if (uint64_t(entry.offset) + entry.length > english_data.size) return false;
    }

    rank_bmp_.assign(65536, kNoRank);
    const auto* order = reinterpret_cast<const uint32_t*>(char_order.data);
    for (uint32_t index = 0; index < char_order.count; ++index) {
        const uint32_t code_point = order[index];
        const uint16_t rank = index < kNoRank ? static_cast<uint16_t>(index) : kNoRank;
        if (code_point <= 0xFFFF) {
            rank_bmp_[code_point] = rank;
        } else {
            rank_non_bmp_.emplace_back(code_point, rank);
        }
    }
    std::sort(rank_non_bmp_.begin(), rank_non_bmp_.end(),
              [](const std::pair<uint32_t, uint16_t>& left,
                 const std::pair<uint32_t, uint16_t>& right) {
                  return left.first < right.first;
              });

    valid_ = true;
    return true;
}

bool Core::ReadSection(uint32_t id, size_t align, Section* out) const {
    if (id >= kSectionCount || out == nullptr) return false;
    const Section& section = sections_[id];
    if (align > 1 && (reinterpret_cast<uintptr_t>(section.data) % align) != 0) return false;
    *out = section;
    return true;
}

const char16_t* Core::KeyPtr(uint32_t offset) const {
    return reinterpret_cast<const char16_t*>(sections_[kKeyData].data + size_t(offset) * 2);
}

const uint32_t* Core::CandidatePtr(uint32_t offset) const {
    return reinterpret_cast<const uint32_t*>(sections_[kCandidateData].data +
                                             size_t(offset) * 4);
}

int32_t Core::RankOf(uint32_t code_point) const {
    if (code_point <= 0xFFFF) {
        const uint16_t rank = rank_bmp_[code_point];
        return rank == kNoRank ? kUnknownRank : int32_t(rank);
    }
    const auto it = std::lower_bound(
        rank_non_bmp_.begin(), rank_non_bmp_.end(), code_point,
        [](const std::pair<uint32_t, uint16_t>& item, uint32_t value) {
            return item.first < value;
        });
    if (it != rank_non_bmp_.end() && it->first == code_point) {
        return it->second == kNoRank ? kUnknownRank : int32_t(it->second);
    }
    return kUnknownRank;
}

bool Core::IsDisplay(uint32_t code_point, bool traditional) const {
    const Section& bmp = sections_[traditional ? kScriptTcBmp : kScriptScBmp];
    if (code_point <= 0xFFFF) {
        const uint8_t byte = bmp.data[code_point >> 3];
        return ((byte >> (code_point & 7)) & 1u) != 0;
    }
    const Section& sparse = sections_[traditional ? kScriptTcNonBmp : kScriptScNonBmp];
    const auto* values = reinterpret_cast<const uint32_t*>(sparse.data);
    return std::binary_search(values, values + sparse.count, code_point);
}

std::u16string Core::TrimTones(const std::u16string& text) {
    size_t end = text.size();
    while (end > 0 && IsTone(text[end - 1])) --end;
    return text.substr(0, end);
}

std::vector<uint32_t> Core::Candidates(const std::u16string& prefix,
                                       bool traditional) const {
    std::vector<uint32_t> result;
    if (!valid_ || prefix.empty()) return result;

    const char16_t* typed = prefix.data();
    const size_t typed_length = prefix.size();
    const std::u16string symbols = TrimTones(prefix);

    const LearnedEntry* learned = nullptr;
    if (learning_enabled_) {
        const auto it = learned_.find(symbols);
        if (it != learned_.end() && !it->second.chars.empty()) learned = &it->second;
    }

    struct Score {
        int32_t value;
        uint32_t sequence;
    };
    std::unordered_map<uint32_t, Score> exact;
    std::unordered_map<uint32_t, Score> extended;
    exact.reserve(2048);
    extended.reserve(2048);
    uint32_t sequence = 0;

    const auto add = [&sequence](std::unordered_map<uint32_t, Score>& target,
                                 uint32_t code_point, int32_t score) {
        const auto found = target.find(code_point);
        if (found == target.end()) {
            target.emplace(code_point, Score{score, sequence++});
        } else if (score < found->second.value) {
            // Keep the original insertion order, matching a LinkedHashMap.
            found->second.value = score;
        }
    };

    const auto* entries =
        reinterpret_cast<const SyllableEntry*>(sections_[kSyllables].data);
    const uint32_t entry_count = sections_[kSyllables].count;
    for (uint32_t index = 0; index < entry_count; ++index) {
        const SyllableEntry& entry = entries[index];
        if (entry.key_len < typed_length) continue;
        const char16_t* key = KeyPtr(entry.key_off);
        if (!PrefixMatch(key, typed, typed_length)) continue;

        bool only_tones = true;
        for (uint32_t unit = static_cast<uint32_t>(typed_length); unit < entry.key_len;
             ++unit) {
            if (!IsTone(key[unit])) {
                only_tones = false;
                break;
            }
        }

        auto& target = only_tones ? exact : extended;
        const uint32_t* chars = CandidatePtr(entry.cand_off);
        for (uint32_t unit = 0; unit < entry.cand_len; ++unit) {
            const uint32_t code_point = chars[unit];
            if (!IsDisplay(code_point, traditional)) continue;
            int32_t score = kUnknownRank;
            if (learned != nullptr) {
                for (size_t learned_index = 0; learned_index < learned->chars.size();
                     ++learned_index) {
                    if (learned->chars[learned_index] == code_point) {
                        score = -1000 + int32_t(learned_index);
                        break;
                    }
                }
                if (score == kUnknownRank) score = RankOf(code_point);
            } else {
                score = RankOf(code_point);
            }
            add(target, code_point, score);
        }
    }

    auto& chosen = exact.empty() ? extended : exact;
    std::vector<std::pair<uint32_t, Score>> items(chosen.begin(), chosen.end());
    std::sort(items.begin(), items.end(),
              [](const std::pair<uint32_t, Score>& left,
                 const std::pair<uint32_t, Score>& right) {
                  if (left.second.value != right.second.value) {
                      return left.second.value < right.second.value;
                  }
                  return left.second.sequence < right.second.sequence;
              });
    result.reserve(items.size());
    for (const auto& item : items) result.push_back(item.first);
    return result;
}

std::vector<uint32_t> Core::AllCandidates() const {
    std::vector<uint32_t> result;
    if (!valid_) return result;
    const Section& data = sections_[kCandidateData];
    const auto* values = reinterpret_cast<const uint32_t*>(data.data);
    result.assign(values, values + data.count);
    return result;
}

bool Core::IsPrefix(const std::u16string& prefix) const {
    if (!valid_ || prefix.empty()) return false;
    const auto* entries =
        reinterpret_cast<const SyllableEntry*>(sections_[kSyllables].data);
    const uint32_t entry_count = sections_[kSyllables].count;
    for (uint32_t index = 0; index < entry_count; ++index) {
        const SyllableEntry& entry = entries[index];
        if (entry.key_len < prefix.size()) continue;
        if (PrefixMatch(KeyPtr(entry.key_off), prefix.data(), prefix.size())) {
            return true;
        }
    }
    return false;
}

bool Core::FindPair(const Section& pairs, uint32_t code_point, uint32_t* value) const {
    const auto* begin = reinterpret_cast<const Pair*>(pairs.data);
    const auto* end = begin + pairs.count;
    const auto it = std::lower_bound(
        begin, end, code_point,
        [](const Pair& pair, uint32_t target) { return pair.key < target; });
    if (it == end || it->key != code_point) return false;
    *value = it->value;
    return true;
}

bool Core::ToOutput(const std::u16string& text, int direction,
                    std::u16string* out) const {
    if (out == nullptr) return false;
    out->clear();
    if (!valid_ || text.empty() || (direction != 1 && direction != 2)) {
        out->assign(text);
        return false;
    }

    const Section& pairs = sections_[direction == 1 ? kS2TPairs : kT2SPairs];
    out->reserve(text.size());
    bool changed = false;
    for (size_t index = 0; index < text.size();) {
        uint32_t code_point = text[index];
        size_t units = 1;
        if (code_point >= 0xD800 && code_point <= 0xDBFF && index + 1 < text.size()) {
            const uint32_t low = text[index + 1];
            if (low >= 0xDC00 && low <= 0xDFFF) {
                code_point = 0x10000 + ((code_point - 0xD800) << 10) + (low - 0xDC00);
                units = 2;
            }
        }
        uint32_t mapped = 0;
        if (FindPair(pairs, code_point, &mapped)) {
            AppendUtf16(mapped, out);
            changed = true;
        } else {
            out->append(text, index, units);
        }
        index += units;
    }
    if (!changed) out->assign(text);
    return changed;
}

void Core::SetLearned(const std::u16string& key, const std::u16string& chars) {
    LearnedEntry entry;
    for (size_t index = 0; index < chars.size();) {
        uint32_t code_point = chars[index];
        size_t units = 1;
        if (code_point >= 0xD800 && code_point <= 0xDBFF && index + 1 < chars.size()) {
            const uint32_t low = chars[index + 1];
            if (low >= 0xDC00 && low <= 0xDFFF) {
                code_point = 0x10000 + ((code_point - 0xD800) << 10) + (low - 0xDC00);
                units = 2;
            }
        }
        entry.chars.push_back(code_point);
        index += units;
    }
    if (entry.chars.empty()) {
        learned_.erase(key);
    } else {
        learned_[key] = std::move(entry);
    }
}

void Core::ClearLearned() {
    learned_.clear();
}

void Core::Learn(const std::u16string& buffer, uint32_t code_point) {
    if (code_point > 0x10FFFF) return;
    const std::u16string key = TrimTones(buffer);
    if (key.empty()) return;
    auto& chars = learned_[key].chars;
    chars.erase(std::remove(chars.begin(), chars.end(), code_point), chars.end());
    chars.insert(chars.begin(), code_point);
    if (chars.size() > 6) chars.resize(6);
}

std::string Core::English(const std::string& prefix, int limit) const {
    std::string out;
    if (!valid_ || prefix.empty() || limit <= 0) return out;
    const auto* entries =
        reinterpret_cast<const EnglishEntry*>(sections_[kEnglishMeta].data);
    const char* data = reinterpret_cast<const char*>(sections_[kEnglishData].data);
    const uint32_t entry_count = sections_[kEnglishMeta].count;
    for (uint32_t index = 0; index < entry_count && limit > 0; ++index) {
        const EnglishEntry& entry = entries[index];
        if (entry.length < prefix.size()) continue;
        const char* word = data + entry.offset;
        if (!AsciiPrefixMatch(word, prefix.data(), prefix.size())) continue;
        out.append(word, entry.length);
        out.push_back('\n');
        --limit;
    }
    return out;
}

}  // namespace conime
