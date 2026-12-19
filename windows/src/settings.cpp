#include "settings.h"

#include <shellapi.h>

#include <algorithm>
#include <cwctype>
#include <string>
#include <utility>
#include <vector>

namespace conime_win {
namespace {

constexpr wchar_t kSettingsKey[] = L"Software\\Conime\\IME";
constexpr wchar_t kScriptModeValue[] = L"ScriptMode";
constexpr wchar_t kCandidateFontSizeValue[] = L"CandidateFontSize";
constexpr wchar_t kCandidateFontFamilyValue[] = L"CandidateFontFamily";
constexpr wchar_t kCandidateBadgeColorValue[] = L"CandidateBadgeColor";
constexpr wchar_t kShowVirtualKeyboardValue[] = L"ShowVirtualKeyboard";
constexpr wchar_t kFullWidthSymbolsValue[] = L"FullWidthSymbols";
constexpr wchar_t kAnimationsEnabledValue[] = L"AnimationsEnabled";
constexpr wchar_t kColumnFillDurationValue[] = L"ColumnFillDurationMs";
constexpr wchar_t kRowFillDurationValue[] = L"RowFillDurationMs";
constexpr wchar_t kColumnFillColorValue[] = L"ColumnFillColor";
constexpr wchar_t kRowFillColorValue[] = L"RowFillColor";
constexpr wchar_t kSelectionColorValue[] = L"SelectionColor";
constexpr wchar_t kCommitDelayValue[] = L"CommitDelayMs";
constexpr wchar_t kScaleDurationValue[] = L"ScaleDurationMs";
constexpr wchar_t kScalePercentValue[] = L"ScalePercent";
constexpr wchar_t kParabolaMinHeightValue[] = L"ParabolaMinHeight";
constexpr wchar_t kParabolaMaxHeightValue[] = L"ParabolaMaxHeight";
constexpr wchar_t kFlightBaseDurationValue[] = L"FlightBaseDurationMs";
constexpr wchar_t kTypingSpeedInfluenceValue[] = L"TypingSpeedInfluence";
constexpr wchar_t kSettingsChangedMessageName[] = L"ConimeSettingsChangedMessage";
constexpr wchar_t kTrayMutexName[] = L"Local\\ConimeTraySingleton";

std::wstring ModuleDirectory() {
    HMODULE module = nullptr;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                                GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                            reinterpret_cast<LPCWSTR>(&ModuleDirectory), &module)) {
        return {};
    }
    wchar_t buffer[MAX_PATH * 2] = {};
    const DWORD length = GetModuleFileNameW(module, buffer, static_cast<DWORD>(std::size(buffer)));
    if (length == 0 || length >= std::size(buffer)) return {};
    std::wstring path(buffer, length);
    const size_t slash = path.find_last_of(L"\\/");
    if (slash == std::wstring::npos) return path;
    return path.substr(0, slash);
}

bool ReadString(const wchar_t* name, std::wstring& out) {
    DWORD type = 0;
    DWORD bytes = 0;
    LSTATUS status = RegGetValueW(HKEY_CURRENT_USER, kSettingsKey, name,
                                  RRF_RT_REG_SZ, &type, nullptr, &bytes);
    if (status != ERROR_SUCCESS || bytes == 0) return false;
    std::wstring buffer(bytes / sizeof(wchar_t), L'\0');
    status = RegGetValueW(HKEY_CURRENT_USER, kSettingsKey, name,
                          RRF_RT_REG_SZ, &type, buffer.data(), &bytes);
    if (status != ERROR_SUCCESS) return false;
    const size_t terminator = buffer.find(L'\0');
    if (terminator != std::wstring::npos) buffer.resize(terminator);
    out = std::move(buffer);
    return true;
}

bool ReadDword(const wchar_t* name, DWORD& out) {
    DWORD value = 0;
    DWORD bytes = sizeof(value);
    DWORD type = 0;
    const LSTATUS status = RegGetValueW(HKEY_CURRENT_USER, kSettingsKey, name,
                                        RRF_RT_REG_DWORD, &type, &value, &bytes);
    if (status != ERROR_SUCCESS) return false;
    out = value;
    return true;
}

bool WriteValues(const AppSettings& settings, bool writeScript, bool writeFontSize,
                 bool writeFontFamily, bool writeBadgeColor, bool writeVirtualKeyboard,
                 bool writeAnimation, bool writeFullWidthSymbols) {
    HKEY key = nullptr;
    if (RegCreateKeyExW(HKEY_CURRENT_USER, kSettingsKey, 0, nullptr, 0,
                        KEY_SET_VALUE, nullptr, &key, nullptr) != ERROR_SUCCESS) {
        return false;
    }
    bool ok = true;
    auto writeDword = [&](const wchar_t* name, DWORD value) {
        if (RegSetValueExW(key, name, 0, REG_DWORD,
                           reinterpret_cast<const BYTE*>(&value), sizeof(value)) !=
            ERROR_SUCCESS) {
            ok = false;
        }
    };
    if (writeScript) {
        const std::wstring normalized = NormalizeScriptMode(settings.scriptMode);
        const DWORD bytes = static_cast<DWORD>((normalized.size() + 1) * sizeof(wchar_t));
        if (RegSetValueExW(key, kScriptModeValue, 0, REG_SZ,
                           reinterpret_cast<const BYTE*>(normalized.c_str()), bytes) !=
            ERROR_SUCCESS) {
            ok = false;
        }
    }
    if (writeFontSize) {
        const DWORD value = static_cast<DWORD>(ClampCandidateFontSize(settings.candidateFontSize));
        if (RegSetValueExW(key, kCandidateFontSizeValue, 0, REG_DWORD,
                           reinterpret_cast<const BYTE*>(&value), sizeof(value)) !=
            ERROR_SUCCESS) {
            ok = false;
        }
    }
    if (writeFontFamily) {
        const std::wstring normalized = NormalizeCandidateFontFamily(settings.candidateFontFamily);
        const DWORD bytes = static_cast<DWORD>((normalized.size() + 1) * sizeof(wchar_t));
        if (RegSetValueExW(key, kCandidateFontFamilyValue, 0, REG_SZ,
                           reinterpret_cast<const BYTE*>(normalized.c_str()), bytes) !=
            ERROR_SUCCESS) {
            ok = false;
        }
    }
    if (writeBadgeColor) {
        const DWORD value = static_cast<DWORD>(NormalizeCandidateBadgeColor(settings.candidateBadgeColor));
        if (RegSetValueExW(key, kCandidateBadgeColorValue, 0, REG_DWORD,
                           reinterpret_cast<const BYTE*>(&value), sizeof(value)) !=
            ERROR_SUCCESS) {
            ok = false;
        }
    }
    if (writeVirtualKeyboard) {
        const DWORD value = settings.showVirtualKeyboard ? 1 : 0;
        if (RegSetValueExW(key, kShowVirtualKeyboardValue, 0, REG_DWORD,
                           reinterpret_cast<const BYTE*>(&value), sizeof(value)) !=
            ERROR_SUCCESS) {
            ok = false;
        }
    }
    if (writeFullWidthSymbols) {
        const DWORD value = settings.fullWidthSymbols ? 1 : 0;
        if (RegSetValueExW(key, kFullWidthSymbolsValue, 0, REG_DWORD,
                           reinterpret_cast<const BYTE*>(&value), sizeof(value)) !=
            ERROR_SUCCESS) {
            ok = false;
        }
    }
    if (writeAnimation) {
        AnimationSettings animation = settings.animation;
        NormalizeAnimationSettings(animation);
        writeDword(kAnimationsEnabledValue, animation.enabled ? 1u : 0u);
        writeDword(kColumnFillDurationValue,
                   static_cast<DWORD>(animation.columnFillDurationMs));
        writeDword(kRowFillDurationValue,
                   static_cast<DWORD>(animation.rowFillDurationMs));
        writeDword(kColumnFillColorValue, static_cast<DWORD>(animation.columnFillColor));
        writeDword(kRowFillColorValue, static_cast<DWORD>(animation.rowFillColor));
        writeDword(kSelectionColorValue, static_cast<DWORD>(animation.selectionColor));
        writeDword(kCommitDelayValue, static_cast<DWORD>(animation.commitDelayMs));
        writeDword(kScaleDurationValue, static_cast<DWORD>(animation.scaleDurationMs));
        writeDword(kScalePercentValue, static_cast<DWORD>(animation.scalePercent));
        writeDword(kParabolaMinHeightValue,
                   static_cast<DWORD>(animation.parabolaMinHeight));
        writeDword(kParabolaMaxHeightValue,
                   static_cast<DWORD>(animation.parabolaMaxHeight));
        writeDword(kFlightBaseDurationValue,
                   static_cast<DWORD>(animation.flightBaseDurationMs));
        writeDword(kTypingSpeedInfluenceValue,
                   static_cast<DWORD>(animation.typingSpeedInfluence));
    }
    RegCloseKey(key);
    return ok;
}

}  // namespace

int ClampCandidateFontSize(int size) {
    if (size < kMinCandidateFontSize) return kMinCandidateFontSize;
    if (size > kMaxCandidateFontSize) return kMaxCandidateFontSize;
    return size;
}

int ClampFillDurationMs(int value) {
    if (value < 0) return 0;
    if (value > kMaxFillDurationMs) return kMaxFillDurationMs;
    return value;
}

int ClampCommitDelayMs(int value) {
    if (value < 0) return 0;
    if (value > kMaxCommitDelayMs) return kMaxCommitDelayMs;
    return value;
}

int ClampScaleDurationMs(int value) {
    if (value < 0) return 0;
    if (value > kMaxScaleDurationMs) return kMaxScaleDurationMs;
    return value;
}

int ClampScalePercent(int value) {
    if (value < kMinScalePercent) return kMinScalePercent;
    if (value > kMaxScalePercent) return kMaxScalePercent;
    return value;
}

int ClampParabolaHeight(int value) {
    if (value < 0) return 0;
    if (value > kMaxParabolaHeight) return kMaxParabolaHeight;
    return value;
}

int ClampFlightDurationMs(int value) {
    if (value < kMinFlightDurationMs) return kMinFlightDurationMs;
    if (value > kMaxFlightDurationMs) return kMaxFlightDurationMs;
    return value;
}

int ClampTypingSpeedInfluence(int value) {
    if (value < 0) return 0;
    if (value > kMaxTypingSpeedInfluence) return kMaxTypingSpeedInfluence;
    return value;
}

void NormalizeAnimationSettings(AnimationSettings& settings) {
    settings.columnFillDurationMs = ClampFillDurationMs(settings.columnFillDurationMs);
    settings.rowFillDurationMs = ClampFillDurationMs(settings.rowFillDurationMs);
    settings.columnFillColor = NormalizeCandidateBadgeColor(settings.columnFillColor);
    settings.rowFillColor = NormalizeCandidateBadgeColor(settings.rowFillColor);
    settings.selectionColor = NormalizeCandidateBadgeColor(settings.selectionColor);
    settings.commitDelayMs = ClampCommitDelayMs(settings.commitDelayMs);
    settings.scaleDurationMs = ClampScaleDurationMs(settings.scaleDurationMs);
    settings.scalePercent = ClampScalePercent(settings.scalePercent);
    settings.parabolaMinHeight = ClampParabolaHeight(settings.parabolaMinHeight);
    settings.parabolaMaxHeight = ClampParabolaHeight(settings.parabolaMaxHeight);
    if (settings.parabolaMinHeight > settings.parabolaMaxHeight) {
        std::swap(settings.parabolaMinHeight, settings.parabolaMaxHeight);
    }
    settings.flightBaseDurationMs = ClampFlightDurationMs(settings.flightBaseDurationMs);
    settings.typingSpeedInfluence =
        ClampTypingSpeedInfluence(settings.typingSpeedInfluence);
}

std::wstring NormalizeScriptMode(const std::wstring& value) {
    if (_wcsicmp(value.c_str(), L"sc") == 0) return L"sc";
    if (_wcsicmp(value.c_str(), L"tc") == 0) return L"tc";
    if (_wcsicmp(value.c_str(), L"tc_sc") == 0) return L"tc_sc";
    if (_wcsicmp(value.c_str(), L"sc_tc") == 0) return L"sc_tc";
    return L"tc";
}

COLORREF NormalizeCandidateBadgeColor(COLORREF value) {
    return value & 0x00FFFFFFu;
}

std::wstring NormalizeCandidateFontFamily(const std::wstring& value) {
    size_t start = 0;
    size_t end = value.size();
    while (start < end && iswspace(value[start])) ++start;
    while (end > start && iswspace(value[end - 1])) --end;
    std::wstring family = value.substr(start, end - start);
    if (family.empty()) return kDefaultCandidateFontFamily;
    if (family.size() >= LF_FACESIZE) family.resize(LF_FACESIZE - 1);
    return family;
}

AppSettings LoadSettings() {
    AppSettings settings;
    std::wstring script;
    if (ReadString(kScriptModeValue, script)) {
        settings.scriptMode = NormalizeScriptMode(script);
    }
    DWORD font = 0;
    if (ReadDword(kCandidateFontSizeValue, font)) {
        if (font > static_cast<DWORD>(kMaxCandidateFontSize)) {
            settings.candidateFontSize = kMaxCandidateFontSize;
        } else {
            settings.candidateFontSize = ClampCandidateFontSize(static_cast<int>(font));
        }
    }
    std::wstring fontFamily;
    if (ReadString(kCandidateFontFamilyValue, fontFamily)) {
        settings.candidateFontFamily = NormalizeCandidateFontFamily(fontFamily);
    }
    DWORD badgeColor = 0;
    if (ReadDword(kCandidateBadgeColorValue, badgeColor)) {
        settings.candidateBadgeColor =
            NormalizeCandidateBadgeColor(static_cast<COLORREF>(badgeColor));
    }
    DWORD showVirtualKeyboard = 0;
    if (ReadDword(kShowVirtualKeyboardValue, showVirtualKeyboard)) {
        settings.showVirtualKeyboard = showVirtualKeyboard != 0;
    }
    DWORD fullWidthSymbols = 0;
    if (ReadDword(kFullWidthSymbolsValue, fullWidthSymbols)) {
        settings.fullWidthSymbols = fullWidthSymbols != 0;
    }
    settings.animation = LoadAnimationSettings();
    return settings;
}

int LoadCandidateFontSize() {
    DWORD font = 0;
    if (!ReadDword(kCandidateFontSizeValue, font)) return kDefaultCandidateFontSize;
    if (font > static_cast<DWORD>(kMaxCandidateFontSize)) return kMaxCandidateFontSize;
    return ClampCandidateFontSize(static_cast<int>(font));
}

std::wstring LoadCandidateFontFamily() {
    std::wstring family;
    if (!ReadString(kCandidateFontFamilyValue, family)) return kDefaultCandidateFontFamily;
    return NormalizeCandidateFontFamily(family);
}

COLORREF LoadCandidateBadgeColor() {
    DWORD value = 0;
    if (!ReadDword(kCandidateBadgeColorValue, value)) return kDefaultCandidateBadgeColor;
    return NormalizeCandidateBadgeColor(static_cast<COLORREF>(value));
}

bool LoadShowVirtualKeyboard() {
    DWORD value = 0;
    if (!ReadDword(kShowVirtualKeyboardValue, value)) return false;
    return value != 0;
}

bool LoadFullWidthSymbols() {
    DWORD value = 0;
    if (!ReadDword(kFullWidthSymbolsValue, value)) return true;
    return value != 0;
}

AnimationSettings LoadAnimationSettings() {
    AnimationSettings settings;
    DWORD value = 0;
    if (ReadDword(kAnimationsEnabledValue, value)) settings.enabled = value != 0;
    if (ReadDword(kColumnFillDurationValue, value)) {
        settings.columnFillDurationMs = ClampFillDurationMs(static_cast<int>(value));
    }
    if (ReadDword(kRowFillDurationValue, value)) {
        settings.rowFillDurationMs = ClampFillDurationMs(static_cast<int>(value));
    }
    if (ReadDword(kColumnFillColorValue, value)) {
        settings.columnFillColor =
            NormalizeCandidateBadgeColor(static_cast<COLORREF>(value));
    }
    if (ReadDword(kRowFillColorValue, value)) {
        settings.rowFillColor = NormalizeCandidateBadgeColor(static_cast<COLORREF>(value));
    }
    if (ReadDword(kSelectionColorValue, value)) {
        settings.selectionColor = NormalizeCandidateBadgeColor(static_cast<COLORREF>(value));
    }
    if (ReadDword(kCommitDelayValue, value)) {
        settings.commitDelayMs = ClampCommitDelayMs(static_cast<int>(value));
    }
    if (ReadDword(kScaleDurationValue, value)) {
        settings.scaleDurationMs = ClampScaleDurationMs(static_cast<int>(value));
    }
    if (ReadDword(kScalePercentValue, value)) {
        settings.scalePercent = ClampScalePercent(static_cast<int>(value));
    }
    if (ReadDword(kParabolaMinHeightValue, value)) {
        settings.parabolaMinHeight = ClampParabolaHeight(static_cast<int>(value));
    }
    if (ReadDword(kParabolaMaxHeightValue, value)) {
        settings.parabolaMaxHeight = ClampParabolaHeight(static_cast<int>(value));
    }
    if (ReadDword(kFlightBaseDurationValue, value)) {
        settings.flightBaseDurationMs = ClampFlightDurationMs(static_cast<int>(value));
    }
    if (ReadDword(kTypingSpeedInfluenceValue, value)) {
        settings.typingSpeedInfluence =
            ClampTypingSpeedInfluence(static_cast<int>(value));
    }
    NormalizeAnimationSettings(settings);
    return settings;
}

bool SaveScriptMode(const std::wstring& value) {
    AppSettings settings;
    settings.scriptMode = value;
    return WriteValues(settings, true, false, false, false, false, false, false);
}

bool SaveCandidateFontSize(int size) {
    AppSettings settings;
    settings.candidateFontSize = size;
    return WriteValues(settings, false, true, false, false, false, false, false);
}

bool SaveCandidateFontFamily(const std::wstring& family) {
    AppSettings settings;
    settings.candidateFontFamily = family;
    return WriteValues(settings, false, false, true, false, false, false, false);
}

bool SaveCandidateBadgeColor(COLORREF color) {
    AppSettings settings;
    settings.candidateBadgeColor = color;
    return WriteValues(settings, false, false, false, true, false, false, false);
}

bool SaveShowVirtualKeyboard(bool show) {
    AppSettings settings;
    settings.showVirtualKeyboard = show;
    return WriteValues(settings, false, false, false, false, true, false, false);
}

bool SaveSettings(const AppSettings& settings) {
    return WriteValues(settings, true, true, true, true, true, true, true);
}

UINT SettingsChangedMessage() {
    static const UINT message = RegisterWindowMessageW(kSettingsChangedMessageName);
    return message;
}

void NotifySettingsChanged() {
    const UINT message = SettingsChangedMessage();
    if (message != 0) {
        PostMessageW(HWND_BROADCAST, message, 0, 0);
    }
}

bool OpenSettingsApp() {
    HWND existing = FindWindowW(kSettingsWindowClass, nullptr);
    if (existing != nullptr) {
        if (IsIconic(existing)) {
            ShowWindow(existing, SW_RESTORE);
        } else {
            ShowWindow(existing, SW_SHOW);
        }
        SetForegroundWindow(existing);
        return true;
    }

    const std::wstring directory = ModuleDirectory();
    if (directory.empty()) return false;
    const std::wstring exe = directory + L"\\conime_settings.exe";
    if (GetFileAttributesW(exe.c_str()) == INVALID_FILE_ATTRIBUTES) return false;
    const HINSTANCE result =
        ShellExecuteW(nullptr, L"open", exe.c_str(), nullptr, directory.c_str(), SW_SHOWNORMAL);
    return reinterpret_cast<INT_PTR>(result) > 32;
}

bool EnsureTrayRunning() {
    HANDLE mutex = OpenMutexW(SYNCHRONIZE, FALSE, kTrayMutexName);
    if (mutex != nullptr) {
        CloseHandle(mutex);
        return true;
    }

    const std::wstring directory = ModuleDirectory();
    if (directory.empty()) return false;
    const std::wstring exe = directory + L"\\conime_tray.exe";
    if (GetFileAttributesW(exe.c_str()) == INVALID_FILE_ATTRIBUTES) return false;

    std::wstring command = L"\"" + exe + L"\"";
    std::vector<wchar_t> mutableCommand(command.begin(), command.end());
    mutableCommand.push_back(L'\0');
    STARTUPINFOW startup{};
    startup.cb = sizeof(startup);
    PROCESS_INFORMATION process{};
    if (!CreateProcessW(exe.c_str(), mutableCommand.data(), nullptr, nullptr, FALSE,
                        CREATE_NO_WINDOW, nullptr, directory.c_str(), &startup, &process)) {
        return false;
    }
    CloseHandle(process.hThread);
    CloseHandle(process.hProcess);
    return true;
}

}  // namespace conime_win
