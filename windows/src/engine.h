#pragma once

#include <cstdint>
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

namespace conime {
class Core;
}

namespace conime_win {

constexpr int kGridCols = 8;
constexpr int kGridRows = 8;
constexpr int kPageSize = kGridCols * kGridRows;

enum class ScriptMode : uint8_t {
    Simplified = 0,
    Traditional = 1,
    TraditionalToSimplified = 2,
    SimplifiedToTraditional = 3,
};

struct KeyInput {
    uint32_t vk = 0;
    bool shift = false;
    bool ctrl = false;
    bool alt = false;
};

struct EngineOutcome {
    bool eaten = false;
    bool badgeInput = false;
    uint32_t removedKey = 0;
    std::wstring commitText;
    std::wstring newBuffer;
};

struct WindowState {
    bool visible = false;
    bool symbols = false;
    std::wstring title;
    const std::vector<std::wstring>* items = nullptr;
    int page = 0;
    int pageCount = 0;
    int selected = 0;
    int pageStart = 0;
    int itemCount = 0;
};

class Engine {
public:
    Engine();
    ~Engine();

    bool Initialize(const std::wstring& assetDir);
    void Shutdown();
    bool IsInitialized() const { return initialized_; }

    ScriptMode GetScriptMode() const { return scriptMode_; }
    void SetScriptMode(ScriptMode mode);
    void ReloadScriptMode();

    bool CanHandle(const KeyInput& in) const;
    EngineOutcome HandleKey(const KeyInput& in);
    // Commits the item at the given page-local cell index (0..63) directly,
    // for mouse clicks on the candidate/symbol grid.
    EngineOutcome CommitAt(int localIndex);
    // Shift+digit badge entry: single digits 1-6 stay pending while Shift is
    // held so the user can type a two-digit badge such as 16;
    // CommitPendingBadge commits the pending single-digit selection when Shift
    // is released (or Space/Enter confirms it).
    bool HasPendingBadge() const { return badgeNumber_ > 0; }
    EngineOutcome CommitPendingBadge();
    void CancelPendingBadge() { badgeNumber_ = 0; }
    WindowState GetWindowState() const;
    void Reset();

    bool IsComposing() const { return !buffer_.empty(); }
    bool IsSymbolsOpen() const { return symbolsOpen_; }
    const std::wstring& Buffer() const { return buffer_; }

private:
    bool LoadCore(const std::wstring& assetDir);
    void LoadSymbols(const std::wstring& assetDir);
    struct LearnedChar {
        std::wstring text;
        uint32_t count = 1;
        uint64_t lastUsed = 0;
    };
    struct LearnedEntry {
        std::vector<LearnedChar> chars;
    };

    void LoadLearned();
    void LoadScriptMode();
    void SaveLearned();
    void SortLearned(LearnedEntry& entry) const;
    std::wstring LearnedChars(const LearnedEntry& entry) const;

    bool HasVisibleGrid() const;
    static bool IsDigitKey(uint32_t vk);
    void HandleBadgeDigit(uint32_t vk, EngineOutcome& out);

    bool MapBopomofo(uint32_t vk, std::wstring& symbol) const;
    static bool IsTone(const std::wstring& symbol);
    static bool IsInitial(const std::wstring& symbol);

    bool ApplyBuffer(const std::wstring& next, bool requirePrefix, bool requireCandidates);
    bool TrySetBuffer(const std::wstring& next);
    bool TrySetToneBuffer(const std::wstring& next);
    bool TrySetRawBuffer(const std::wstring& next);
    std::wstring CurrentDisplayCandidate() const;
    std::wstring ToOutputText(const std::wstring& display) const;
    void LearnDisplay(const std::wstring& display);
    void ClearComposition();
    void ResetNavigation();

    void HandleSymbol(const std::wstring& symbol, uint32_t vk, EngineOutcome& out);
    void MoveCandidateSelection(int dx, int dy);
    void MoveSymbolSelection(int dx, int dy);
    void PageCandidates(int delta);
    void PageSymbols(int delta);
    void OpenSymbols();
    void CloseSymbols();

    EngineOutcome HandleKeyInternal(const KeyInput& in);

    std::unique_ptr<conime::Core> core_;
    void* fileHandle_ = nullptr;
    void* mappingHandle_ = nullptr;
    const uint8_t* view_ = nullptr;
    size_t viewSize_ = 0;
    bool initialized_ = false;

    ScriptMode scriptMode_ = ScriptMode::Traditional;
    std::wstring assetDir_;
    std::wstring learnedPath_;

    std::wstring buffer_;
    // Physical key that produced each symbol in buffer_ (used by Backspace to
    // drop that key's virtual-keyboard highlight).
    std::vector<uint32_t> symbolKeys_;
    std::vector<std::wstring> candidates_;
    size_t selected_ = 0;
    int page_ = 0;
    bool navActive_ = false;
    int badgeNumber_ = 0;

    bool symbolsOpen_ = false;
    std::vector<std::wstring> symbols_;
    int symbolPage_ = 0;
    int symbolSelected_ = 0;
    bool symbolNavActive_ = false;

    std::unordered_map<std::wstring, LearnedEntry> learned_;
    uint64_t learnSequence_ = 0;
    bool learningEnabled_ = true;
};

}  // namespace conime_win
