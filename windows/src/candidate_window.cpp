#include <windows.h>

#include "candidate_window.h"
#include "engine.h"
#include "settings.h"

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <cwctype>
#include <utility>

#include <cstdio>

namespace conime_win {
namespace {

constexpr wchar_t kWindowClass[] = L"ConimeCandidateWindowClass";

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


constexpr COLORREF kBackgroundColor = RGB(238, 242, 247);
constexpr COLORREF kCellColor = RGB(255, 255, 255);
constexpr COLORREF kSelectedColor = RGB(47, 107, 255);
constexpr COLORREF kBorderColor = RGB(220, 226, 234);
constexpr COLORREF kTextColor = RGB(31, 35, 40);
constexpr COLORREF kHeaderTextColor = RGB(94, 104, 119);
constexpr COLORREF kSelectedTextColor = RGB(255, 255, 255);

int Scale(int value, int dpi) {
    return MulDiv(value, dpi, 96);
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

    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = StaticWndProc;
    wc.hInstance = instance_;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    class_name_ = MakeWindowClass(kWindowClass, instance_);
    wc.lpszClassName = class_name_.c_str();
    if (RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
        return false;
    }

    backgroundBrush_ = CreateSolidBrush(kBackgroundColor);
    cellBrush_ = CreateSolidBrush(kCellColor);
    selectedBrush_ = CreateSolidBrush(kSelectedColor);
    borderBrush_ = CreateSolidBrush(kBorderColor);
    borderPen_ = CreatePen(PS_SOLID, 1, kBorderColor);

    hwnd_ = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
        class_name_.c_str(), L"", WS_POPUP, 0, 0, 0, 0,
        nullptr, nullptr, instance_, this);
    if (hwnd_ == nullptr) {
        Destroy();
        return false;
    }
    candidateFontSize_ = LoadCandidateFontSize();
    candidateFontFamily_ = LoadCandidateFontFamily();
    candidateBadgeColor_ = LoadCandidateBadgeColor();
    UpdateMetrics(96);
    return true;
}

void CandidateWindow::Destroy() {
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
        -std::max(Scale(8, dpi_), scaledFont * 5 / 12), 0, 0, 0, FW_NORMAL,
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

    visible_ = true;
    symbols_ = state.symbols;
    title_ = state.title;
    items_ = state.items;
    page_ = state.page;
    pageCount_ = state.pageCount;
    pageStart_ = state.pageStart;
    itemCount_ = state.itemCount;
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
    visible_ = false;
    if (hwnd_ != nullptr && IsWindowVisible(hwnd_)) {
        ShowWindow(hwnd_, SW_HIDE);
    }
}

void CandidateWindow::ReloadSettings() {
    const int fontSize = LoadCandidateFontSize();
    const std::wstring fontFamily = LoadCandidateFontFamily();
    const COLORREF badgeColor = LoadCandidateBadgeColor();
    if (fontSize == candidateFontSize_ && fontFamily == candidateFontFamily_ &&
        badgeColor == candidateBadgeColor_) {
        return;
    }
    const bool metricsChanged =
        fontSize != candidateFontSize_ || fontFamily != candidateFontFamily_;
    candidateFontSize_ = fontSize;
    candidateFontFamily_ = fontFamily;
    candidateBadgeColor_ = badgeColor;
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

void CandidateWindow::SetTimerCallback(std::function<void()> callback) {
    timerCallback_ = std::move(callback);
}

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

void CandidateWindow::Paint(HDC target) {
    if (target == nullptr || width_ <= 0 || height_ <= 0) return;
    RecreateBackBuffer(target);
    if (memDc_ == nullptr || memBitmap_ == nullptr) return;

    const RECT full{0, 0, width_, height_};
    FillRect(memDc_, &full, backgroundBrush_);

    // Header: composition buffer or palette name at left, page at right.
    SetBkMode(memDc_, TRANSPARENT);
    if (headerVisible_) {
        if (headerFont_ != nullptr) SelectObject(memDc_, headerFont_);
        SetTextColor(memDc_, kHeaderTextColor);
        RECT headerLeft{pad_ + Scale(2, dpi_), pad_, width_ - pad_ - Scale(44, dpi_),
                        pad_ + headerHeight_};
        DrawTextW(memDc_, title_.c_str(), static_cast<int>(title_.size()), &headerLeft,
                  DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
        std::wstring pageText = std::to_wstring(page_ + 1) + L"/" + std::to_wstring(std::max(1, pageCount_));
        RECT headerRight{width_ - pad_ - Scale(48, dpi_), pad_, width_ - pad_,
                         pad_ + headerHeight_};
        DrawTextW(memDc_, pageText.c_str(), static_cast<int>(pageText.size()), &headerRight,
                  DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }

    if (candidateFont_ != nullptr) SelectObject(memDc_, candidateFont_);
    const int gridTop = GridTop();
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
        const bool hasItem = index < itemCount_ && items_ != nullptr;
        const bool isSelected = hasItem && index == selected_;
        FillRect(memDc_, &cell, isSelected ? selectedBrush_ : cellBrush_);

        // Every one of the 64 cells shows its 1-64 badge number in the
        // configured highlight colour. Empty cells on the last page keep their
        // number so the grid always maps to Shift+number selection.
        if (badgeFont_ != nullptr) SelectObject(memDc_, badgeFont_);
        SetTextColor(memDc_, isSelected ? kSelectedTextColor : candidateBadgeColor_);
        const std::wstring badge = std::to_wstring(index + 1);
        RECT badgeRect = cell;
        badgeRect.left += Scale(3, dpi_);
        badgeRect.top += Scale(1, dpi_);
        badgeRect.right -= Scale(2, dpi_);
        badgeRect.bottom = cell.top + Scale(16, dpi_);
        DrawTextW(memDc_, badge.c_str(), static_cast<int>(badge.size()), &badgeRect,
                  DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX);
        if (!hasItem) continue;
        if (candidateFont_ != nullptr) SelectObject(memDc_, candidateFont_);
        const std::wstring& text = (*items_)[static_cast<size_t>(pageStart_ + index)];
        SetTextColor(memDc_, isSelected ? kSelectedTextColor : kTextColor);
        DrawTextW(memDc_, text.c_str(), static_cast<int>(text.size()), &cell,
                  DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }

    HPEN oldPen = static_cast<HPEN>(SelectObject(memDc_, borderPen_));
    HBRUSH oldBrush = static_cast<HBRUSH>(SelectObject(memDc_, GetStockObject(NULL_BRUSH)));
    Rectangle(memDc_, 0, 0, width_, height_);
    SelectObject(memDc_, oldBrush);
    SelectObject(memDc_, oldPen);

    BitBlt(target, 0, 0, width_, height_, memDc_, 0, 0, SRCCOPY);
}

LRESULT CALLBACK CandidateWindow::StaticWndProc(HWND hwnd, UINT message, WPARAM wParam, LPARAM lParam) {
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
            if (timerCallback_) timerCallback_();
            return 0;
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
