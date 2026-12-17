#include "settings.h"

#include <string>

namespace conime_win {
namespace {

constexpr wchar_t kSettingsKey[] = L"Software\\Conime\\IME";
constexpr wchar_t kScriptModeValue[] = L"ScriptMode";
constexpr wchar_t kCandidateFontSizeValue[] = L"CandidateFontSize";
constexpr wchar_t kSettingsChangedMessageName[] = L"ConimeSettingsChangedMessage";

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

bool WriteValues(const AppSettings& settings, bool writeScript, bool writeFont) {
    HKEY key = nullptr;
    if (RegCreateKeyExW(HKEY_CURRENT_USER, kSettingsKey, 0, nullptr, 0,
                        KEY_SET_VALUE, nullptr, &key, nullptr) != ERROR_SUCCESS) {
        return false;
    }
    bool ok = true;
    if (writeScript) {
        const std::wstring normalized = NormalizeScriptMode(settings.scriptMode);
        const DWORD bytes = static_cast<DWORD>((normalized.size() + 1) * sizeof(wchar_t));
        if (RegSetValueExW(key, kScriptModeValue, 0, REG_SZ,
                           reinterpret_cast<const BYTE*>(normalized.c_str()), bytes) !=
            ERROR_SUCCESS) {
            ok = false;
        }
    }
    if (writeFont) {
        const DWORD value = static_cast<DWORD>(ClampCandidateFontSize(settings.candidateFontSize));
        if (RegSetValueExW(key, kCandidateFontSizeValue, 0, REG_DWORD,
                           reinterpret_cast<const BYTE*>(&value), sizeof(value)) !=
            ERROR_SUCCESS) {
            ok = false;
        }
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

std::wstring NormalizeScriptMode(const std::wstring& value) {
    if (_wcsicmp(value.c_str(), L"sc") == 0) return L"sc";
    if (_wcsicmp(value.c_str(), L"tc") == 0) return L"tc";
    if (_wcsicmp(value.c_str(), L"tc_sc") == 0) return L"tc_sc";
    if (_wcsicmp(value.c_str(), L"sc_tc") == 0) return L"sc_tc";
    return L"tc";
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
    return settings;
}

int LoadCandidateFontSize() {
    DWORD font = 0;
    if (!ReadDword(kCandidateFontSizeValue, font)) return kDefaultCandidateFontSize;
    if (font > static_cast<DWORD>(kMaxCandidateFontSize)) return kMaxCandidateFontSize;
    return ClampCandidateFontSize(static_cast<int>(font));
}

bool SaveScriptMode(const std::wstring& value) {
    AppSettings settings;
    settings.scriptMode = value;
    return WriteValues(settings, true, false);
}

bool SaveCandidateFontSize(int size) {
    AppSettings settings;
    settings.candidateFontSize = size;
    return WriteValues(settings, false, true);
}

bool SaveSettings(const AppSettings& settings) {
    return WriteValues(settings, true, true);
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

}  // namespace conime_win
