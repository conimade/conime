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

}  // namespace conime_win
