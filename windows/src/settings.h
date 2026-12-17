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

constexpr wchar_t kSettingsWindowClass[] = L"ConimeSettingsWindowClass";

struct AppSettings {
    std::wstring scriptMode = L"tc";
    int candidateFontSize = kDefaultCandidateFontSize;
};

int ClampCandidateFontSize(int size);
std::wstring NormalizeScriptMode(const std::wstring& value);

AppSettings LoadSettings();
int LoadCandidateFontSize();
bool SaveScriptMode(const std::wstring& value);
bool SaveCandidateFontSize(int size);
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
