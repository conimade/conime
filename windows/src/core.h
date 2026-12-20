#pragma once

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

#include "core_data.h"

namespace conime {

// Read-only engine backed by one mmapped asset. Not thread safe: the IME and
// the benchmark call it from a single thread.
class Core {
public:
    static std::unique_ptr<Core> Create(const uint8_t* data, size_t size);

    std::vector<uint32_t> Candidates(const std::u16string& prefix, bool traditional) const;
    std::vector<uint32_t> AllCandidates() const;
    bool IsPrefix(const std::u16string& prefix) const;
    bool ToOutput(const std::u16string& text, int direction, std::u16string* out) const;

    void SetLearned(const std::u16string& key, const std::u16string& chars);
    void ClearLearned();
    void Learn(const std::u16string& buffer, uint32_t code_point);
    void SetLearningEnabled(bool enabled) { learning_enabled_ = enabled; }

    std::string English(const std::string& prefix, int limit) const;

private:
    Core() = default;

    bool Load(const uint8_t* data, size_t size);
    bool ReadSection(uint32_t id, size_t align, Section* out) const;

    bool IsDisplay(uint32_t code_point, bool traditional) const;
    int32_t RankOf(uint32_t code_point) const;
    const char16_t* KeyPtr(uint32_t offset) const;
    const uint32_t* CandidatePtr(uint32_t offset) const;
    bool FindPair(const Section& pairs, uint32_t code_point, uint32_t* value) const;
    static std::u16string TrimTones(const std::u16string& text);

    const uint8_t* base_ = nullptr;
    size_t size_ = 0;
    Section sections_[kSectionCount];

    // Dense BMP rank table plus a sorted sparse table for supplementary planes.
    std::vector<uint16_t> rank_bmp_;
    std::vector<std::pair<uint32_t, uint16_t>> rank_non_bmp_;

    struct LearnedEntry {
        std::vector<uint32_t> chars;
    };
    std::unordered_map<std::u16string, LearnedEntry> learned_;
    bool learning_enabled_ = true;
    bool valid_ = false;
};

}  // namespace conime
