#include <windows.h>

#include "candidate_window.h"
#include "engine.h"
#include "settings.h"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <cwctype>
#include <random>
#include <utility>

#include <cstdio>

namespace conime_win {
namespace {

constexpr wchar_t kWindowClass[] = L"ConimeCandidateWindowClass";
constexpr wchar_t kOverlayWindowClass[] = L"ConimeCommitOverlayWindowClass";
constexpr UINT_PTR kAnimationTimerId = 1;
constexpr UINT kAnimationTimerIntervalMs = 15;
constexpr COLORREF kOverlayKeyColor = RGB(255, 0, 255);

std::wstring MakeWindowClass(const wchar_t* base, HINSTANCE instance) {
    wchar_t path[MAX_PATH * 4] = {};
    const DWORD length = GetModuleFileNameW(instance, path, static_cast<DWORD>(std::size(path)));
    if (length == 0 || length >= std::size(path)) return base;
    uint64_t hash = 1469598103934665603ull;
    for (DWORD i = 0; i < length; ++i) {
        hash ^= static_cast<uint64_t>(towlower(path[i]));
        hash *= 1099511628211ull;
    }
    wchar_t suffix[32] = {};
    swprintf_s(suffix, L"_%016llX", static_cast<unsigned long long>(hash));
    return std::wstring(base) + suffix;
}

double NowMs() {
    static const auto origin = std::chrono::steady_clock::now();
    return std::chrono::duration<double, std::milli>(
               std::chrono::steady_clock::now() - origin)
        .count();
}

int RandomFlightHeight(int minHeight, int maxHeight) {
    if (maxHeight < minHeight) std::swap(minHeight, maxHeight);
    if (maxHeight <= minHeight) return std::max(0, minHeight);
    static std::mt19937 rng([] {
        std::random_device rd;
        return static_cast<unsigned int>(
            (static_cast<uint64_t>(rd()) << 32) ^ static_cast<uint64_t>(rd()) ^
            static_cast<uint64_t>(GetTickCount64()));
    }());
    std::uniform_int_distribution<int> distribution(minHeight, maxHeight);
    return distribution(rng);
}

constexpr COLORREF kBackgroundColor = RGB(238, 242, 247);
constexpr COLORREF kCellColor = RGB(255, 255, 255);
constexpr COLORREF kBorderColor = RGB(220, 226, 234);
constexpr COLORREF kTextColor = RGB(31, 35, 40);
constexpr COLORREF kHeaderTextColor = RGB(94, 104, 119);
constexpr COLORREF kSelectedColor = kDefaultSelectionColor;
constexpr COLORREF kSelectedTextColor = RGB(255, 255, 255);

int Scale(int value, int dpi) {
    return MulDiv(value, dpi, 96);
}

bool SameAnimationSettings(const AnimationSettings& left, const AnimationSettings& right) {
    return left.enabled == right.enabled &&
           left.columnFillDurationMs == right.columnFillDurationMs &&
           left.rowFillDurationMs == right.rowFillDurationMs &&
           left.columnFillColor == right.columnFillColor &&
           left.rowFillColor == right.rowFillColor &&
           left.selectionColor == right.selectionColor &&
           left.commitDelayMs == right.commitDelayMs &&
           left.scaleDurationMs == right.scaleDurationMs &&
           left.scalePercent == right.scalePercent &&
           left.parabolaMinHeight == right.parabolaMinHeight &&
           left.parabolaMaxHeight == right.parabolaMaxHeight &&
           left.flightBaseDurationMs == right.flightBaseDurationMs &&
           left.typingSpeedInfluence == right.typingSpeedInfluence;
}

double ComputeFlightDuration(double baseMs, int influencePercent, double speedFactor) {
    const double influence = std::clamp(influencePercent, 0, 100) / 100.0;
    const double factor = std::clamp(speedFactor, 0.0, 1.0);
    // Faster typing shortens the flight; at full influence and maximum typing
    // speed the flight is four times faster than the slow-typing baseline.
    double duration = baseMs * (1.0 - 0.75 * influence * factor);
    return std::max(40.0, duration);
}

POINT ParabolaPoint(POINT start, POINT target, int height, double t) {
    const double u = std::clamp(t, 0.0, 1.0);
    const double x = start.x + (target.x - start.x) * u;
    const double linearY = start.y + (target.y - start.y) * u;
    const double y = linearY - 4.0 * height * u * (1.0 - u);
    return POINT{static_cast<int>(std::lround(x)), static_cast<int>(std::lround(y))};
}

HRGN CreateWindowRegion(int width, int height, int radius, WindowJoinEdge joinEdge) {
    if (width <= 0 || height <= 0) return nullptr;
    HRGN region = CreateRoundRectRgn(0, 0, width + 1, height + 1,
                                     radius * 2, radius * 2);
    if (region == nullptr) return nullptr;
    if (joinEdge != WindowJoinEdge::kNone && radius > 0) {
        const int r = std::min(radius, std::min(width, height));
        const RECT square = joinEdge == WindowJoinEdge::kTop
                                ? RECT{0, 0, width + 1, r + 1}
                                : RECT{0, height - r, width + 1, height + 1};
        HRGN strip = CreateRectRgn(square.left, square.top, square.right, square.bottom);
        if (strip != nullptr) {
            CombineRgn(region, region, strip, RGN_OR);
            DeleteObject(strip);
        }
    }
    return region;
}

}  // namespace

CandidateWindow::CandidateWindow() = default;

CandidateWindow::~CandidateWindow() {
    Destroy();
}

bool CandidateWindow::Create(HINSTANCE instance) {
    if (hwnd_ != nullptr) return true;
    instance_ = instance;

    backgroundBrush_ = CreateSolidBrush(kBackgroundColor);
    cellBrush_ = CreateSolidBrush(kCellColor);
    selectedBrush_ = CreateSolidBrush(kSelectedColor);
    borderBrush_ = CreateSolidBrush(kBorderColor);
    borderPen_ = CreatePen(PS_SOLID, 1, kBorderColor);
    overlayKeyBrush_ = CreateSolidBrush(kOverlayKeyColor);

    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = StaticWndProc;
    wc.hInstance = instance_;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    class_name_ = MakeWindowClass(kWindowClass, instance_);
    wc.lpszClassName = class_name_.c_str();
    if (RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
        Destroy();
        return false;
    }

    hwnd_ = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
        class_name_.c_str(), L"", WS_POPUP, 0, 0, 0, 0,
        nullptr, nullptr, instance_, this);
    if (hwnd_ == nullptr) {
        Destroy();
        return false;
    }

    // Transparent click-through overlay used by the parabolic commit flight so
    // the sprite can leave the candidate window bounds and reach the caret.
    WNDCLASSEXW owc{};
    owc.cbSize = sizeof(owc);
    owc.style = CS_HREDRAW | CS_VREDRAW;
    owc.lpfnWndProc = StaticOverlayWndProc;
    owc.hInstance = instance_;
    owc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    overlay_class_name_ = MakeWindowClass(kOverlayWindowClass, instance_);
    owc.lpszClassName = overlay_class_name_.c_str();
    if (RegisterClassExW(&owc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS) {
        overlayHwnd_ = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TRANSPARENT |
                WS_EX_LAYERED,
            overlay_class_name_.c_str(), L"", WS_POPUP, 0, 0, 1, 1,
            nullptr, nullptr, instance_, this);
        if (overlayHwnd_ != nullptr) {
            SetLayeredWindowAttributes(overlayHwnd_, kOverlayKeyColor, 0, LWA_COLORKEY);
        }
    }

    candidateFontSize_ = LoadCandidateFontSize();
    candidateFontFamily_ = LoadCandidateFontFamily();
    candidateBadgeColor_ = LoadCandidateBadgeColor();
    animation_ = LoadAnimationSettings();
    UpdateMetrics(96);
    return true;
}

void CandidateWindow::Destroy() {
    if (hwnd_ != nullptr) {
        KillTimer(hwnd_, kAnimationTimerId);
        timerRunning_ = false;
    }
    commit_ = CommitAnimation{};
    commitDelayCallback_ = nullptr;
    timerCallback_ = nullptr;
    pendingColumn_ = 0;
    if (overlayHwnd_ != nullptr) {
        DestroyWindow(overlayHwnd_);
        overlayHwnd_ = nullptr;
    }
    if (overlayMemDc_ != nullptr) {
        if (overlayOldBitmap_ != nullptr) SelectObject(overlayMemDc_, overlayOldBitmap_);
        DeleteDC(overlayMemDc_);
        overlayMemDc_ = nullptr;
    }
    if (overlayBitmap_ != nullptr) {
        DeleteObject(overlayBitmap_);
        overlayBitmap_ = nullptr;
        overlayOldBitmap_ = nullptr;
    }
    if (overlayKeyBrush_ != nullptr) {
        DeleteObject(overlayKeyBrush_);
        overlayKeyBrush_ = nullptr;
    }
    if (hwnd_ != nullptr) {
        DestroyWindow(hwnd_);
        hwnd_ = nullptr;
    }
    if (memDc_ != nullptr) {
        if (oldBitmap_ != nullptr) SelectObject(memDc_, oldBitmap_);
        DeleteDC(memDc_);
        memDc_ = nullptr;
    }
    if (memBitmap_ != nullptr) {
        DeleteObject(memBitmap_);
        memBitmap_ = nullptr;
        oldBitmap_ = nullptr;
    }
    if (candidateFont_ != nullptr) {
        DeleteObject(candidateFont_);
        candidateFont_ = nullptr;
    }
    if (headerFont_ != nullptr) {
        DeleteObject(headerFont_);
        headerFont_ = nullptr;
    }
    if (badgeFont_ != nullptr) {
        DeleteObject(badgeFont_);
        badgeFont_ = nullptr;
    }
    if (backgroundBrush_ != nullptr) {
        DeleteObject(backgroundBrush_);
        backgroundBrush_ = nullptr;
    }
    if (cellBrush_ != nullptr) {
        DeleteObject(cellBrush_);
        cellBrush_ = nullptr;
    }
    if (selectedBrush_ != nullptr) {
        DeleteObject(selectedBrush_);
        selectedBrush_ = nullptr;
    }
    if (borderBrush_ != nullptr) {
        DeleteObject(borderBrush_);
        borderBrush_ = nullptr;
    }
    if (borderPen_ != nullptr) {
        DeleteObject(borderPen_);
        borderPen_ = nullptr;
    }
    if (!class_name_.empty() && instance_ != nullptr) {
        UnregisterClassW(class_name_.c_str(), instance_);
        class_name_.clear();
    }
    if (!overlay_class_name_.empty() && instance_ != nullptr) {
        UnregisterClassW(overlay_class_name_.c_str(), instance_);
        overlay_class_name_.clear();
    }
    joinEdge_ = WindowJoinEdge::kNone;
    memWidth_ = 0;
    memHeight_ = 0;
}

void CandidateWindow::UpdateMetrics(int dpi) {
    dpi_ = dpi > 0 ? dpi : 96;
    const int scaledFont = Scale(candidateFontSize_, dpi_);
    pad_ = Scale(8, dpi_);
    gap_ = Scale(4, dpi_);
    cellWidth_ = scaledFont * 2 + Scale(4, dpi_);
    cellHeight_ = scaledFont * 2 + Scale(2, dpi_);
    headerHeight_ = Scale(24, dpi_);
    radius_ = Scale(12, dpi_);
    width_ = pad_ * 2 + kGridCols * cellWidth_ + (kGridCols - 1) * gap_;
    height_ = pad_ * 2 + (headerVisible_ ? headerHeight_ + gap_ : 0) +
              kGridRows * cellHeight_ + (kGridRows - 1) * gap_;

    if (candidateFont_ != nullptr) {
        DeleteObject(candidateFont_);
        candidateFont_ = nullptr;
    }
    if (headerFont_ != nullptr) {
        DeleteObject(headerFont_);
        headerFont_ = nullptr;
    }
    if (badgeFont_ != nullptr) {
        DeleteObject(badgeFont_);
        badgeFont_ = nullptr;
    }
    candidateFont_ = CreateFontW(
        -scaledFont, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE,
        candidateFontFamily_.empty() ? kDefaultCandidateFontFamily
                                     : candidateFontFamily_.c_str());
    headerFont_ = CreateFontW(
        -Scale(12, dpi_), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Microsoft JhengHei UI");
    badgeFont_ = CreateFontW(
        -std::max(Scale(9, dpi_), scaledFont * 5 / 12), 0, 0, 0, FW_NORMAL,
        FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE,
        L"Microsoft JhengHei UI");

    if (hwnd_ != nullptr) {
        HRGN region = CreateWindowRegion(width_, height_, radius_, joinEdge_);
        if (region != nullptr && SetWindowRgn(hwnd_, region, TRUE) == 0) {
            DeleteObject(region);
        }
    }
    if (memBitmap_ != nullptr) {
        if (memDc_ != nullptr && oldBitmap_ != nullptr) {
            SelectObject(memDc_, oldBitmap_);
            oldBitmap_ = nullptr;
        }
        DeleteObject(memBitmap_);
        memBitmap_ = nullptr;
        memWidth_ = 0;
        memHeight_ = 0;
    }
}

int CandidateWindow::GridTop() const {
    return pad_ + (headerVisible_ ? headerHeight_ + gap_ : 0);
}

RECT CandidateWindow::CellRect(int localIndex) const {
    const int col = localIndex % kGridCols;
    const int row = localIndex / kGridCols;
    RECT cell{
        pad_ + col * (cellWidth_ + gap_),
        GridTop() + row * (cellHeight_ + gap_),
        0,
        0};
    cell.right = cell.left + cellWidth_;
    cell.bottom = cell.top + cellHeight_;
    return cell;
}

void CandidateWindow::SetHeaderVisible(bool visible) {
    if (headerVisible_ == visible) return;
    headerVisible_ = visible;
    if (hwnd_ == nullptr) return;
    UpdateMetrics(dpi_);
    if (visible_) {
        PositionAndShow();
        InvalidateRect(hwnd_, nullptr, FALSE);
    }
}

void CandidateWindow::SetReservedAbove(int pixels) {
    pixels = std::max(0, pixels);
    if (reservedAbove_ == pixels) return;
    reservedAbove_ = pixels;
    if (visible_) PositionAndShow();
}

void CandidateWindow::SetJoinEdge(WindowJoinEdge edge) {
    if (joinEdge_ == edge) return;
    joinEdge_ = edge;
    if (hwnd_ == nullptr || width_ <= 0 || height_ <= 0) return;
    HRGN region = CreateWindowRegion(width_, height_, radius_, joinEdge_);
    if (region != nullptr && SetWindowRgn(hwnd_, region, TRUE) == 0) {
        DeleteObject(region);
    }
}

void CandidateWindow::Update(const WindowState& state, const RECT* anchor) {
    if (!state.visible || state.items == nullptr || state.items->empty()) {
        Hide();
        return;
    }
    if (hwnd_ == nullptr) return;

    if (commit_.active) FinishCommitAnimation();
    visible_ = true;
    symbols_ = state.symbols;
    title_ = state.title;
    snapshotItems_.clear();
    if (state.items != nullptr && state.pageStart >= 0 &&
        state.pageStart <= static_cast<int>(state.items->size())) {
        const int available =
            static_cast<int>(state.items->size()) - state.pageStart;
        const int count = std::max(0, std::min(state.itemCount, available));
        snapshotItems_.assign(state.items->begin() + state.pageStart,
                              state.items->begin() + state.pageStart + count);
    }
    items_ = &snapshotItems_;
    page_ = state.page;
    pageCount_ = state.pageCount;
    pageStart_ = 0;
    itemCount_ = static_cast<int>(snapshotItems_.size());
    selected_ = state.selected;
    if (anchor != nullptr) {
        anchor_ = *anchor;
        hasAnchor_ = true;
    }

    ReloadSettings();
    const int dpi = GetDpiForWindow(hwnd_);
    if (dpi > 0 && dpi != dpi_) {
        UpdateMetrics(dpi);
    }
    PositionAndShow();
    InvalidateRect(hwnd_, nullptr, FALSE);
}

void CandidateWindow::Hide() {
    pendingColumn_ = 0;
    FinishCommitAnimation();
    visible_ = false;
    if (hwnd_ != nullptr) {
        KillTimer(hwnd_, kAnimationTimerId);
        timerRunning_ = false;
        if (IsWindowVisible(hwnd_)) ShowWindow(hwnd_, SW_HIDE);
    }
}

void CandidateWindow::ReloadSettings() {
    const int fontSize = LoadCandidateFontSize();
    const std::wstring fontFamily = LoadCandidateFontFamily();
    const COLORREF badgeColor = LoadCandidateBadgeColor();
    const AnimationSettings animation = LoadAnimationSettings();
    if (fontSize == candidateFontSize_ && fontFamily == candidateFontFamily_ &&
        badgeColor == candidateBadgeColor_ &&
        SameAnimationSettings(animation, animation_)) {
        return;
    }
    const bool metricsChanged =
        fontSize != candidateFontSize_ || fontFamily != candidateFontFamily_;
    candidateFontSize_ = fontSize;
    candidateFontFamily_ = fontFamily;
    candidateBadgeColor_ = badgeColor;
    animation_ = animation;
    if (!animation_.enabled) pendingColumn_ = 0;
    if (hwnd_ == nullptr) return;
    if (metricsChanged) UpdateMetrics(dpi_);
    if (visible_) {
        if (metricsChanged) PositionAndShow();
        InvalidateRect(hwnd_, nullptr, FALSE);
    }
}

void CandidateWindow::SetSettingsChangedCallback(std::function<void()> callback) {
    settingsChangedCallback_ = std::move(callback);
}

void CandidateWindow::SetItemClickedCallback(std::function<void(int)> callback) {
    itemClickedCallback_ = std::move(callback);
}

void CandidateWindow::SetTimerCallback(std::function<void(int)> callback) {
    timerCallback_ = std::move(callback);
}

void CandidateWindow::StartTimer(int timerId, UINT elapseMs) {
    if (hwnd_ == nullptr || timerId <= 0) return;
    SetTimer(hwnd_, static_cast<UINT_PTR>(timerId), elapseMs, nullptr);
}

void CandidateWindow::StopTimer(int timerId) {
    if (hwnd_ == nullptr || timerId <= 0) return;
    KillTimer(hwnd_, static_cast<UINT_PTR>(timerId));
}

// ------------------------------------------------------------------ animation

void CandidateWindow::EnsureTimer() {
    if (hwnd_ == nullptr || timerRunning_) return;
    if (SetTimer(hwnd_, kAnimationTimerId, kAnimationTimerIntervalMs, nullptr) != 0) {
        timerRunning_ = true;
    }
}

void CandidateWindow::StopTimerIfIdle() {
    if (!timerRunning_ || hwnd_ == nullptr) return;
    const bool pendingAnimating =
        pendingColumn_ > 0 && columnFillDurationMs_ > 0 &&
        PendingColumnProgress(NowMs()) < 1.0;
    if (!commit_.active && !pendingAnimating) {
        KillTimer(hwnd_, kAnimationTimerId);
        timerRunning_ = false;
    }
}

double CandidateWindow::PendingColumnProgress(double nowMs) const {
    if (pendingColumn_ <= 0) return 0.0;
    if (columnFillDurationMs_ <= 0) return 1.0;
    return std::clamp((nowMs - columnStartMs_) / static_cast<double>(columnFillDurationMs_),
                      0.0, 1.0);
}

double CandidateWindow::CommitColumnProgress(double nowMs) const {
    if (!commit_.hasColumnFill) return 0.0;
    if (commit_.columnDurationMs <= 0) return 1.0;
    return std::clamp((nowMs - commit_.columnStartMs) /
                          static_cast<double>(commit_.columnDurationMs),
                      0.0, 1.0);
}

double CandidateWindow::CommitRowProgress(double nowMs) const {
    if (!commit_.badge) return 1.0;
    if (commit_.rowDurationMs <= 0) return 1.0;
    return std::clamp((nowMs - commit_.startMs) /
                          static_cast<double>(commit_.rowDurationMs),
                      0.0, 1.0);
}

void CandidateWindow::StartColumnFill(int column) {
    if (!animation_.enabled || column < 1 || column > kGridCols) {
        pendingColumn_ = 0;
        return;
    }
    pendingColumn_ = column;
    columnStartMs_ = NowMs();
    columnFillDurationMs_ = animation_.columnFillDurationMs;
    if (columnFillDurationMs_ > 0) EnsureTimer();
    if (visible_ && hwnd_ != nullptr) InvalidateRect(hwnd_, nullptr, FALSE);
}

void CandidateWindow::CancelPendingSelection() {
    if (pendingColumn_ == 0) return;
    pendingColumn_ = 0;
    if (visible_ && hwnd_ != nullptr) InvalidateRect(hwnd_, nullptr, FALSE);
    StopTimerIfIdle();
}

bool CandidateWindow::StartCommitAnimation(int localIndex, int badgeColumn, int badgeRow,
                                           double typingSpeedFactor) {
    if (!animation_.enabled || !visible_ || hwnd_ == nullptr || items_ == nullptr ||
        localIndex < 0 || localIndex >= itemCount_) {
        pendingColumn_ = 0;
        return false;
    }
    if (commit_.active) FinishCommitAnimation();

    const int capturedPendingColumn = pendingColumn_;
    const double capturedColumnStart = columnStartMs_;
    const int capturedColumnDuration = columnFillDurationMs_;
    pendingColumn_ = 0;

    commit_ = CommitAnimation{};
    commit_.active = true;
    commit_.localIndex = localIndex;
    commit_.badge = badgeColumn >= 1 && badgeColumn <= kGridCols &&
                    badgeRow >= 1 && badgeRow <= kGridRows;
    commit_.column = badgeColumn;
    commit_.row = badgeRow;
    commit_.title = title_;
    commit_.items = snapshotItems_;
    commit_.page = page_;
    commit_.pageCount = pageCount_;
    commit_.pageStart = 0;
    commit_.itemCount = static_cast<int>(commit_.items.size());
    commit_.selected = selected_;
    if (localIndex >= 0 && localIndex < static_cast<int>(commit_.items.size())) {
        commit_.text = commit_.items[static_cast<size_t>(localIndex)];
    }
    commit_.startMs = NowMs();
    commit_.rowDurationMs = commit_.badge ? animation_.rowFillDurationMs : 0;
    commit_.commitDelayMs = commit_.badge ? animation_.commitDelayMs : 0;
    commit_.delayNotified = commit_.commitDelayMs <= 0;
    if (commit_.badge) {
        commit_.hasColumnFill = true;
        if (capturedPendingColumn == commit_.column) {
            commit_.columnStartMs = capturedColumnStart;
            commit_.columnDurationMs = capturedColumnDuration;
        } else {
            commit_.columnStartMs = commit_.startMs;
            commit_.columnDurationMs = 0;
        }
    }
    commit_.scaleDurationMs = animation_.scaleDurationMs;
    commit_.scalePercent = animation_.scalePercent;
    commit_.parabolaMinHeight = animation_.parabolaMinHeight;
    commit_.parabolaMaxHeight = animation_.parabolaMaxHeight;
    commit_.flightBaseDurationMs = animation_.flightBaseDurationMs;
    commit_.typingSpeedInfluence = animation_.typingSpeedInfluence;
    commit_.typingSpeedFactor = std::clamp(typingSpeedFactor, 0.0, 1.0);
    commit_.flightDurationMs = ComputeFlightDuration(
        static_cast<double>(commit_.flightBaseDurationMs),
        commit_.typingSpeedInfluence, commit_.typingSpeedFactor);
    commit_.columnColor = animation_.columnFillColor;
    commit_.rowColor = animation_.rowFillColor;
    commit_.selectionColor = animation_.selectionColor;
    commit_.cellRect = CellRect(localIndex);
    POINT center{(commit_.cellRect.left + commit_.cellRect.right) / 2,
                 (commit_.cellRect.top + commit_.cellRect.bottom) / 2};
    ClientToScreen(hwnd_, &center);
    commit_.startCenterScreen = center;
    commit_.currentCenterScreen = center;
    commit_.currentScale = 1.0;
    if (hasAnchor_) {
        commit_.targetScreen = POINT{anchor_.left, (anchor_.top + anchor_.bottom) / 2};
    } else {
        POINT cursor{};
        GetCursorPos(&cursor);
        commit_.targetScreen = cursor;
    }
    commit_.flightHeight = RandomFlightHeight(Scale(commit_.parabolaMinHeight, dpi_),
                                              Scale(commit_.parabolaMaxHeight, dpi_));
    commit_.overlayShown = false;
    PositionOverlayWindow(false);
    EnsureTimer();
    if (IsWindowVisible(hwnd_)) InvalidateRect(hwnd_, nullptr, FALSE);
    return commit_.active && commit_.commitDelayMs > 0;
}

void CandidateWindow::SetCommitAnimationTarget(const RECT* caretScreen) {
    if (!commit_.active) return;
    if (caretScreen != nullptr &&
        (caretScreen->right > caretScreen->left || caretScreen->bottom > caretScreen->top)) {
        commit_.targetScreen = POINT{caretScreen->left,
                                     (caretScreen->top + caretScreen->bottom) / 2};
    } else {
        POINT cursor{};
        GetCursorPos(&cursor);
        commit_.targetScreen = cursor;
    }
    commit_.flightHeight = RandomFlightHeight(Scale(commit_.parabolaMinHeight, dpi_),
                                              Scale(commit_.parabolaMaxHeight, dpi_));
    PositionOverlayWindow(commit_.overlayShown);
}

void CandidateWindow::SetCommitDelayCallback(std::function<void()> callback) {
    commitDelayCallback_ = std::move(callback);
}

void CandidateWindow::PositionOverlayWindow(bool show) {
    if (overlayHwnd_ == nullptr || !commit_.active) return;
    const double maxScale = std::max(1.0, commit_.scalePercent / 100.0);
    const int margin = Scale(10, dpi_);
    const int halfW =
        static_cast<int>(std::lround(cellWidth_ * maxScale / 2.0)) + margin;
    const int halfH =
        static_cast<int>(std::lround(cellHeight_ * maxScale / 2.0)) + margin;
    const POINT start = commit_.startCenterScreen;
    const POINT target = commit_.targetScreen;
    const POINT apex{(start.x + target.x) / 2,
                     (start.y + target.y) / 2 - commit_.flightHeight};
    const int left = std::min(std::min(start.x, target.x), apex.x) - halfW;
    const int right = std::max(std::max(start.x, target.x), apex.x) + halfW;
    const int top = std::min(std::min(start.y, target.y), apex.y) - halfH;
    const int bottom = std::max(std::max(start.y, target.y), apex.y) + halfH;
    commit_.overlayX = left;
    commit_.overlayY = top;
    commit_.overlayW = std::max(1, right - left);
    commit_.overlayH = std::max(1, bottom - top);
    commit_.overlayShown = show;
    UINT flags = SWP_NOACTIVATE;
    flags |= show ? SWP_SHOWWINDOW : SWP_HIDEWINDOW;
    SetWindowPos(overlayHwnd_, HWND_TOPMOST, commit_.overlayX, commit_.overlayY,
                 commit_.overlayW, commit_.overlayH, flags);
    if (show) UpdateWindow(overlayHwnd_);
}

void CandidateWindow::UpdateCommitVisual(double nowMs) {
    const double rowEnd = commit_.startMs + static_cast<double>(commit_.rowDurationMs);
    const double launchStart = rowEnd + static_cast<double>(commit_.commitDelayMs);
    const double scaleEnd = launchStart + static_cast<double>(commit_.scaleDurationMs);
    const double maxScale = std::max(1.0, commit_.scalePercent / 100.0);
    if (nowMs < launchStart) {
        commit_.currentScale = 1.0;
        commit_.currentCenterScreen = commit_.startCenterScreen;
        return;
    }
    if (nowMs < scaleEnd) {
        const double raw =
            commit_.scaleDurationMs > 0
                ? (nowMs - launchStart) / static_cast<double>(commit_.scaleDurationMs)
                : 1.0;
        const double t = std::clamp(raw, 0.0, 1.0);
        const double eased = 1.0 - (1.0 - t) * (1.0 - t);
        commit_.currentScale = 1.0 + (maxScale - 1.0) * eased;
        commit_.currentCenterScreen = commit_.startCenterScreen;
        return;
    }
    const double u = std::clamp((nowMs - scaleEnd) / commit_.flightDurationMs, 0.0, 1.0);
    commit_.currentCenterScreen = ParabolaPoint(commit_.startCenterScreen,
                                                commit_.targetScreen,
                                                commit_.flightHeight, u);
    if (u < 0.72) {
        commit_.currentScale = maxScale;
    } else {
        const double shrink = std::clamp((u - 0.72) / 0.28, 0.0, 1.0);
        commit_.currentScale = std::max(0.02, maxScale * (1.0 - shrink));
    }
}

void CandidateWindow::FinishCommitAnimation() {
    if (overlayHwnd_ != nullptr) {
        if (IsWindowVisible(overlayHwnd_)) ShowWindow(overlayHwnd_, SW_HIDE);
    }
    commit_ = CommitAnimation{};
    StopTimerIfIdle();
}

void CandidateWindow::TickAnimation() {
    const double now = NowMs();
    if (commit_.active) {
        const double rowEnd = commit_.startMs + static_cast<double>(commit_.rowDurationMs);
        const double launchStart = rowEnd + static_cast<double>(commit_.commitDelayMs);
        const double scaleEnd = launchStart + static_cast<double>(commit_.scaleDurationMs);
        const double flightEnd = scaleEnd + commit_.flightDurationMs;
        if (!commit_.delayNotified && now >= launchStart) {
            commit_.delayNotified = true;
            if (commitDelayCallback_) commitDelayCallback_();
        }
        if (now >= flightEnd) {
            FinishCommitAnimation();
            if (hwnd_ != nullptr && IsWindowVisible(hwnd_)) ShowWindow(hwnd_, SW_HIDE);
            visible_ = false;
            StopTimerIfIdle();
            return;
        }
        if (now < rowEnd) {
            // Row fill sweep runs on the candidate grid only.
            if (commit_.overlayShown) PositionOverlayWindow(false);
            if (IsWindowVisible(hwnd_)) InvalidateRect(hwnd_, nullptr, FALSE);
        } else if (now < launchStart) {
            // Post-selection delay: the blue/white selected cell stays on the
            // grid until the configured delay before launch elapses.
            if (commit_.overlayShown) PositionOverlayWindow(false);
            if (IsWindowVisible(hwnd_)) InvalidateRect(hwnd_, nullptr, FALSE);
        } else if (now < scaleEnd) {
            // Scale-up phase: the grid remains behind the growing blue/white
            // selected cell rendered on the overlay.
            UpdateCommitVisual(now);
            if (!commit_.overlayShown) PositionOverlayWindow(true);
            if (IsWindowVisible(hwnd_)) InvalidateRect(hwnd_, nullptr, FALSE);
            if (overlayHwnd_ != nullptr) InvalidateRect(overlayHwnd_, nullptr, FALSE);
        } else {
            // Flight phase: hide the candidate grid and fly to the caret.
            UpdateCommitVisual(now);
            if (!commit_.gridHidden) {
                commit_.gridHidden = true;
                visible_ = false;
                if (hwnd_ != nullptr && IsWindowVisible(hwnd_)) {
                    ShowWindow(hwnd_, SW_HIDE);
                }
            }
            if (!commit_.overlayShown) PositionOverlayWindow(true);
            if (overlayHwnd_ != nullptr) InvalidateRect(overlayHwnd_, nullptr, FALSE);
        }
    } else if (pendingColumn_ > 0) {
        if (IsWindowVisible(hwnd_)) InvalidateRect(hwnd_, nullptr, FALSE);
    }
    StopTimerIfIdle();
}

// ------------------------------------------------------------------ painting

void CandidateWindow::PositionAndShow() {
    if (hwnd_ == nullptr || !visible_) return;

    RECT anchor = anchor_;
    if (!hasAnchor_) {
        POINT cursor{};
        GetCursorPos(&cursor);
        anchor = {cursor.x, cursor.y, cursor.x, cursor.y};
    }
    HMONITOR monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
    MONITORINFO info{};
    info.cbSize = sizeof(info);
    RECT work{0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)};
    if (monitor != nullptr && GetMonitorInfoW(monitor, &info)) {
        work = info.rcWork;
    }
    const int offset = Scale(4, dpi_);
    const int minTop = work.top + reservedAbove_;
    int x = anchor.left;
    int y = anchor.bottom + offset;
    if (y + height_ > work.bottom) y = anchor.top - height_ - offset;
    // Keep room above for the virtual keyboard; it must never flip below.
    if (y < minTop) y = minTop;
    if (x + width_ > work.right) x = work.right - width_;
    if (x < work.left) x = work.left;
    if (y + height_ > work.bottom && work.bottom - height_ >= minTop) {
        y = work.bottom - height_;
    }
    if (y < work.top) y = work.top;

    SetWindowPos(hwnd_, HWND_TOPMOST, x, y, width_, height_,
                 SWP_NOACTIVATE | SWP_SHOWWINDOW);
}

void CandidateWindow::RecreateBackBuffer(HDC reference) {
    if (memDc_ == nullptr) {
        memDc_ = CreateCompatibleDC(reference);
        if (memDc_ == nullptr) return;
    }
    if (memBitmap_ == nullptr || memWidth_ != width_ || memHeight_ != height_) {
        if (oldBitmap_ != nullptr) {
            SelectObject(memDc_, oldBitmap_);
            oldBitmap_ = nullptr;
        }
        if (memBitmap_ != nullptr) {
            DeleteObject(memBitmap_);
            memBitmap_ = nullptr;
        }
        memBitmap_ = CreateCompatibleBitmap(reference, width_, height_);
        if (memBitmap_ == nullptr) return;
        oldBitmap_ = static_cast<HBITMAP>(SelectObject(memDc_, memBitmap_));
        memWidth_ = width_;
        memHeight_ = height_;
    }
}

void CandidateWindow::RecreateOverlayBackBuffer(HDC reference) {
    if (overlayMemDc_ == nullptr) {
        overlayMemDc_ = CreateCompatibleDC(reference);
        if (overlayMemDc_ == nullptr) return;
    }
    if (overlayBitmap_ == nullptr || overlayMemWidth_ != commit_.overlayW ||
        overlayMemHeight_ != commit_.overlayH) {
        if (overlayOldBitmap_ != nullptr) {
            SelectObject(overlayMemDc_, overlayOldBitmap_);
            overlayOldBitmap_ = nullptr;
        }
        if (overlayBitmap_ != nullptr) {
            DeleteObject(overlayBitmap_);
            overlayBitmap_ = nullptr;
        }
        overlayBitmap_ =
            CreateCompatibleBitmap(reference, commit_.overlayW, commit_.overlayH);
        if (overlayBitmap_ == nullptr) return;
        overlayOldBitmap_ =
            static_cast<HBITMAP>(SelectObject(overlayMemDc_, overlayBitmap_));
        overlayMemWidth_ = commit_.overlayW;
        overlayMemHeight_ = commit_.overlayH;
    }
}

void CandidateWindow::Paint(HDC target) {
    if (target == nullptr || width_ <= 0 || height_ <= 0) return;
    RecreateBackBuffer(target);
    if (memDc_ == nullptr || memBitmap_ == nullptr) return;

    if (commit_.active) {
        const double now = NowMs();
        const double rowProgress = CommitRowProgress(now);
        const double columnProgress = CommitColumnProgress(now);
        const bool selectionActive = !commit_.badge || rowProgress >= 1.0;
        // Once the selected cell turns blue/white, clear both the column and
        // row fills immediately so the grid returns to its unfilled state.
        const int effectiveSelected = selectionActive ? commit_.localIndex : -1;
        const int columnFill =
            selectionActive ? 0 : (commit_.hasColumnFill ? commit_.column : 0);
        const double effectiveColumnProgress = selectionActive ? 0.0 : columnProgress;
        const int rowFill = selectionActive ? 0 : (commit_.badge ? commit_.row : 0);
        const double effectiveRowProgress = selectionActive ? 0.0 : rowProgress;
        PaintGrid(memDc_, commit_.title, &commit_.items, commit_.page, commit_.pageCount,
                  0, commit_.itemCount, effectiveSelected, columnFill,
                  effectiveColumnProgress, rowFill, effectiveRowProgress,
                  commit_.columnColor, commit_.rowColor, commit_.selectionColor);
    } else {
        const double columnProgress =
            pendingColumn_ > 0 ? PendingColumnProgress(NowMs()) : 0.0;
        const int effectiveSelected = pendingColumn_ > 0 ? -1 : selected_;
        PaintGrid(memDc_, title_, items_, page_, pageCount_, pageStart_, itemCount_,
                  effectiveSelected, pendingColumn_, columnProgress, 0, 0.0,
                  animation_.columnFillColor, animation_.rowFillColor,
                  animation_.selectionColor);
    }

    BitBlt(target, 0, 0, width_, height_, memDc_, 0, 0, SRCCOPY);
}

void CandidateWindow::PaintGrid(HDC dc, const std::wstring& title,
                                const std::vector<std::wstring>* items, int page,
                                int pageCount, int pageStart, int itemCount, int selected,
                                int columnFill, double columnProgress, int rowFill,
                                double rowProgress, COLORREF columnColor,
                                COLORREF rowColor, COLORREF selectionColor) {
    const RECT full{0, 0, width_, height_};
    FillRect(dc, &full, backgroundBrush_);

    // Header: composition buffer or palette name at left, page at right.
    SetBkMode(dc, TRANSPARENT);
    if (headerVisible_) {
        if (headerFont_ != nullptr) SelectObject(dc, headerFont_);
        SetTextColor(dc, kHeaderTextColor);
        RECT headerLeft{pad_ + Scale(2, dpi_), pad_, width_ - pad_ - Scale(44, dpi_),
                        pad_ + headerHeight_};
        DrawTextW(dc, title.c_str(), static_cast<int>(title.size()), &headerLeft,
                  DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
        std::wstring pageText =
            std::to_wstring(page + 1) + L"/" + std::to_wstring(std::max(1, pageCount));
        RECT headerRight{width_ - pad_ - Scale(48, dpi_), pad_, width_ - pad_,
                         pad_ + headerHeight_};
        DrawTextW(dc, pageText.c_str(), static_cast<int>(pageText.size()), &headerRight,
                  DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }

    const int gridLeft = pad_;
    const int gridTop = GridTop();
    const int gridRight = width_ - pad_;
    const int gridBottom = gridTop + kGridRows * cellHeight_ + (kGridRows - 1) * gap_;

    // First draw every cell's base background. The colour sweeps are then
    // painted as one continuous rectangle over the whole column/row (including
    // the gaps between cells) rather than filling cells one by one.
    const bool drawsColumnFill =
        columnFill >= 1 && columnFill <= kGridCols && columnProgress > 0.0;
    const bool drawsRowFill =
        rowFill >= 1 && rowFill <= kGridRows && rowProgress > 0.0;
    const int columnLeft =
        drawsColumnFill ? pad_ + (columnFill - 1) * (cellWidth_ + gap_) : 0;
    const int columnRight = drawsColumnFill ? columnLeft + cellWidth_ : 0;
    const int columnFillBottom =
        drawsColumnFill
            ? gridTop + static_cast<int>(std::lround(
                            (gridBottom - gridTop) *
                            std::clamp(columnProgress, 0.0, 1.0)))
            : gridTop;
    const int rowTop =
        drawsRowFill ? gridTop + (rowFill - 1) * (cellHeight_ + gap_) : 0;
    const int rowBottom = drawsRowFill ? rowTop + cellHeight_ : 0;
    const int rowFillRight =
        drawsRowFill
            ? gridLeft + static_cast<int>(std::lround(
                             (gridRight - gridLeft) *
                             std::clamp(rowProgress, 0.0, 1.0)))
            : gridLeft;

    for (int index = 0; index < kPageSize; ++index) {
        const int col = index % kGridCols;
        const int row = index / kGridCols;
        RECT cell{
            pad_ + col * (cellWidth_ + gap_),
            gridTop + row * (cellHeight_ + gap_),
            0,
            0};
        cell.right = cell.left + cellWidth_;
        cell.bottom = cell.top + cellHeight_;
        FillRect(dc, &cell, cellBrush_);
    }

    HBRUSH columnBrush = CreateSolidBrush(columnColor);
    HBRUSH rowBrush = CreateSolidBrush(rowColor);
    HBRUSH selectionBrush = CreateSolidBrush(selectionColor);

    if (drawsColumnFill && columnFillBottom > gridTop) {
        RECT fill{columnLeft, gridTop, columnRight, columnFillBottom};
        FillRect(dc, &fill, columnBrush);
    }
    if (drawsRowFill && rowFillRight > gridLeft) {
        RECT fill{gridLeft, rowTop, rowFillRight, rowBottom};
        FillRect(dc, &fill, rowBrush);
    }

    // Only the selected cell keeps the blue/white highlight; fills are already
    // cleared by the caller when the selection becomes active.
    if (selected >= 0 && selected < itemCount && items != nullptr &&
        selected < static_cast<int>(items->size())) {
        const int col = selected % kGridCols;
        const int row = selected / kGridCols;
        RECT cell{
            pad_ + col * (cellWidth_ + gap_),
            gridTop + row * (cellHeight_ + gap_),
            0,
            0};
        cell.right = cell.left + cellWidth_;
        cell.bottom = cell.top + cellHeight_;
        FillRect(dc, &cell, selectionBrush);
    }

    if (candidateFont_ != nullptr) SelectObject(dc, candidateFont_);
    for (int index = 0; index < kPageSize; ++index) {
        const int col = index % kGridCols;
        const int row = index / kGridCols;
        RECT cell{
            pad_ + col * (cellWidth_ + gap_),
            gridTop + row * (cellHeight_ + gap_),
            0,
            0};
        cell.right = cell.left + cellWidth_;
        cell.bottom = cell.top + cellHeight_;
        const bool hasItem =
            index < itemCount && items != nullptr &&
            index < static_cast<int>(items->size());
        if (!hasItem) continue;
        const bool isSelected = selected >= 0 && index == selected;
        const bool fullyFilled =
            (drawsColumnFill && columnFill == col + 1 &&
             columnFillBottom >= cell.bottom) ||
            (drawsRowFill && rowFill == row + 1 && rowFillRight >= cell.right);
        const bool lightText = isSelected || fullyFilled;
        if (candidateFont_ != nullptr) SelectObject(dc, candidateFont_);
        const std::wstring& text = (*items)[static_cast<size_t>(pageStart + index)];
        SetTextColor(dc, lightText ? kSelectedTextColor : kTextColor);
        DrawTextW(dc, text.c_str(), static_cast<int>(text.size()), &cell,
                  DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);

        if (badgeFont_ != nullptr) SelectObject(dc, badgeFont_);
        SetTextColor(dc, lightText ? kSelectedTextColor : candidateBadgeColor_);
        const wchar_t badge[2] = {
            static_cast<wchar_t>(L'0' + BadgeColumnForIndex(index)),
            static_cast<wchar_t>(L'0' + BadgeRowForIndex(index))};
        RECT badgeRect = cell;
        badgeRect.left += Scale(2, dpi_);
        badgeRect.top += Scale(1, dpi_);
        badgeRect.right -= Scale(3, dpi_);
        badgeRect.bottom = cell.top + Scale(16, dpi_);
        DrawTextW(dc, badge, 2, &badgeRect,
                  DT_RIGHT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX);
    }

    if (columnBrush != nullptr) DeleteObject(columnBrush);
    if (rowBrush != nullptr) DeleteObject(rowBrush);
    if (selectionBrush != nullptr) DeleteObject(selectionBrush);

    HPEN oldPen = static_cast<HPEN>(SelectObject(dc, borderPen_));
    HBRUSH oldBrush = static_cast<HBRUSH>(SelectObject(dc, GetStockObject(NULL_BRUSH)));
    Rectangle(dc, 0, 0, width_, height_);
    SelectObject(dc, oldBrush);
    SelectObject(dc, oldPen);
}

void CandidateWindow::PaintOverlay(HDC target) {
    if (target == nullptr || overlayHwnd_ == nullptr || !commit_.active) return;
    if (commit_.overlayW <= 0 || commit_.overlayH <= 0) return;
    RecreateOverlayBackBuffer(target);
    if (overlayMemDc_ == nullptr || overlayBitmap_ == nullptr) return;

    const RECT full{0, 0, commit_.overlayW, commit_.overlayH};
    FillRect(overlayMemDc_, &full, overlayKeyBrush_);

    if (!commit_.text.empty() && commit_.currentScale > 0.001) {
        const int spriteW =
            std::max(1, static_cast<int>(std::lround(cellWidth_ * commit_.currentScale)));
        const int spriteH =
            std::max(1, static_cast<int>(std::lround(cellHeight_ * commit_.currentScale)));
        const int cx = commit_.currentCenterScreen.x - commit_.overlayX;
        const int cy = commit_.currentCenterScreen.y - commit_.overlayY;
        RECT box{cx - spriteW / 2, cy - spriteH / 2, cx - spriteW / 2 + spriteW,
                 cy - spriteH / 2 + spriteH};

        HBRUSH fillBrush = CreateSolidBrush(commit_.selectionColor);
        HPEN fillPen = CreatePen(PS_SOLID, 1, commit_.selectionColor);
        HGDIOBJ oldBrush = SelectObject(overlayMemDc_, fillBrush);
        HGDIOBJ oldPen = SelectObject(overlayMemDc_, fillPen);
        const int corner = std::max(2, std::min(spriteW, spriteH) / 6);
        RoundRect(overlayMemDc_, box.left, box.top, box.right, box.bottom,
                  corner * 2, corner * 2);

        const int baseFontPx = Scale(candidateFontSize_, dpi_);
        const int scaledFontPx =
            std::max(1, static_cast<int>(std::lround(baseFontPx * commit_.currentScale)));
        HFONT font = CreateFontW(
            -scaledFontPx, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE,
            candidateFontFamily_.empty() ? kDefaultCandidateFontFamily
                                         : candidateFontFamily_.c_str());
        HGDIOBJ oldFont = nullptr;
        if (font != nullptr) oldFont = SelectObject(overlayMemDc_, font);
        SetBkMode(overlayMemDc_, TRANSPARENT);
        SetTextColor(overlayMemDc_, kSelectedTextColor);
        DrawTextW(overlayMemDc_, commit_.text.c_str(),
                  static_cast<int>(commit_.text.size()), &box,
                  DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        if (font != nullptr) {
            SelectObject(overlayMemDc_, oldFont);
            DeleteObject(font);
        }
        SelectObject(overlayMemDc_, oldPen);
        SelectObject(overlayMemDc_, oldBrush);
        DeleteObject(fillPen);
        DeleteObject(fillBrush);
    }

    BitBlt(target, 0, 0, commit_.overlayW, commit_.overlayH, overlayMemDc_, 0, 0,
           SRCCOPY);
}

LRESULT CALLBACK CandidateWindow::StaticWndProc(HWND hwnd, UINT message, WPARAM wParam,
                                                LPARAM lParam) {
    if (message == WM_NCCREATE) {
        auto* create = reinterpret_cast<CREATESTRUCTW*>(lParam);
        auto* self = static_cast<CandidateWindow*>(create->lpCreateParams);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
        if (self != nullptr) self->hwnd_ = hwnd;
    }
    auto* self = reinterpret_cast<CandidateWindow*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (self != nullptr) return self->WndProc(message, wParam, lParam);
    return DefWindowProcW(hwnd, message, wParam, lParam);
}

LRESULT CALLBACK CandidateWindow::StaticOverlayWndProc(HWND hwnd, UINT message,
                                                       WPARAM wParam, LPARAM lParam) {
    if (message == WM_NCCREATE) {
        auto* create = reinterpret_cast<CREATESTRUCTW*>(lParam);
        auto* self = static_cast<CandidateWindow*>(create->lpCreateParams);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
        if (self != nullptr) self->overlayHwnd_ = hwnd;
    }
    auto* self = reinterpret_cast<CandidateWindow*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (self != nullptr) return self->OverlayWndProc(message, wParam, lParam);
    return DefWindowProcW(hwnd, message, wParam, lParam);
}

LRESULT CandidateWindow::OverlayWndProc(UINT message, WPARAM wParam, LPARAM lParam) {
    switch (message) {
        case WM_ERASEBKGND:
            return 1;
        case WM_PAINT: {
            PAINTSTRUCT ps{};
            HDC dc = BeginPaint(overlayHwnd_, &ps);
            PaintOverlay(dc);
            EndPaint(overlayHwnd_, &ps);
            return 0;
        }
        case WM_MOUSEACTIVATE:
            return MA_NOACTIVATE;
        case WM_NCHITTEST:
            return HTTRANSPARENT;
        default:
            break;
    }
    return DefWindowProcW(overlayHwnd_, message, wParam, lParam);
}

LRESULT CandidateWindow::WndProc(UINT message, WPARAM wParam, LPARAM lParam) {
    const UINT settingsMessage = SettingsChangedMessage();
    if (settingsMessage != 0 && message == settingsMessage) {
        ReloadSettings();
        if (settingsChangedCallback_) settingsChangedCallback_();
        return 0;
    }
    switch (message) {
        case WM_ERASEBKGND:
            return 1;
        case WM_TIMER:
            if (wParam == kAnimationTimerId) {
                TickAnimation();
                return 0;
            }
            if (timerCallback_) {
                timerCallback_(static_cast<int>(wParam));
                return 0;
            }
            break;
        case WM_PAINT: {
            PAINTSTRUCT ps{};
            HDC dc = BeginPaint(hwnd_, &ps);
            Paint(dc);
            EndPaint(hwnd_, &ps);
            return 0;
        }
        case WM_MOUSEACTIVATE:
            return MA_NOACTIVATE;
        case WM_LBUTTONDOWN:
            return 0;
        case WM_LBUTTONUP: {
            const int x = static_cast<short>(LOWORD(lParam));
            const int y = static_cast<short>(HIWORD(lParam));
            const int gridTop = GridTop();
            for (int index = 0; index < itemCount_ && index < kPageSize; ++index) {
                const int col = index % kGridCols;
                const int row = index / kGridCols;
                RECT cell{
                    pad_ + col * (cellWidth_ + gap_),
                    gridTop + row * (cellHeight_ + gap_),
                    0,
                    0};
                cell.right = cell.left + cellWidth_;
                cell.bottom = cell.top + cellHeight_;
                if (x >= cell.left && x < cell.right &&
                    y >= cell.top && y < cell.bottom) {
                    if (itemClickedCallback_) itemClickedCallback_(index);
                    break;
                }
            }
            return 0;
        }
        case WM_RBUTTONDOWN:
            return 0;
        case WM_RBUTTONUP:
            OpenSettingsApp();
            return 0;
        case WM_DPICHANGED: {
            const int dpi = LOWORD(wParam);
            UpdateMetrics(dpi);
            PositionAndShow();
            InvalidateRect(hwnd_, nullptr, FALSE);
            return 0;
        }
        case WM_NCHITTEST:
            return HTCLIENT;
        default:
            break;
    }
    return DefWindowProcW(hwnd_, message, wParam, lParam);
}

}  // namespace conime_win
