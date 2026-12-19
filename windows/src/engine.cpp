#include <windows.h>

#include "engine.h"
#include "settings.h"
#include "core.h"

#include <algorithm>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>

namespace conime_win {
namespace {

std::u16string ToU16(const std::wstring& text) {
    return std::u16string(text.begin(), text.end());
}

std::wstring ToWide(const std::u16string& text) {
    return std::wstring(text.begin(), text.end());
}

void AppendCodePoint(std::wstring& out, uint32_t codePoint) {
    if (codePoint <= 0xFFFF) {
        out.push_back(static_cast<wchar_t>(codePoint));
        return;
    }
    codePoint -= 0x10000;
    out.push_back(static_cast<wchar_t>(0xD800 + (codePoint >> 10)));
    out.push_back(static_cast<wchar_t>(0xDC00 + (codePoint & 0x3FF)));
}

bool DecodeUtf8(const std::string& bytes, std::wstring& out) {
    if (bytes.empty()) {
        out.clear();
        return true;
    }
    const int size = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, bytes.data(),
                                         static_cast<int>(bytes.size()), nullptr, 0);
    if (size <= 0) return false;
    out.resize(static_cast<size_t>(size));
    return MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, bytes.data(),
                               static_cast<int>(bytes.size()), out.data(), size) > 0;
}

std::string EncodeUtf8(const std::wstring& text) {
    if (text.empty()) return {};
    const int size = WideCharToMultiByte(CP_UTF8, 0, text.data(), static_cast<int>(text.size()),
                                         nullptr, 0, nullptr, nullptr);
    if (size <= 0) return {};
    std::string out(static_cast<size_t>(size), '\0');
    WideCharToMultiByte(CP_UTF8, 0, text.data(), static_cast<int>(text.size()),
                        out.data(), size, nullptr, nullptr);
    return out;
}

bool ReadFileBytes(const std::wstring& path, std::string& out) {
    std::ifstream file(path, std::ios::binary);
    if (!file) return false;
    file.seekg(0, std::ios::end);
    const std::streamoff size = file.tellg();
    if (size < 0) return false;
    file.seekg(0, std::ios::beg);
    out.resize(static_cast<size_t>(size));
    if (size > 0) file.read(out.data(), size);
    return file.good() || file.eof();
}

std::wstring TrimTrailingTones(std::wstring text) {
    while (!text.empty()) {
        const wchar_t last = text.back();
        if (last == 0x02CA || last == 0x02C7 || last == 0x02CB || last == 0x02D9) {
            text.pop_back();
        } else {
            break;
        }
    }
    return text;
}

constexpr size_t kMaxLearnedPerKey = 12;
constexpr uint32_t kMaxLearnedCount = 1000000;

std::vector<std::wstring> SplitCodePoints(const std::wstring& text) {
    std::vector<std::wstring> out;
    for (size_t index = 0; index < text.size();) {
        const wchar_t first = text[index];
        const size_t units = (first >= 0xD800 && first <= 0xDBFF &&
                              index + 1 < text.size() &&
                              text[index + 1] >= 0xDC00 && text[index + 1] <= 0xDFFF)
                                 ? 2
                                 : 1;
        out.push_back(text.substr(index, units));
        index += units;
    }
    return out;
}

bool IsDisplayTraditional(ScriptMode mode) {
    return mode == ScriptMode::Traditional || mode == ScriptMode::TraditionalToSimplified;
}

ScriptMode ScriptModeFromValue(const std::wstring& value) {
    if (_wcsicmp(value.c_str(), L"sc") == 0) return ScriptMode::Simplified;
    if (_wcsicmp(value.c_str(), L"tc_sc") == 0) return ScriptMode::TraditionalToSimplified;
    if (_wcsicmp(value.c_str(), L"sc_tc") == 0) return ScriptMode::SimplifiedToTraditional;
    return ScriptMode::Traditional;
}

constexpr int kConversionS2T = 1;
constexpr int kConversionT2S = 2;

struct AsciiKeyDef {
    uint32_t vk;
    wchar_t plain;
    wchar_t shifted;
};

constexpr AsciiKeyDef kAsciiKeys[] = {
    {'1', L'1', L'!'}, {'2', L'2', L'@'}, {'3', L'3', L'#'},
    {'4', L'4', L'$'}, {'5', L'5', L'%'}, {'6', L'6', L'^'},
    {'7', L'7', L'&'}, {'8', L'8', L'*'}, {'9', L'9', L'('},
    {'0', L'0', L')'},
    {'A', L'a', L'A'}, {'B', L'b', L'B'}, {'C', L'c', L'C'},
    {'D', L'd', L'D'}, {'E', L'e', L'E'}, {'F', L'f', L'F'},
    {'G', L'g', L'G'}, {'H', L'h', L'H'}, {'I', L'i', L'I'},
    {'J', L'j', L'J'}, {'K', L'k', L'K'}, {'L', L'l', L'L'},
    {'M', L'm', L'M'}, {'N', L'n', L'N'}, {'O', L'o', L'O'},
    {'P', L'p', L'P'}, {'Q', L'q', L'Q'}, {'R', L'r', L'R'},
    {'S', L's', L'S'}, {'T', L't', L'T'}, {'U', L'u', L'U'},
    {'V', L'v', L'V'}, {'W', L'w', L'W'}, {'X', L'x', L'X'},
    {'Y', L'y', L'Y'}, {'Z', L'z', L'Z'},
    {VK_OEM_COMMA, L',', L'<'}, {VK_OEM_PERIOD, L'.', L'>'},
    {VK_OEM_2, L'/', L'?'}, {VK_OEM_1, L';', L':'},
    {VK_OEM_MINUS, L'-', L'_'}, {VK_OEM_5, L'\\', L'|'},
};

bool AsciiKeyCharacters(uint32_t vk, wchar_t& plain, wchar_t& shifted) {
    for (const AsciiKeyDef& key : kAsciiKeys) {
        if (key.vk == vk) {
            plain = key.plain;
            shifted = key.shifted;
            return true;
        }
    }
    return false;
}

// Convert ASCII punctuation and symbol characters to their traditional
// full-width forms. Letters and digits stay unchanged: the setting controls
// symbols/punctuation, not alphanumeric width.
wchar_t FullWidthSymbolChar(wchar_t ch) {
    switch (ch) {
        case L' ': return 0x3000;
        case L'!': return 0xFF01;
        case L'"': return 0xFF02;
        case L'#': return 0xFF03;
        case L'$': return 0xFF04;
        case L'%': return 0xFF05;
        case L'&': return 0xFF06;
        case L'\'': return 0xFF07;
        case L'(': return 0xFF08;
        case L')': return 0xFF09;
        case L'*': return 0xFF0A;
        case L'+': return 0xFF0B;
        case L',': return 0xFF0C;
        case L'-': return 0xFF0D;
        case L'.': return 0x3002;
        case L'/': return 0xFF0F;
        case L':': return 0xFF1A;
        case L';': return 0xFF1B;
        case L'<': return 0xFF1C;
        case L'=': return 0xFF1D;
        case L'>': return 0xFF1E;
        case L'?': return 0xFF1F;
        case L'@': return 0xFF20;
        case L'[': return 0xFF3B;
        case L'\\': return 0xFF3C;
        case L']': return 0xFF3D;
        case L'^': return 0xFF3E;
        case L'_': return 0xFF3F;
        case L'`': return 0xFF40;
        case L'{': return 0xFF5B;
        case L'|': return 0xFF5C;
        case L'}': return 0xFF5D;
        case L'~': return 0xFF5E;
        default: return ch;
    }
}

}  // namespace

Engine::Engine() = default;

Engine::~Engine() {
    Shutdown();
}

bool Engine::Initialize(const std::wstring& assetDir) {
    Shutdown();
    assetDir_ = assetDir;
    if (!assetDir_.empty() && assetDir_.back() != L'\\' && assetDir_.back() != L'/') {
        assetDir_.push_back(L'\\');
    }
    if (!LoadCore(assetDir_)) {
        Shutdown();
        return false;
    }
    LoadSymbols(assetDir_);

    wchar_t appData[MAX_PATH * 2] = {};
    const DWORD len = GetEnvironmentVariableW(L"APPDATA", appData, static_cast<DWORD>(std::size(appData)));
    if (len > 0 && len < std::size(appData)) {
        std::wstring dir(appData);
        dir += L"\\Conime";
        CreateDirectoryW(dir.c_str(), nullptr);
        learnedPath_ = dir + L"\\zhuyin_learned.txt";
    }

    LoadLearned();
    LoadScriptMode();
    LoadSymbolWidth();
    initialized_ = true;
    return true;
}

void Engine::Shutdown() {
    core_.reset();
    if (view_ != nullptr) {
        UnmapViewOfFile(view_);
        view_ = nullptr;
    }
    if (mappingHandle_ != nullptr) {
        CloseHandle(static_cast<HANDLE>(mappingHandle_));
        mappingHandle_ = nullptr;
    }
    if (fileHandle_ != nullptr) {
        CloseHandle(static_cast<HANDLE>(fileHandle_));
        fileHandle_ = nullptr;
    }
    viewSize_ = 0;
    initialized_ = false;
    buffer_.clear();
    symbolKeys_.clear();
    candidates_.clear();
    symbols_.clear();
    longPressItems_.clear();
    longPressOpen_ = false;
    longPressVk_ = 0;
    longPressSelected_ = 0;
    learned_.clear();
    learnSequence_ = 0;
    symbolsOpen_ = false;
}

bool Engine::LoadCore(const std::wstring& assetDir) {
    const std::wstring path = assetDir + L"conime_core.bin";
    HANDLE file = CreateFileW(path.c_str(), GENERIC_READ,
                              FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                              nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) return false;
    LARGE_INTEGER size{};
    if (!GetFileSizeEx(file, &size) || size.QuadPart <= 0 || size.QuadPart > 64 * 1024 * 1024) {
        CloseHandle(file);
        return false;
    }
    HANDLE mapping = CreateFileMappingW(file, nullptr, PAGE_READONLY, 0, 0, nullptr);
    if (mapping == nullptr) {
        CloseHandle(file);
        return false;
    }
    const void* view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
    if (view == nullptr) {
        CloseHandle(mapping);
        CloseHandle(file);
        return false;
    }
    fileHandle_ = file;
    mappingHandle_ = mapping;
    view_ = static_cast<const uint8_t*>(view);
    viewSize_ = static_cast<size_t>(size.QuadPart);
    core_ = conime::Core::Create(view_, viewSize_);
    if (!core_) {
        UnmapViewOfFile(view_);
        view_ = nullptr;
        CloseHandle(mapping);
        mappingHandle_ = nullptr;
        CloseHandle(file);
        fileHandle_ = nullptr;
        return false;
    }
    return true;
}

void Engine::LoadSymbols(const std::wstring& assetDir) {
    symbols_.clear();
    std::string bytes;
    if (!ReadFileBytes(assetDir + L"symbols.txt", bytes)) return;
    std::wstring text;
    if (!DecodeUtf8(bytes, text)) return;
    size_t start = 0;
    while (start <= text.size()) {
        size_t end = text.find(L'\n', start);
        if (end == std::wstring::npos) end = text.size();
        std::wstring line = text.substr(start, end - start);
        if (!line.empty() && line.back() == L'\r') line.pop_back();
        if (!line.empty()) symbols_.push_back(std::move(line));
        if (end == text.size()) break;
        start = end + 1;
    }
}

void Engine::SortLearned(LearnedEntry& entry) const {
    std::stable_sort(entry.chars.begin(), entry.chars.end(),
                     [](const LearnedChar& left, const LearnedChar& right) {
                         if (left.count != right.count) return left.count > right.count;
                         return left.lastUsed > right.lastUsed;
                     });
}

std::wstring Engine::LearnedChars(const LearnedEntry& entry) const {
    std::wstring out;
    for (const LearnedChar& learned : entry.chars) out += learned.text;
    return out;
}

void Engine::LoadLearned() {
    learned_.clear();
    learnSequence_ = 0;
    if (learnedPath_.empty()) return;
    std::string bytes;
    if (!ReadFileBytes(learnedPath_, bytes)) return;
    std::wstring text;
    if (!DecodeUtf8(bytes, text)) return;
    size_t start = 0;
    while (start < text.size()) {
        size_t end = text.find(L'\n', start);
        if (end == std::wstring::npos) end = text.size();
        std::wstring line = text.substr(start, end - start);
        if (!line.empty() && line.back() == L'\r') line.pop_back();
        const size_t tab = line.find(L'\t');
        if (tab != std::wstring::npos && tab > 0 && tab + 1 < line.size()) {
            const std::wstring key = line.substr(0, tab);
            std::wstring rest = line.substr(tab + 1);
            std::wstring charsPart = rest;
            std::wstring countsPart;
            const size_t secondTab = rest.find(L'\t');
            if (secondTab != std::wstring::npos) {
                charsPart = rest.substr(0, secondTab);
                countsPart = rest.substr(secondTab + 1);
            }
            const std::vector<std::wstring> chars = SplitCodePoints(charsPart);
            std::vector<uint32_t> counts;
            if (!countsPart.empty()) {
                size_t pos = 0;
                while (pos <= countsPart.size()) {
                    size_t comma = countsPart.find(L',', pos);
                    if (comma == std::wstring::npos) comma = countsPart.size();
                    const std::wstring token = countsPart.substr(pos, comma - pos);
                    uint64_t value = 0;
                    bool valid = !token.empty();
                    for (wchar_t ch : token) {
                        if (ch < L'0' || ch > L'9') {
                            valid = false;
                            break;
                        }
                        value = std::min<uint64_t>(value * 10 + static_cast<uint64_t>(ch - L'0'),
                                                   kMaxLearnedCount);
                    }
                    counts.push_back(valid && value > 0
                                         ? static_cast<uint32_t>(std::min<uint64_t>(value, kMaxLearnedCount))
                                         : 1);
                    if (comma == countsPart.size()) break;
                    pos = comma + 1;
                }
            }
            LearnedEntry entry;
            for (size_t index = 0; index < chars.size(); ++index) {
                if (chars[index].empty()) continue;
                LearnedChar learnedChar;
                learnedChar.text = chars[index];
                learnedChar.count = index < counts.size() ? counts[index] : 1;
                learnedChar.lastUsed = static_cast<uint64_t>(chars.size() - index);
                entry.chars.push_back(std::move(learnedChar));
            }
            if (!entry.chars.empty()) {
                SortLearned(entry);
                if (entry.chars.size() > kMaxLearnedPerKey) {
                    entry.chars.resize(kMaxLearnedPerKey);
                }
                learnSequence_ = std::max<uint64_t>(learnSequence_, entry.chars.size());
                const std::wstring ordered = LearnedChars(entry);
                learned_[key] = std::move(entry);
                if (core_) core_->SetLearned(ToU16(key), ToU16(ordered));
            }
        }
        if (end == text.size()) break;
        start = end + 1;
    }
}

void Engine::LoadScriptMode() {
    scriptMode_ = ScriptModeFromValue(LoadSettings().scriptMode);
}

void Engine::SetScriptMode(ScriptMode mode) {
    if (scriptMode_ == mode) return;
    scriptMode_ = mode;
    if (!buffer_.empty()) {
        std::wstring current = buffer_;
        if (!TrySetBuffer(current)) ClearComposition();
    }
}

void Engine::ReloadScriptMode() {
    const ScriptMode mode = ScriptModeFromValue(LoadSettings().scriptMode);
    if (mode != scriptMode_) SetScriptMode(mode);
}

void Engine::LoadSymbolWidth() {
    fullWidthSymbols_ = LoadFullWidthSymbols();
}

void Engine::SetFullWidthSymbols(bool enabled) {
    fullWidthSymbols_ = enabled;
}

void Engine::ReloadSymbolWidth() {
    fullWidthSymbols_ = LoadFullWidthSymbols();
}

void Engine::SaveLearned() {
    if (learnedPath_.empty()) return;
    std::wstring content;
    for (auto& entry : learned_) {
        if (entry.first.empty() || entry.second.chars.empty()) continue;
        SortLearned(entry.second);
        if (entry.second.chars.size() > kMaxLearnedPerKey) {
            entry.second.chars.resize(kMaxLearnedPerKey);
        }
        content += entry.first;
        content.push_back(L'\t');
        for (const LearnedChar& learned : entry.second.chars) content += learned.text;
        content.push_back(L'\t');
        for (size_t index = 0; index < entry.second.chars.size(); ++index) {
            if (index > 0) content.push_back(L',');
            content += std::to_wstring(entry.second.chars[index].count);
        }
        content.push_back(L'\n');
    }
    const std::string utf8 = EncodeUtf8(content);
    const std::wstring temp = learnedPath_ + L".tmp";
    {
        std::ofstream file(temp, std::ios::binary | std::ios::trunc);
        if (!file) return;
        if (!utf8.empty()) file.write(utf8.data(), static_cast<std::streamsize>(utf8.size()));
    }
    MoveFileExW(temp.c_str(), learnedPath_.c_str(), MOVEFILE_REPLACE_EXISTING);
}

std::vector<std::wstring> Engine::LongPressSymbols(uint32_t vk) const {
    std::vector<std::wstring> items;
    std::wstring zhuyin;
    if (MapBopomofo(vk, zhuyin)) items.push_back(zhuyin);
    wchar_t plain = 0;
    wchar_t shifted = 0;
    if (AsciiKeyCharacters(vk, plain, shifted)) {
        if (plain != 0) items.emplace_back(1, plain);
        if (shifted != 0 && shifted != plain) items.emplace_back(1, shifted);
    }
    for (std::wstring& item : items) item = ApplySymbolWidth(item);
    return items;
}

bool Engine::CanLongPress(uint32_t vk) const {
    return LongPressSymbols(vk).size() >= 2;
}

bool Engine::BeginLongPress(uint32_t vk) {
    std::vector<std::wstring> items = LongPressSymbols(vk);
    if (items.size() < 2) return false;
    CancelPendingBadge();
    longPressOpen_ = true;
    longPressVk_ = vk;
    longPressItems_ = std::move(items);
    longPressSelected_ = 0;
    return true;
}

bool Engine::CycleLongPress(int delta) {
    if (!longPressOpen_ || longPressItems_.empty()) return false;
    const int count = static_cast<int>(longPressItems_.size());
    int next = longPressSelected_ + delta;
    next %= count;
    if (next < 0) next += count;
    longPressSelected_ = next;
    return true;
}

EngineOutcome Engine::FinishLongPress() {
    EngineOutcome out;
    if (!longPressOpen_ || longPressItems_.empty()) return out;
    const int index = std::clamp(longPressSelected_, 0,
                                 static_cast<int>(longPressItems_.size()) - 1);
    const std::wstring selectedSymbol = longPressItems_[static_cast<size_t>(index)];
    longPressOpen_ = false;
    longPressVk_ = 0;
    longPressItems_.clear();
    longPressSelected_ = 0;

    out.eaten = true;
    if (!buffer_.empty()) {
        const std::wstring display = CurrentDisplayCandidate();
        if (!display.empty()) {
            out.commitText = ToOutputText(display);
            LearnDisplay(display);
        }
        ClearComposition();
    }
    out.commitText += selectedSymbol;
    return out;
}

void Engine::CancelLongPress() {
    longPressOpen_ = false;
    longPressVk_ = 0;
    longPressItems_.clear();
    longPressSelected_ = 0;
}

bool Engine::MapBopomofo(uint32_t vk, std::wstring& symbol) const {
    const wchar_t* mapped = nullptr;
    switch (vk) {
        case '1': mapped = L"ㄅ"; break;
        case 'Q': mapped = L"ㄆ"; break;
        case 'A': mapped = L"ㄇ"; break;
        case 'Z': mapped = L"ㄈ"; break;
        case '2': mapped = L"ㄉ"; break;
        case 'W': mapped = L"ㄊ"; break;
        case 'S': mapped = L"ㄋ"; break;
        case 'X': mapped = L"ㄌ"; break;
        case 'E': mapped = L"ㄍ"; break;
        case 'D': mapped = L"ㄎ"; break;
        case 'C': mapped = L"ㄏ"; break;
        case 'R': mapped = L"ㄐ"; break;
        case 'F': mapped = L"ㄑ"; break;
        case 'V': mapped = L"ㄒ"; break;
        case '5': mapped = L"ㄓ"; break;
        case 'T': mapped = L"ㄔ"; break;
        case 'G': mapped = L"ㄕ"; break;
        case 'B': mapped = L"ㄖ"; break;
        case 'Y': mapped = L"ㄗ"; break;
        case 'H': mapped = L"ㄘ"; break;
        case 'N': mapped = L"ㄙ"; break;
        case 'U': mapped = L"ㄧ"; break;
        case 'J': mapped = L"ㄨ"; break;
        case 'M': mapped = L"ㄩ"; break;
        case '8': mapped = L"ㄚ"; break;
        case 'I': mapped = L"ㄛ"; break;
        case 'K': mapped = L"ㄜ"; break;
        case VK_OEM_COMMA: mapped = L"ㄝ"; break;
        case '9': mapped = L"ㄞ"; break;
        case 'O': mapped = L"ㄟ"; break;
        case 'L': mapped = L"ㄠ"; break;
        case VK_OEM_PERIOD: mapped = L"ㄡ"; break;
        case '0': mapped = L"ㄢ"; break;
        case 'P': mapped = L"ㄣ"; break;
        case VK_OEM_1: mapped = L"ㄤ"; break;
        case VK_OEM_2: mapped = L"ㄥ"; break;
        case VK_OEM_MINUS: mapped = L"ㄦ"; break;
        case VK_OEM_5: mapped = L"ㄦ"; break;
        case '6': mapped = L"ˊ"; break;
        case '3': mapped = L"ˇ"; break;
        case '4': mapped = L"ˋ"; break;
        case '7': mapped = L"˙"; break;
        default: return false;
    }
    symbol.assign(mapped);
    return true;
}

bool Engine::IsTone(const std::wstring& symbol) {
    return symbol == L"ˊ" || symbol == L"ˇ" || symbol == L"ˋ" || symbol == L"˙";
}

bool Engine::IsInitial(const std::wstring& symbol) {
    static const wchar_t* const kInitials[] = {
        L"ㄅ", L"ㄆ", L"ㄇ", L"ㄈ", L"ㄉ", L"ㄊ", L"ㄋ", L"ㄌ", L"ㄍ", L"ㄎ", L"ㄏ",
        L"ㄐ", L"ㄑ", L"ㄒ", L"ㄓ", L"ㄔ", L"ㄕ", L"ㄖ", L"ㄗ", L"ㄘ", L"ㄙ"
    };
    for (const wchar_t* initial : kInitials) {
        if (symbol == initial) return true;
    }
    return false;
}

bool Engine::ApplyBuffer(const std::wstring& next, bool requirePrefix,
                         bool requireCandidates) {
    if (!core_ || next.empty()) return false;
    const std::u16string key = ToU16(next);
    if (requirePrefix && !core_->IsPrefix(key)) return false;
    const std::vector<uint32_t> points =
        core_->Candidates(key, IsDisplayTraditional(scriptMode_));
    if (requireCandidates && points.empty()) return false;
    std::vector<std::wstring> updated;
    updated.reserve(points.size());
    for (uint32_t point : points) {
        std::wstring text;
        AppendCodePoint(text, point);
        updated.push_back(std::move(text));
    }
    buffer_ = next;
    candidates_ = std::move(updated);
    selected_ = 0;
    page_ = 0;
    navActive_ = false;
    return true;
}

bool Engine::TrySetBuffer(const std::wstring& next) {
    return ApplyBuffer(next, true, false);
}

bool Engine::TrySetToneBuffer(const std::wstring& next) {
    return ApplyBuffer(next, false, true);
}

bool Engine::TrySetRawBuffer(const std::wstring& next) {
    return ApplyBuffer(next, false, false);
}

void Engine::ClearComposition() {
    buffer_.clear();
    symbolKeys_.clear();
    candidates_.clear();
    selected_ = 0;
    page_ = 0;
    navActive_ = false;
    badgeColumn_ = 0;
    badgeVk_ = 0;
}

void Engine::ResetNavigation() {
    selected_ = 0;
    page_ = 0;
    navActive_ = false;
}

std::wstring Engine::CurrentDisplayCandidate() const {
    if (candidates_.empty()) return {};
    const size_t index = selected_ < candidates_.size() ? selected_ : 0;
    return candidates_[index];
}

std::wstring Engine::ApplySymbolWidth(const std::wstring& symbol) const {
    if (!fullWidthSymbols_ || symbol.size() != 1) return symbol;
    return std::wstring(1, FullWidthSymbolChar(symbol[0]));
}

std::wstring Engine::ToOutputText(const std::wstring& display) const {
    if (!core_ || display.empty()) return display;
    int direction = 0;
    if (scriptMode_ == ScriptMode::TraditionalToSimplified) direction = kConversionT2S;
    else if (scriptMode_ == ScriptMode::SimplifiedToTraditional) direction = kConversionS2T;
    if (direction == 0) return display;
    std::u16string output;
    core_->ToOutput(ToU16(display), direction, &output);
    return ToWide(output);
}

void Engine::LearnDisplay(const std::wstring& display) {
    if (!learningEnabled_ || !core_ || buffer_.empty() || display.empty()) return;
    const std::wstring key = TrimTrailingTones(buffer_);
    if (key.empty()) return;
    LearnedEntry& entry = learned_[key];
    bool found = false;
    for (LearnedChar& learned : entry.chars) {
        if (learned.text == display) {
            learned.count = std::min<uint32_t>(learned.count + 1, kMaxLearnedCount);
            learned.lastUsed = ++learnSequence_;
            found = true;
            break;
        }
    }
    if (!found) {
        LearnedChar learned;
        learned.text = display;
        learned.count = 1;
        learned.lastUsed = ++learnSequence_;
        entry.chars.push_back(std::move(learned));
    }
    SortLearned(entry);
    if (entry.chars.size() > kMaxLearnedPerKey) entry.chars.resize(kMaxLearnedPerKey);
    const std::wstring ordered = LearnedChars(entry);
    core_->SetLearned(ToU16(key), ToU16(ordered));
    SaveLearned();
}

void Engine::HandleSymbol(const std::wstring& symbol, uint32_t vk, EngineOutcome& out) {
    out.eaten = true;
    if (symbol.empty()) return;
    const bool tone = IsTone(symbol);

    auto finalizeCurrent = [this]() -> std::wstring {
        const std::wstring display = CurrentDisplayCandidate();
        if (display.empty()) {
            ClearComposition();
            return {};
        }
        const std::wstring output = ToOutputText(display);
        LearnDisplay(display);
        ClearComposition();
        return output;
    };

    if (buffer_.empty()) {
        if (tone) return;
        // Like the on-screen zhuyin engine, a starting final is accepted even
        // when no syllable currently begins with it (for example ㄝ).
        if (TrySetRawBuffer(symbol)) symbolKeys_.push_back(vk);
        return;
    }

    const bool lastTone = IsTone(std::wstring(1, buffer_.back()));
    if (lastTone) {
        if (tone) {
            std::wstring next = buffer_;
            next.pop_back();
            next += symbol;
            if (TrySetBuffer(next)) {
                const uint32_t previous = symbolKeys_.empty() ? 0 : symbolKeys_.back();
                if (symbolKeys_.empty()) symbolKeys_.push_back(vk);
                else symbolKeys_.back() = vk;
                out.replacedKey = previous;
                out.replacedKeyStillUsed =
                    previous != 0 &&
                    std::find(symbolKeys_.begin(), symbolKeys_.end(), previous) !=
                        symbolKeys_.end();
            }
            return;
        }
        out.commitText = finalizeCurrent();
        if (TrySetBuffer(symbol)) symbolKeys_.push_back(vk);
        else ClearComposition();
        return;
    }

    if (tone) {
        const std::wstring next = buffer_ + symbol;
        // A tone is only appended when the completed syllable has candidates.
        if (TrySetToneBuffer(next)) symbolKeys_.push_back(vk);
        return;
    }

    if (IsInitial(symbol)) {
        out.commitText = finalizeCurrent();
        if (TrySetRawBuffer(symbol)) symbolKeys_.push_back(vk);
        else ClearComposition();
        return;
    }

    const std::wstring next = buffer_ + symbol;
    if (TrySetBuffer(next)) {
        symbolKeys_.push_back(vk);
        return;
    }
    out.commitText = finalizeCurrent();
    if (TrySetBuffer(symbol)) symbolKeys_.push_back(vk);
    else ClearComposition();
}

void Engine::MoveCandidateSelection(int dx, int dy) {
    if (candidates_.empty()) return;
    const int total = static_cast<int>(candidates_.size());
    const int pageStart = page_ * kPageSize;
    const int pageEnd = std::min(pageStart + kPageSize, total);
    if (pageEnd <= pageStart) return;
    int current = static_cast<int>(selected_);
    if (current < pageStart || current >= pageEnd) current = pageStart;
    const int next = current + dx + dy * kGridCols;
    selected_ = static_cast<size_t>(std::clamp(next, pageStart, pageEnd - 1));
    navActive_ = true;
}

void Engine::MoveSymbolSelection(int dx, int dy) {
    if (symbols_.empty()) return;
    const int total = static_cast<int>(symbols_.size());
    const int pageStart = symbolPage_ * kPageSize;
    const int pageEnd = std::min(pageStart + kPageSize, total);
    if (pageEnd <= pageStart) return;
    int current = pageStart + symbolSelected_;
    if (current < pageStart || current >= pageEnd) current = pageStart;
    const int next = current + dx + dy * kGridCols;
    const int clamped = std::clamp(next, pageStart, pageEnd - 1);
    symbolSelected_ = clamped - pageStart;
    symbolNavActive_ = true;
}

void Engine::PageCandidates(int delta) {
    if (candidates_.empty()) return;
    const int pageCount = (static_cast<int>(candidates_.size()) + kPageSize - 1) / kPageSize;
    const int next = std::clamp(page_ + delta, 0, std::max(0, pageCount - 1));
    if (next == page_) return;
    page_ = next;
    selected_ = static_cast<size_t>(page_ * kPageSize);
}

void Engine::PageSymbols(int delta) {
    if (symbols_.empty()) return;
    const int pageCount = (static_cast<int>(symbols_.size()) + kPageSize - 1) / kPageSize;
    const int next = std::clamp(symbolPage_ + delta, 0, std::max(0, pageCount - 1));
    if (next == symbolPage_) return;
    symbolPage_ = next;
    symbolSelected_ = 0;
}

void Engine::OpenSymbols() {
    symbolsOpen_ = true;
    symbolPage_ = 0;
    symbolSelected_ = 0;
    symbolNavActive_ = false;
    badgeColumn_ = 0;
}

void Engine::CloseSymbols() {
    symbolsOpen_ = false;
    symbolPage_ = 0;
    symbolSelected_ = 0;
    symbolNavActive_ = false;
    badgeColumn_ = 0;
}

void Engine::Reset() {
    CancelLongPress();
    ClearComposition();
    CloseSymbols();
}

bool Engine::CanHandle(const KeyInput& in) const {
    if (in.ctrl || in.alt) return false;
    if (in.shift && IsDigitKey(in.vk) && HasVisibleGrid()) return true;
    if (in.shift && in.vk == VK_TAB) return true;
    if (symbolsOpen_) return true;
    if (in.shift && (in.vk == VK_OEM_COMMA || in.vk == VK_OEM_PERIOD || in.vk == VK_OEM_2)) {
        return true;
    }
    if (in.vk == VK_BACK || in.vk == VK_ESCAPE || in.vk == VK_SPACE || in.vk == VK_RETURN) {
        return !buffer_.empty();
    }
    if (in.vk == VK_TAB || in.vk == VK_LEFT || in.vk == VK_RIGHT ||
        in.vk == VK_UP || in.vk == VK_DOWN) {
        return !buffer_.empty();
    }
    if (in.vk == VK_PRIOR || in.vk == VK_NEXT) return !buffer_.empty();
    if (in.vk == VK_OEM_MINUS) return !in.shift || !buffer_.empty();
    if (in.vk == VK_OEM_PLUS) return !buffer_.empty();
    std::wstring symbol;
    return MapBopomofo(in.vk, symbol);
}

EngineOutcome Engine::HandleKey(const KeyInput& in) {
    EngineOutcome out = HandleKeyInternal(in);
    if (out.eaten) out.newBuffer = buffer_;
    return out;
}

bool Engine::HasVisibleGrid() const {
    return symbolsOpen_ || (!buffer_.empty() && !candidates_.empty());
}

bool Engine::IsDigitKey(uint32_t vk) {
    return vk >= '0' && vk <= '9';
}

void Engine::HandleBadgeDigit(uint32_t vk, EngineOutcome& out) {
    out.eaten = true;
    out.badgeInput = true;
    const int digit = static_cast<int>(vk - '0');
    if (digit < 1 || digit > kGridCols) {
        // Coordinates only use digits 1-8 on both axes.
        badgeColumn_ = 0;
        badgeVk_ = 0;
        return;
    }
    if (badgeColumn_ == 0) {
        // First digit = longitude (column), wait for the latitude digit or a
        // Shift release (which selects row 1).
        badgeColumn_ = digit;
        badgeVk_ = vk;
        return;
    }
    const int column = badgeColumn_;
    const int row = digit;
    badgeColumn_ = 0;
    badgeVk_ = 0;
    EngineOutcome commit = CommitAt(LocalIndexForBadge(column, row));
    commit.eaten = true;
    commit.badgeInput = true;
    if (!commit.commitText.empty()) {
        commit.badgeCommit = true;
        commit.badgeColumn = column;
        commit.badgeRow = row;
    }
    out = commit;
}

EngineOutcome Engine::CommitPendingBadge() {
    EngineOutcome out;
    if (badgeColumn_ <= 0) return out;
    const int column = badgeColumn_;
    const int row = 1;
    badgeColumn_ = 0;
    badgeVk_ = 0;
    EngineOutcome commit = CommitAt(LocalIndexForBadge(column, row));
    commit.eaten = true;
    commit.badgeInput = true;
    if (!commit.commitText.empty()) {
        commit.badgeCommit = true;
        commit.badgeColumn = column;
        commit.badgeRow = row;
    }
    out = std::move(commit);
    return out;
}

EngineOutcome Engine::CommitAt(int localIndex) {
    EngineOutcome out;
    if (localIndex < 0 || localIndex >= kPageSize) return out;
    if (symbolsOpen_) {
        const int total = static_cast<int>(symbols_.size());
        const int index = symbolPage_ * kPageSize + localIndex;
        if (index < 0 || index >= total) return out;
        out.commitText = symbols_[static_cast<size_t>(index)];
        CloseSymbols();
        out.eaten = true;
        out.newBuffer = buffer_;
        return out;
    }
    if (buffer_.empty() || candidates_.empty()) return out;
    const int total = static_cast<int>(candidates_.size());
    const int index = page_ * kPageSize + localIndex;
    if (index < 0 || index >= total) return out;
    selected_ = static_cast<size_t>(index);
    const std::wstring display = candidates_[static_cast<size_t>(index)];
    out.commitText = ToOutputText(display);
    LearnDisplay(display);
    ClearComposition();
    out.eaten = true;
    out.newBuffer = buffer_;
    return out;
}

EngineOutcome Engine::HandleKeyInternal(const KeyInput& in) {
    EngineOutcome out;
    if (in.ctrl || in.alt) return out;

    if (in.shift && IsDigitKey(in.vk) && HasVisibleGrid()) {
        HandleBadgeDigit(in.vk, out);
        return out;
    }
    badgeColumn_ = 0;
    badgeVk_ = 0;
    if (longPressOpen_) {
        out.eaten = true;
        return out;
    }

    if (symbolsOpen_) {
        if (in.shift && in.vk == VK_TAB) {
            CloseSymbols();
            out.eaten = true;
            return out;
        }
        switch (in.vk) {
            case VK_ESCAPE:
                CloseSymbols();
                break;
            case VK_BACK:
                CloseSymbols();
                break;
            case VK_TAB: {
                const int total = static_cast<int>(symbols_.size());
                const int pageStart = symbolPage_ * kPageSize;
                const int count = std::max(0, std::min(kPageSize, total - pageStart));
                if (count > 0) {
                    if (!symbolNavActive_) {
                        symbolNavActive_ = true;
                        if (symbolSelected_ < 0 || symbolSelected_ >= count) symbolSelected_ = 0;
                    }
                    symbolSelected_ = (symbolSelected_ + 1) % count;
                }
                break;
            }
            case VK_LEFT: MoveSymbolSelection(-1, 0); break;
            case VK_RIGHT: MoveSymbolSelection(1, 0); break;
            case VK_UP: MoveSymbolSelection(0, -1); break;
            case VK_DOWN: MoveSymbolSelection(0, 1); break;
            case VK_OEM_MINUS:
            case VK_PRIOR:
                PageSymbols(-1);
                break;
            case VK_OEM_PLUS:
            case VK_NEXT:
                PageSymbols(1);
                break;
            case VK_SPACE:
            case VK_RETURN: {
                const int total = static_cast<int>(symbols_.size());
                const int index = symbolPage_ * kPageSize + symbolSelected_;
                if (index >= 0 && index < total) out.commitText = symbols_[index];
                CloseSymbols();
                break;
            }
            default:
                // While the symbol palette is open, swallow other keys so no
                // half-typed text leaks into the application.
                break;
        }
        out.eaten = true;
        return out;
    }

    auto finalizeCurrent = [this]() -> std::wstring {
        const std::wstring display = CurrentDisplayCandidate();
        if (display.empty()) {
            ClearComposition();
            return {};
        }
        const std::wstring output = ToOutputText(display);
        LearnDisplay(display);
        ClearComposition();
        return output;
    };

    if (in.shift && in.vk == VK_TAB) {
        if (!buffer_.empty() && !candidates_.empty()) {
            const int total = static_cast<int>(candidates_.size());
            const int pageStart = page_ * kPageSize;
            const int pageEnd = std::min(pageStart + kPageSize, total);
            const int count = pageEnd - pageStart;
            if (count > 0) {
                navActive_ = true;
                int local = static_cast<int>(selected_) - pageStart;
                if (local < 0 || local >= count) local = 0;
                local = (local - 1 + count) % count;
                selected_ = static_cast<size_t>(pageStart + local);
            }
            out.eaten = true;
            return out;
        }
        if (!buffer_.empty()) out.commitText = finalizeCurrent();
        OpenSymbols();
        out.eaten = true;
        return out;
    }

    if (in.shift && (in.vk == VK_OEM_COMMA || in.vk == VK_OEM_PERIOD || in.vk == VK_OEM_2)) {
        if (!buffer_.empty()) out.commitText = finalizeCurrent();
        wchar_t punctuation = in.vk == VK_OEM_COMMA
                                  ? L','
                                  : (in.vk == VK_OEM_PERIOD ? L'.' : L'?');
        out.commitText += ApplySymbolWidth(std::wstring(1, punctuation));
        out.eaten = true;
        return out;
    }

    if (in.vk == VK_BACK) {
        if (buffer_.empty()) return out;
        out.removedKey = symbolKeys_.empty() ? 0 : symbolKeys_.back();
        if (!symbolKeys_.empty()) symbolKeys_.pop_back();
        out.removedKeyStillUsed =
            out.removedKey != 0 &&
            std::find(symbolKeys_.begin(), symbolKeys_.end(), out.removedKey) !=
                symbolKeys_.end();
        buffer_.pop_back();
        if (buffer_.empty()) {
            ClearComposition();
        } else {
            const std::wstring next = buffer_;
            if (!TrySetBuffer(next)) {
                buffer_ = next;
                candidates_.clear();
                ResetNavigation();
            }
        }
        out.eaten = true;
        return out;
    }

    if (in.vk == VK_ESCAPE) {
        if (buffer_.empty()) return out;
        ClearComposition();
        out.eaten = true;
        return out;
    }

    if (in.vk == VK_TAB) {
        if (buffer_.empty()) return out;
        if (!candidates_.empty()) {
            const int total = static_cast<int>(candidates_.size());
            const int pageStart = page_ * kPageSize;
            const int pageEnd = std::min(pageStart + kPageSize, total);
            const int count = pageEnd - pageStart;
            if (count > 0) {
                if (!navActive_) {
                    navActive_ = true;
                    if (selected_ < static_cast<size_t>(pageStart) ||
                        selected_ >= static_cast<size_t>(pageEnd)) {
                        selected_ = static_cast<size_t>(pageStart);
                    }
                }
                int local = static_cast<int>(selected_) - pageStart;
                if (local < 0 || local >= count) local = 0;
                local = (local + 1) % count;
                selected_ = static_cast<size_t>(pageStart + local);
            }
        }
        out.eaten = true;
        return out;
    }

    if (in.vk == VK_LEFT || in.vk == VK_RIGHT || in.vk == VK_UP || in.vk == VK_DOWN) {
        if (buffer_.empty()) return out;
        if (!candidates_.empty()) {
            if (in.vk == VK_LEFT) MoveCandidateSelection(-1, 0);
            else if (in.vk == VK_RIGHT) MoveCandidateSelection(1, 0);
            else if (in.vk == VK_UP) MoveCandidateSelection(0, -1);
            else MoveCandidateSelection(0, 1);
        }
        out.eaten = true;
        return out;
    }

    if (in.vk == VK_OEM_MINUS || in.vk == VK_OEM_PLUS) {
        if (!buffer_.empty()) {
            PageCandidates(in.vk == VK_OEM_MINUS ? -1 : 1);
            out.eaten = true;
            return out;
        }
        if (in.vk == VK_OEM_PLUS || in.shift) return out;
        // An idle '-' starts the standalone syllable ㄦ. While composing it
        // is the previous-page key; use '\' as an alias for ㄦ mid-input.
        // Shift+'-' at idle passes through as an ordinary underscore.
    }

    if (in.vk == VK_PRIOR || in.vk == VK_NEXT) {
        if (!buffer_.empty()) {
            PageCandidates(in.vk == VK_PRIOR ? -1 : 1);
            out.eaten = true;
            return out;
        }
        return out;
    }

    if (in.vk == VK_SPACE || in.vk == VK_RETURN) {
        if (buffer_.empty()) return out;
        out.commitText = finalizeCurrent();
        out.eaten = true;
        return out;
    }

    std::wstring symbol;
    if (MapBopomofo(in.vk, symbol)) {
        HandleSymbol(symbol, in.vk, out);
        return out;
    }
    return out;
}

WindowState Engine::GetWindowState() const {
    WindowState state;
    if (longPressOpen_ && !longPressItems_.empty()) {
        state.visible = true;
        state.symbols = true;
        state.title = L"\u9577\u6309";
        state.items = &longPressItems_;
        state.page = 0;
        state.pageCount = 1;
        state.pageStart = 0;
        state.itemCount = static_cast<int>(longPressItems_.size());
        state.selected = std::clamp(longPressSelected_, 0, state.itemCount - 1);
        return state;
    }
    if (symbolsOpen_ && !symbols_.empty()) {
        const int total = static_cast<int>(symbols_.size());
        const int pageCount = (total + kPageSize - 1) / kPageSize;
        const int page = std::clamp(symbolPage_, 0, std::max(0, pageCount - 1));
        const int pageStart = page * kPageSize;
        state.visible = true;
        state.symbols = true;
        state.title = L"符號";
        state.items = &symbols_;
        state.page = page;
        state.pageCount = pageCount;
        state.pageStart = pageStart;
        state.itemCount = std::max(0, std::min(kPageSize, total - pageStart));
        state.selected = std::clamp(symbolSelected_, 0, std::max(0, state.itemCount - 1));
        return state;
    }
    if (!buffer_.empty() && !candidates_.empty()) {
        const int total = static_cast<int>(candidates_.size());
        const int pageCount = (total + kPageSize - 1) / kPageSize;
        const int page = std::clamp(page_, 0, std::max(0, pageCount - 1));
        const int pageStart = page * kPageSize;
        state.visible = true;
        state.symbols = false;
        state.title = buffer_;
        state.items = &candidates_;
        state.page = page;
        state.pageCount = pageCount;
        state.pageStart = pageStart;
        state.itemCount = std::max(0, std::min(kPageSize, total - pageStart));
        const int localSelected = static_cast<int>(selected_) - pageStart;
        state.selected = std::clamp(localSelected, 0, std::max(0, state.itemCount - 1));
        return state;
    }
    return state;
}

}  // namespace conime_win
