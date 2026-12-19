#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include "settings.h"

#include <functional>
#include <string>
#include <vector>

namespace conime_win {

struct WindowState;

// Edge of the candidate window that touches the virtual keyboard; the joined
// edge is drawn square so both windows appear as one seamless panel.
enum class WindowJoinEdge { kNone, kTop, kBottom };

class CandidateWindow {
public:
    CandidateWindow();
    ~CandidateWindow();

    bool Create(HINSTANCE instance);
    void Destroy();
    HWND hwnd() const { return hwnd_; }

    void Update(const WindowState& state, const RECT* anchor);
    void Hide();
    void ReloadSettings();
    // When the virtual keyboard is shown it renders the composition/page
    // header itself above its keys, so the candidate window only draws the
    // grid and sits directly below the keyboard.
    void SetHeaderVisible(bool visible);
    // Space above the candidate window reserved for the virtual keyboard; the
    // candidate is pushed down so the keyboard can always stay above it.
    void SetReservedAbove(int pixels);
    void SetJoinEdge(WindowJoinEdge edge);
    void SetSettingsChangedCallback(std::function<void()> callback);
    void SetItemClickedCallback(std::function<void(int)> callback);
    // Generic input timers (for example the long-press symbol chooser) share
    // the candidate window's message pump so the service needs no extra HWND.
    void SetTimerCallback(std::function<void(int)> callback);
    void StartTimer(int timerId, UINT elapseMs);
    void StopTimer(int timerId);

    // Selection animations. The first badge digit starts a top-to-bottom red
    // fill of the chosen column; the second digit commits the cell and plays a
    // left-to-right cyan row fill followed by the blue/white selection and the
    // scaled parabolic launch toward the caret.
    void StartColumnFill(int column);
    void CancelPendingSelection();
    // localIndex is the page-local cell selected for commit; badgeColumn and
    // badgeRow are 1-based coordinates for Shift+badge commits, or 0 otherwise.
    // typingSpeedFactor is 0..1 where higher means the user is typing faster.
    // Returns true when the commit is waiting for the SHIFT-selection delay
    // before it should be applied; the caller defers the edit and commits it
    // from SetCommitDelayCallback.
    bool StartCommitAnimation(int localIndex, int badgeColumn, int badgeRow,
                              double typingSpeedFactor);
    void SetCommitAnimationTarget(const RECT* caretScreen);
    void SetCommitDelayCallback(std::function<void()> callback);
    bool IsCommitAnimating() const { return commit_.active; }

private:
    struct CommitAnimation {
        bool active = false;
        bool gridHidden = false;
        bool badge = false;
        int column = 0;
        int row = 0;
        int localIndex = 0;
        std::wstring text;
        std::wstring title;
        std::vector<std::wstring> items;
        int page = 0;
        int pageCount = 0;
        int pageStart = 0;
        int itemCount = 0;
        int selected = 0;
        bool hasColumnFill = false;
        double columnStartMs = 0.0;
        int columnDurationMs = 0;
        double startMs = 0.0;
        int rowDurationMs = 0;
        int commitDelayMs = 0;
        bool delayNotified = false;
        int scaleDurationMs = 0;
        int scalePercent = 200;
        int parabolaMinHeight = 0;
        int parabolaMaxHeight = 0;
        int flightBaseDurationMs = 420;
        int typingSpeedInfluence = 100;
        double typingSpeedFactor = 0.0;
        int flightHeight = 0;
        double flightDurationMs = 0.0;
        RECT cellRect{};  // candidate-window client coordinates at commit time
        POINT startCenterScreen{};
        POINT targetScreen{};
        COLORREF columnColor = kDefaultColumnFillColor;
        COLORREF rowColor = kDefaultRowFillColor;
        COLORREF selectionColor = kDefaultSelectionColor;
        // Overlay window bounds in screen coordinates.
        int overlayX = 0;
        int overlayY = 0;
        int overlayW = 1;
        int overlayH = 1;
        double currentScale = 1.0;
        POINT currentCenterScreen{};
        bool overlayShown = false;
    };

    static LRESULT CALLBACK StaticWndProc(HWND hwnd, UINT message, WPARAM wParam, LPARAM lParam);
    static LRESULT CALLBACK StaticOverlayWndProc(HWND hwnd, UINT message, WPARAM wParam,
                                                 LPARAM lParam);
    LRESULT WndProc(UINT message, WPARAM wParam, LPARAM lParam);
    LRESULT OverlayWndProc(UINT message, WPARAM wParam, LPARAM lParam);

    void UpdateMetrics(int dpi);
    int GridTop() const;
    RECT CellRect(int localIndex) const;
    void RecreateBackBuffer(HDC reference);
    void Paint(HDC target);
    void PaintGrid(HDC dc, const std::wstring& title,
                   const std::vector<std::wstring>* items, int page, int pageCount,
                   int pageStart, int itemCount, int selected, int columnFill,
                   double columnProgress, int rowFill, double rowProgress,
                   COLORREF columnColor, COLORREF rowColor, COLORREF selectionColor);
    void PositionAndShow();

    void EnsureTimer();
    void StopTimerIfIdle();
    double PendingColumnProgress(double nowMs) const;
    double CommitRowProgress(double nowMs) const;
    double CommitColumnProgress(double nowMs) const;
    void TickAnimation();
    void PositionOverlayWindow(bool show);
    void UpdateCommitVisual(double nowMs);
    void FinishCommitAnimation();
    void PaintOverlay(HDC target);
    void RecreateOverlayBackBuffer(HDC reference);

    std::wstring class_name_;
    HWND hwnd_ = nullptr;
    std::wstring overlay_class_name_;
    HWND overlayHwnd_ = nullptr;
    HINSTANCE instance_ = nullptr;
    HDC memDc_ = nullptr;
    HBITMAP memBitmap_ = nullptr;
    HBITMAP oldBitmap_ = nullptr;
    int memWidth_ = 0;
    int memHeight_ = 0;
    HDC overlayMemDc_ = nullptr;
    HBITMAP overlayBitmap_ = nullptr;
    HBITMAP overlayOldBitmap_ = nullptr;
    int overlayMemWidth_ = 0;
    int overlayMemHeight_ = 0;
    HBRUSH overlayKeyBrush_ = nullptr;

    int dpi_ = 96;
    int candidateFontSize_ = 21;
    std::wstring candidateFontFamily_ = L"Microsoft JhengHei UI";
    COLORREF candidateBadgeColor_ = kDefaultCandidateBadgeColor;
    AnimationSettings animation_;
    int width_ = 0;
    int height_ = 0;
    int pad_ = 0;
    int gap_ = 0;
    int cellWidth_ = 0;
    int cellHeight_ = 0;
    int headerHeight_ = 0;
    int radius_ = 0;
    HFONT candidateFont_ = nullptr;
    HFONT headerFont_ = nullptr;
    HFONT badgeFont_ = nullptr;
    HBRUSH backgroundBrush_ = nullptr;
    HBRUSH cellBrush_ = nullptr;
    HBRUSH selectedBrush_ = nullptr;
    HBRUSH borderBrush_ = nullptr;
    HPEN borderPen_ = nullptr;

    bool visible_ = false;
    bool headerVisible_ = true;
    int reservedAbove_ = 0;
    WindowJoinEdge joinEdge_ = WindowJoinEdge::kNone;
    bool symbols_ = false;
    std::wstring title_;
    std::vector<std::wstring> snapshotItems_;
    const std::vector<std::wstring>* items_ = nullptr;
    int page_ = 0;
    int pageCount_ = 0;
    int pageStart_ = 0;
    int itemCount_ = 0;
    int selected_ = 0;
    RECT anchor_{};
    bool hasAnchor_ = false;
    std::function<void()> settingsChangedCallback_;
    std::function<void(int)> itemClickedCallback_;
    std::function<void(int)> timerCallback_;
    std::function<void()> commitDelayCallback_;

    // Pending first-digit column fill.
    int pendingColumn_ = 0;
    double columnStartMs_ = 0.0;
    int columnFillDurationMs_ = 0;
    CommitAnimation commit_;
    bool timerRunning_ = false;
};

}  // namespace conime_win
