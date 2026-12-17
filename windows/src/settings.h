#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <string>

namespace conime_win {

constexpr int kDefaultCandidateFontSize = 21;
constexpr int kMinCandidateFontSize = 14;
constexpr int kMaxCandidateFontSize = 30;
constexpr wchar_t kDefaultCandidateFontFamily[] = L"Microsoft JhengHei UI";
constexpr COLORREF kDefaultCandidateBadgeColor = RGB(229, 57, 53);

constexpr wchar_t kSettingsWindowClass[] = L"ConimeSettingsWindowClass";

struct AppSettings {
    std::wstring scriptMode = L"tc";
    int candidateFontSize = kDefaultCandidateFontSize;
    std::wstring candidateFontFamily = kDefaultCandidateFontFamily;
    COLORREF candidateBadgeColor = kDefaultCandidateBadgeColor;
    bool showVirtualKeyboard = false;
};

int ClampCandidateFontSize(int size);
std::wstring NormalizeScriptMode(const std::wstring& value);
std::wstring NormalizeCandidateFontFamily(const std::wstring& value);
COLORREF NormalizeCandidateBadgeColor(COLORREF value);

AppSettings LoadSettings();
int LoadCandidateFontSize();
std::wstring LoadCandidateFontFamily();
COLORREF LoadCandidateBadgeColor();
bool LoadShowVirtualKeyboard();
bool SaveScriptMode(const std::wstring& value);
bool SaveCandidateFontSize(int size);
bool SaveCandidateFontFamily(const std::wstring& family);
bool SaveCandidateBadgeColor(COLORREF color);
bool SaveShowVirtualKeyboard(bool show);
bool SaveSettings(const AppSettings& settings);

UINT SettingsChangedMessage();
void NotifySettingsChanged();

// Opens conime_settings.exe next to the calling module, or brings an existing
// settings window to the foreground.
bool OpenSettingsApp();

// Starts conime_tray.exe next to the calling module if the tray helper is not
// already running.
bool EnsureTrayRunning();

}  // namespace conime_win
