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

// Selection and commit animation defaults. Durations are in milliseconds,
// heights are in logical pixels at 96 DPI and percentage values are integers.
constexpr COLORREF kDefaultColumnFillColor = RGB(229, 57, 53);   // red
constexpr COLORREF kDefaultRowFillColor = RGB(0, 188, 212);      // cyan
constexpr COLORREF kDefaultSelectionColor = RGB(47, 107, 255);   // blue
constexpr int kDefaultColumnFillDurationMs = 220;
constexpr int kDefaultRowFillDurationMs = 220;
constexpr int kDefaultCommitDelayMs = 350;
constexpr int kDefaultScaleDurationMs = 100;
constexpr int kDefaultScalePercent = 200;
constexpr int kDefaultParabolaMinHeight = 40;
constexpr int kDefaultParabolaMaxHeight = 180;
constexpr int kDefaultFlightBaseDurationMs = 420;
constexpr int kDefaultTypingSpeedInfluence = 100;

constexpr int kMaxFillDurationMs = 2000;
constexpr int kMaxCommitDelayMs = 2000;
constexpr int kMaxScaleDurationMs = 1000;
constexpr int kMinScalePercent = 100;
constexpr int kMaxScalePercent = 400;
constexpr int kMaxParabolaHeight = 800;
constexpr int kMinFlightDurationMs = 100;
constexpr int kMaxFlightDurationMs = 2000;
constexpr int kMaxTypingSpeedInfluence = 100;

constexpr wchar_t kSettingsWindowClass[] = L"ConimeSettingsWindowClass";

struct AnimationSettings {
    bool enabled = true;
    int columnFillDurationMs = kDefaultColumnFillDurationMs;
    int rowFillDurationMs = kDefaultRowFillDurationMs;
    COLORREF columnFillColor = kDefaultColumnFillColor;
    COLORREF rowFillColor = kDefaultRowFillColor;
    COLORREF selectionColor = kDefaultSelectionColor;
    int commitDelayMs = kDefaultCommitDelayMs;
    int scaleDurationMs = kDefaultScaleDurationMs;
    int scalePercent = kDefaultScalePercent;
    int parabolaMinHeight = kDefaultParabolaMinHeight;
    int parabolaMaxHeight = kDefaultParabolaMaxHeight;
    int flightBaseDurationMs = kDefaultFlightBaseDurationMs;
    int typingSpeedInfluence = kDefaultTypingSpeedInfluence;
};

struct AppSettings {
    std::wstring scriptMode = L"tc";
    int candidateFontSize = kDefaultCandidateFontSize;
    std::wstring candidateFontFamily = kDefaultCandidateFontFamily;
    COLORREF candidateBadgeColor = kDefaultCandidateBadgeColor;
    bool showVirtualKeyboard = false;
    bool fullWidthSymbols = true;
    AnimationSettings animation;
};

int ClampCandidateFontSize(int size);
int ClampFillDurationMs(int value);
int ClampCommitDelayMs(int value);
int ClampScaleDurationMs(int value);
int ClampScalePercent(int value);
int ClampParabolaHeight(int value);
int ClampFlightDurationMs(int value);
int ClampTypingSpeedInfluence(int value);
void NormalizeAnimationSettings(AnimationSettings& settings);
std::wstring NormalizeScriptMode(const std::wstring& value);
std::wstring NormalizeCandidateFontFamily(const std::wstring& value);
COLORREF NormalizeCandidateBadgeColor(COLORREF value);

AppSettings LoadSettings();
int LoadCandidateFontSize();
std::wstring LoadCandidateFontFamily();
COLORREF LoadCandidateBadgeColor();
bool LoadShowVirtualKeyboard();
bool LoadFullWidthSymbols();
AnimationSettings LoadAnimationSettings();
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
