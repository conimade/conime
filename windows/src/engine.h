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

// Longitude/latitude badge coordinates for a page-local cell: longitude runs
// horizontally 1-8 (column), latitude vertically 1-8 (row).
constexpr int BadgeColumnForIndex(int localIndex) { return localIndex % kGridCols + 1; }
constexpr int BadgeRowForIndex(int localIndex) { return localIndex / kGridCols + 1; }
constexpr int LocalIndexForBadge(int column, int row) {
    return (row - 1) * kGridCols + (column - 1);
}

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
    bool badgeCommit = false;
    int badgeColumn = 0;
    int badgeRow = 0;
    uint32_t removedKey = 0;
    bool removedKeyStillUsed = false;
    uint32_t replacedKey = 0;
    bool replacedKeyStillUsed = false;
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

    bool FullWidthSymbols() const { return fullWidthSymbols_; }
    void SetFullWidthSymbols(bool enabled);
    void ReloadSymbolWidth();

    bool CanHandle(const KeyInput& in) const;
    EngineOutcome HandleKey(const KeyInput& in);
    // Commits the item at the given page-local cell index (0..63) directly,
    // for mouse clicks on the candidate/symbol grid.
    EngineOutcome CommitAt(int localIndex);
    // Candidate/symbol badges use longitude/latitude grid coordinates:
    // the horizontal column is longitude 1-8 (first digit) and the vertical
    // row is latitude 1-8 (second digit), so badge "16" is column 1, row 6.
    // While Shift is held a first digit 1-8 stays pending until the second
    // digit arrives or Shift is released, which selects row 1.
    bool HasPendingBadge() const { return badgeColumn_ > 0; }
    int PendingBadgeColumn() const { return badgeColumn_; }
    uint32_t PendingBadgeVk() const { return badgeVk_; }
    void CancelPendingBadge() { badgeColumn_ = 0; badgeVk_ = 0; }
    // Finishes a pending first longitude digit as column, row 1.
    EngineOutcome CommitPendingBadge();

    // Long-press symbol chooser: holding a physical key lists all of its
    // symbols (for example the comma key offers ㄝ, ',' and '<').
    bool CanLongPress(uint32_t vk) const;
    bool IsLongPressOpen() const { return longPressOpen_; }
    bool BeginLongPress(uint32_t vk);
    bool CycleLongPress(int delta = 1);
    EngineOutcome FinishLongPress();
    void CancelLongPress();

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
    void LoadSymbolWidth();
    void SaveLearned();
    void SortLearned(LearnedEntry& entry) const;
    std::wstring LearnedChars(const LearnedEntry& entry) const;

    bool HasVisibleGrid() const;
    static bool IsDigitKey(uint32_t vk);
    void HandleBadgeDigit(uint32_t vk, EngineOutcome& out);

    bool MapBopomofo(uint32_t vk, std::wstring& symbol) const;
    static bool IsTone(const std::wstring& symbol);
    static bool IsInitial(const std::wstring& symbol);

    std::vector<std::wstring> LongPressSymbols(uint32_t vk) const;
    bool ApplyBuffer(const std::wstring& next, bool requirePrefix, bool requireCandidates);
    bool TrySetBuffer(const std::wstring& next);
    bool TrySetToneBuffer(const std::wstring& next);
    bool TrySetRawBuffer(const std::wstring& next);
    std::wstring CurrentDisplayCandidate() const;
    std::wstring ToOutputText(const std::wstring& display) const;
    std::wstring ApplySymbolWidth(const std::wstring& symbol) const;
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
    bool fullWidthSymbols_ = true;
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
    int badgeColumn_ = 0;
    uint32_t badgeVk_ = 0;

    bool longPressOpen_ = false;
    uint32_t longPressVk_ = 0;
    std::vector<std::wstring> longPressItems_;
    int longPressSelected_ = 0;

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
