#include <windows.h>

#include "virtual_keyboard.h"

#include "settings.h"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cwctype>
#include <iterator>

#include <cstdio>

namespace conime_win {
namespace {

constexpr wchar_t kWindowClass[] = L"ConimeVirtualKeyboardWindowClass";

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
constexpr COLORREF kKeyColor = RGB(255, 255, 255);
constexpr COLORREF kDisabledKeyColor = RGB(233, 236, 240);
constexpr COLORREF kBorderColor = RGB(203, 211, 221);
constexpr COLORREF kTextColor = RGB(31, 35, 40);
constexpr COLORREF kMutedTextColor = RGB(140, 148, 160);
constexpr COLORREF kHeaderTextColor = RGB(94, 104, 119);
constexpr COLORREF kActiveTextColor = RGB(255, 255, 255);
constexpr COLORREF kActiveDarkTextColor = RGB(64, 52, 0);

constexpr COLORREF kColorTable[kVirtualKeyColorCount] = {
    RGB(229, 57, 53),   // 赤
    RGB(251, 140, 0),   // 橙
    RGB(253, 216, 53),  // 黄
    RGB(67, 160, 71),   // 绿
    RGB(0, 172, 193),   // 青
    RGB(30, 136, 229),  // 蓝
    RGB(142, 36, 170),  // 紫
};

int Scale(int value, int dpi) {
    return MulDiv(value, dpi, 96);
}


struct KeyDef {
    uint32_t vk;
    const wchar_t* latin;
    const wchar_t* zhuyin;
};

// Standard QWERTY rows, with the zhuyin symbol that each key produces.
constexpr KeyDef kRow0[] = {
    {'1', L"1", L"\u3105"}, {'2', L"2", L"\u3109"}, {'3', L"3", L"\u02C7"},
    {'4', L"4", L"\u02CB"}, {'5', L"5", L"\u3113"}, {'6', L"6", L"\u02CA"},
    {'7', L"7", L"\u02D9"}, {'8', L"8", L"\u311A"}, {'9', L"9", L"\u311E"},
    {'0', L"0", L"\u3122"}, {VK_OEM_MINUS, L"-", L"\u3126"},
    {VK_OEM_PLUS, L"=", nullptr},
};

constexpr KeyDef kRow1[] = {
    {'Q', L"Q", L"\u3106"}, {'W', L"W", L"\u310A"}, {'E', L"E", L"\u310D"},
    {'R', L"R", L"\u3110"}, {'T', L"T", L"\u3114"}, {'Y', L"Y", L"\u3117"},
    {'U', L"U", L"\u3127"}, {'I', L"I", L"\u311B"}, {'O', L"O", L"\u311F"},
    {'P', L"P", L"\u3123"}, {VK_OEM_5, L"\\", L"\u3126"},
};

constexpr KeyDef kRow2[] = {
    {'A', L"A", L"\u3107"}, {'S', L"S", L"\u310B"}, {'D', L"D", L"\u310E"},
    {'F', L"F", L"\u3111"}, {'G', L"G", L"\u3115"}, {'H', L"H", L"\u3118"},
    {'J', L"J", L"\u3128"}, {'K', L"K", L"\u311C"}, {'L', L"L", L"\u3120"},
    {VK_OEM_1, L";", L"\u3124"},
};

constexpr KeyDef kRow3[] = {
    {'Z', L"Z", L"\u3108"}, {'X', L"X", L"\u310C"}, {'C', L"C", L"\u310F"},
    {'V', L"V", L"\u3112"}, {'B', L"B", L"\u3116"}, {'N', L"N", L"\u3119"},
    {'M', L"M", L"\u3129"}, {VK_OEM_COMMA, L",", L"\u311D"},
    {VK_OEM_PERIOD, L".", L"\u3121"}, {VK_OEM_2, L"/", L"\u3125"},
};

struct RowDef {
    const KeyDef* keys;
    int count;
};

constexpr RowDef kRows[] = {
    {kRow0, 12},
    {kRow1, 11},
    {kRow2, 10},
    {kRow3, 10},
};

constexpr int kRowCount = static_cast<int>(std::size(kRows));
constexpr int kMaxColumns = 12;
int ComputeKeyboardHeight(int width, int dpi) {
    const int resolvedWidth = std::max(width, Scale(240, dpi));
    const int pad = Scale(8, dpi);
    const int gap = Scale(3, dpi);
    const int content = resolvedWidth - pad * 2;
    const int keyWidth = std::max(Scale(14, dpi),
                                  (content - (kMaxColumns - 1) * gap) / kMaxColumns);
    const int keyHeight = std::clamp(keyWidth * 11 / 10, Scale(22, dpi), Scale(38, dpi));
    const int headerHeight = Scale(24, dpi);
    const int headerGap = Scale(4, dpi);
    return pad * 2 + headerHeight + headerGap + kRowCount * keyHeight +
           (kRowCount - 1) * gap;
}

POINT KeyCenter(const RECT& rect) {
    return POINT{(rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2};
}

// Point where the ray from center toward target leaves rect.
POINT RectEdgeToward(const RECT& rect, POINT center, POINT target) {
    const double dx = static_cast<double>(target.x - center.x);
    const double dy = static_cast<double>(target.y - center.y);
    if (dx == 0.0 && dy == 0.0) return center;
    const double halfW = std::max(1.0, static_cast<double>(rect.right - rect.left) / 2.0);
    const double halfH = std::max(1.0, static_cast<double>(rect.bottom - rect.top) / 2.0);
    const double tx = dx != 0.0 ? halfW / std::fabs(dx) : 1e30;
    const double ty = dy != 0.0 ? halfH / std::fabs(dy) : 1e30;
    const double t = std::min(std::min(tx, ty), 1.0);
    return POINT{static_cast<int>(std::lround(center.x + dx * t)),
                 static_cast<int>(std::lround(center.y + dy * t))};
}

COLORREF ArrowColor(int colorIndex) {
    // Yellow is too pale against the key background; use a deeper gold.
    if (colorIndex == 2) return RGB(196, 148, 0);
    if (colorIndex < 0 || colorIndex >= kVirtualKeyColorCount) return kColorTable[0];
    return kColorTable[colorIndex];
}

void DrawArrow(HDC dc, const RECT& fromRect, const RECT& toRect, int colorIndex, int dpi) {
    const POINT fromCenter = KeyCenter(fromRect);
    const POINT toCenter = KeyCenter(toRect);
    if (fromCenter.x == toCenter.x && fromCenter.y == toCenter.y) return;

    const POINT fromEdge = RectEdgeToward(fromRect, fromCenter, toCenter);
    POINT tail{static_cast<int>(std::lround(fromCenter.x + (fromEdge.x - fromCenter.x) * 0.5)),
               static_cast<int>(std::lround(fromCenter.y + (fromEdge.y - fromCenter.y) * 0.5))};
    const POINT tip = RectEdgeToward(toRect, toCenter, fromCenter);

    const double dx = static_cast<double>(tip.x - tail.x);
    const double dy = static_cast<double>(tip.y - tail.y);
    const double length = std::hypot(dx, dy);
    if (length < 2.0) return;
    const double ux = dx / length;
    const double uy = dy / length;
    const int headLength = std::max(4, std::min(Scale(8, dpi), static_cast<int>(length * 0.55)));
    const int headHalf = std::max(2, headLength * 5 / 10);
    const POINT base{
        static_cast<int>(std::lround(tip.x - ux * headLength)),
        static_cast<int>(std::lround(tip.y - uy * headLength))};
    const POINT wingA{
        static_cast<int>(std::lround(base.x - uy * headHalf)),
        static_cast<int>(std::lround(base.y + ux * headHalf))};
    const POINT wingB{
        static_cast<int>(std::lround(base.x + uy * headHalf)),
        static_cast<int>(std::lround(base.y - ux * headHalf))};

    const COLORREF color = ArrowColor(colorIndex);
    HPEN pen = CreatePen(PS_SOLID, std::max(1, Scale(2, dpi)), color);
    HBRUSH brush = CreateSolidBrush(color);
    if (pen == nullptr || brush == nullptr) {
        if (pen != nullptr) DeleteObject(pen);
        if (brush != nullptr) DeleteObject(brush);
        return;
    }
    HGDIOBJ oldPen = SelectObject(dc, pen);
    HGDIOBJ oldBrush = SelectObject(dc, brush);
    MoveToEx(dc, tail.x, tail.y, nullptr);
    LineTo(dc, base.x, base.y);
    POINT head[3] = {wingA, wingB, tip};
    Polygon(dc, head, 3);
    SelectObject(dc, oldBrush);
    SelectObject(dc, oldPen);
    DeleteObject(brush);
    DeleteObject(pen);
}

const KeyDef* FindKey(uint32_t vk) {
    for (const RowDef& row : kRows) {
        for (int index = 0; index < row.count; ++index) {
            if (row.keys[index].vk == vk) return &row.keys[index];
        }
    }
    return nullptr;
}

}  // namespace

VirtualKeyboard::VirtualKeyboard() {
    ResetHighlights();
}

VirtualKeyboard::~VirtualKeyboard() {
    Destroy();
}

bool VirtualKeyboard::Create(HINSTANCE instance) {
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
    keyBrush_ = CreateSolidBrush(kKeyColor);
    disabledBrush_ = CreateSolidBrush(kDisabledKeyColor);
    for (int index = 0; index < kVirtualKeyColorCount; ++index) {
        colorBrushes_[index] = CreateSolidBrush(kColorTable[index]);
    }
    borderPen_ = CreatePen(PS_SOLID, 1, kBorderColor);
    keyPen_ = CreatePen(PS_SOLID, 1, kBorderColor);

    hwnd_ = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
        class_name_.c_str(), L"", WS_POPUP, 0, 0, 0, 0,
        nullptr, nullptr, instance_, this);
    if (hwnd_ == nullptr) {
        Destroy();
        return false;
    }
    UpdateMetrics(96, Scale(412, 96));
    return true;
}

void VirtualKeyboard::ResetHighlights() {
    colorIndex_ = -1;
    for (int& color : keyColors_) color = -1;
    highlightSteps_.clear();
    if (hwnd_ != nullptr && visible_) InvalidateRect(hwnd_, nullptr, FALSE);
}

bool VirtualKeyboard::RemoveHighlight(uint32_t vk) {
    const auto it = std::find_if(
        highlightSteps_.begin(), highlightSteps_.end(),
        [vk](const HighlightStep& step) { return step.vk == vk; });
    if (it == highlightSteps_.end()) return false;
    highlightSteps_.erase(it);
    for (int& color : keyColors_) color = -1;
    for (const HighlightStep& step : highlightSteps_) {
        if (step.vk < std::size(keyColors_)) keyColors_[step.vk] = step.color;
    }
    colorIndex_ = highlightSteps_.empty() ? -1 : highlightSteps_.back().color;
    if (hwnd_ != nullptr && visible_) InvalidateRect(hwnd_, nullptr, FALSE);
    return true;
}

void VirtualKeyboard::Destroy() {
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
    if (keyFont_ != nullptr) {
        DeleteObject(keyFont_);
        keyFont_ = nullptr;
    }
    if (labelFont_ != nullptr) {
        DeleteObject(labelFont_);
        labelFont_ = nullptr;
    }
    if (headerFont_ != nullptr) {
        DeleteObject(headerFont_);
        headerFont_ = nullptr;
    }
    if (backgroundBrush_ != nullptr) {
        DeleteObject(backgroundBrush_);
        backgroundBrush_ = nullptr;
    }
    if (keyBrush_ != nullptr) {
        DeleteObject(keyBrush_);
        keyBrush_ = nullptr;
    }
    if (disabledBrush_ != nullptr) {
        DeleteObject(disabledBrush_);
        disabledBrush_ = nullptr;
    }
    for (HBRUSH& brush : colorBrushes_) {
        if (brush != nullptr) {
            DeleteObject(brush);
            brush = nullptr;
        }
    }
    if (borderPen_ != nullptr) {
        DeleteObject(borderPen_);
        borderPen_ = nullptr;
    }
    if (keyPen_ != nullptr) {
        DeleteObject(keyPen_);
        keyPen_ = nullptr;
    }
    if (!class_name_.empty() && instance_ != nullptr) {
        UnregisterClassW(class_name_.c_str(), instance_);
        class_name_.clear();
    }
    attachment_ = Attachment::kNone;
    ResetHighlights();
    memWidth_ = 0;
    memHeight_ = 0;
}

void VirtualKeyboard::UpdateMetrics(int dpi, int width) {
    dpi_ = dpi > 0 ? dpi : 96;
    width_ = std::max(width, Scale(240, dpi_));
    pad_ = Scale(8, dpi_);
    gap_ = Scale(3, dpi_);
    keyRadius_ = Scale(4, dpi_);
    radius_ = Scale(12, dpi_);
    const int content = width_ - pad_ * 2;
    keyWidth_ = std::max(Scale(14, dpi_),
                         (content - (kMaxColumns - 1) * gap_) / kMaxColumns);
    keyHeight_ = std::clamp(keyWidth_ * 11 / 10, Scale(22, dpi_), Scale(38, dpi_));
    headerHeight_ = Scale(24, dpi_);
    headerGap_ = Scale(4, dpi_);
    height_ = ComputeKeyboardHeight(width_, dpi_);

    if (keyFont_ != nullptr) {
        DeleteObject(keyFont_);
        keyFont_ = nullptr;
    }
    if (labelFont_ != nullptr) {
        DeleteObject(labelFont_);
        labelFont_ = nullptr;
    }
    if (headerFont_ != nullptr) {
        DeleteObject(headerFont_);
        headerFont_ = nullptr;
    }
    const int zhuyinSize = std::max(Scale(9, dpi_), keyWidth_ * 5 / 12);
    const int labelSize = std::max(Scale(7, dpi_), keyWidth_ * 3 / 10);
    keyFont_ = CreateFontW(
        -zhuyinSize, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Microsoft JhengHei UI");
    labelFont_ = CreateFontW(
        -labelSize, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Microsoft JhengHei UI");
    headerFont_ = CreateFontW(
        -Scale(12, dpi_), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Microsoft JhengHei UI");

    UpdateRegion();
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

void VirtualKeyboard::UpdateRegion() {
    if (hwnd_ == nullptr || width_ <= 0 || height_ <= 0) return;
    HRGN region = CreateRoundRectRgn(0, 0, width_ + 1, height_ + 1,
                                     radius_ * 2, radius_ * 2);
    if (region == nullptr) return;
    // The edge touching the candidate window is square so the two panels join
    // seamlessly instead of leaving rounded notches on the seam.
    if (attachment_ != Attachment::kNone && radius_ > 0) {
        const int radius = std::min(radius_, std::min(width_, height_));
        const RECT square{0, height_ - radius, width_ + 1, height_ + 1};
        HRGN strip = CreateRectRgn(square.left, square.top, square.right, square.bottom);
        if (strip != nullptr) {
            CombineRgn(region, region, strip, RGN_OR);
            DeleteObject(strip);
        }
    }
    if (SetWindowRgn(hwnd_, region, TRUE) == 0) DeleteObject(region);
}

int VirtualKeyboard::HeightFor(int candidateWidth, int dpi) const {
    const int resolvedDpi = dpi > 0 ? dpi : dpi_;
    if (candidateWidth <= 0) return 0;
    return ComputeKeyboardHeight(candidateWidth, resolvedDpi);
}

void VirtualKeyboard::Show(const RECT& candidateRect, int dpi,
                          const std::wstring& title, int page, int pageCount) {
    if (hwnd_ == nullptr) return;
    const int candidateWidth = candidateRect.right - candidateRect.left;
    if (candidateWidth <= 0) {
        Hide();
        return;
    }
    candidateRect_ = candidateRect;
    hasCandidateRect_ = true;
    title_ = title;
    page_ = page;
    pageCount_ = pageCount;
    const int resolvedDpi = dpi > 0 ? dpi : dpi_;
    if (resolvedDpi != dpi_ || candidateWidth != width_) {
        UpdateMetrics(resolvedDpi, candidateWidth);
    }

    HMONITOR monitor = MonitorFromRect(&candidateRect, MONITOR_DEFAULTTONEAREST);
    MONITORINFO info{};
    info.cbSize = sizeof(info);
    RECT work{0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)};
    if (monitor != nullptr && GetMonitorInfoW(monitor, &info)) {
        work = info.rcWork;
    }
    // Always sit flush above the candidate window. The candidate window
    // reserves this height so it stays inside the work area; the touching
    // edge is squared via the window region so there is no blank gap.
    int x = candidateRect.left;
    int y = candidateRect.top - height_;
    attachment_ = Attachment::kAbove;
    if (x + width_ > work.right) x = work.right - width_;
    if (x < work.left) x = work.left;
    if (y + height_ > work.bottom) y = work.bottom - height_;
    if (y < work.top) y = work.top;

    UpdateRegion();
    SetWindowPos(hwnd_, HWND_TOPMOST, x, y, width_, height_,
                 SWP_NOACTIVATE | SWP_SHOWWINDOW);
    visible_ = true;
    InvalidateRect(hwnd_, nullptr, FALSE);
}

void VirtualKeyboard::Hide() {
    visible_ = false;
    attachment_ = Attachment::kNone;
    if (hwnd_ != nullptr && IsWindowVisible(hwnd_)) {
        ShowWindow(hwnd_, SW_HIDE);
    }
}

bool VirtualKeyboard::Highlight(uint32_t vk) {
    if (FindKey(vk) == nullptr) return false;
    colorIndex_ = NextVirtualKeyColor(colorIndex_);
    if (vk < std::size(keyColors_)) keyColors_[vk] = colorIndex_;
    highlightSteps_.erase(
        std::remove_if(highlightSteps_.begin(), highlightSteps_.end(),
                       [vk](const HighlightStep& step) { return step.vk == vk; }),
        highlightSteps_.end());
    highlightSteps_.push_back(HighlightStep{vk, colorIndex_});
    if (hwnd_ != nullptr && visible_) InvalidateRect(hwnd_, nullptr, FALSE);
    return true;
}

void VirtualKeyboard::RecreateBackBuffer(HDC reference) {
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

void VirtualKeyboard::Paint(HDC target) {
    if (target == nullptr || width_ <= 0 || height_ <= 0) return;
    RecreateBackBuffer(target);
    if (memDc_ == nullptr || memBitmap_ == nullptr) return;

    const RECT full{0, 0, width_, height_};
    FillRect(memDc_, &full, backgroundBrush_);
    SetBkMode(memDc_, TRANSPARENT);

    if (headerFont_ != nullptr) SelectObject(memDc_, headerFont_);
    SetTextColor(memDc_, kHeaderTextColor);
    RECT headerLeft{pad_ + Scale(2, dpi_), pad_, width_ - pad_ - Scale(44, dpi_),
                    pad_ + headerHeight_};
    DrawTextW(memDc_, title_.c_str(), static_cast<int>(title_.size()), &headerLeft,
              DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    const std::wstring pageText = std::to_wstring(page_ + 1) + L"/" +
                                  std::to_wstring(std::max(1, pageCount_));
    RECT headerRight{width_ - pad_ - Scale(48, dpi_), pad_, width_ - pad_,
                     pad_ + headerHeight_};
    DrawTextW(memDc_, pageText.c_str(), static_cast<int>(pageText.size()), &headerRight,
              DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);

    const int keysTop = pad_ + headerHeight_ + headerGap_;
    RECT keyRects[256] = {};
    bool hasKeyRect[256] = {};
    for (int rowIndex = 0; rowIndex < kRowCount; ++rowIndex) {
        const RowDef& row = kRows[rowIndex];
        const int rowWidth = row.count * keyWidth_ + (row.count - 1) * gap_;
        const int left = pad_ + (width_ - pad_ * 2 - rowWidth) / 2;
        const int top = keysTop + rowIndex * (keyHeight_ + gap_);
        for (int col = 0; col < row.count; ++col) {
            const KeyDef& key = row.keys[col];
            RECT rect{
                left + col * (keyWidth_ + gap_),
                top,
                0,
                0};
            rect.right = rect.left + keyWidth_;
            rect.bottom = rect.top + keyHeight_;
            if (key.vk < std::size(keyRects)) {
                keyRects[key.vk] = rect;
                hasKeyRect[key.vk] = true;
            }

            const bool mapped = key.zhuyin != nullptr;
            const int keyColor = key.vk < std::size(keyColors_) ? keyColors_[key.vk] : -1;
            const bool active = keyColor >= 0;
            const COLORREF activeText =
                keyColor == 2 ? kActiveDarkTextColor : kActiveTextColor;
            HBRUSH fill = active ? colorBrushes_[keyColor]
                                 : (mapped ? keyBrush_ : disabledBrush_);
            HGDIOBJ oldPen = SelectObject(memDc_, keyPen_);
            HGDIOBJ oldBrush = SelectObject(memDc_, fill);
            RoundRect(memDc_, rect.left, rect.top, rect.right, rect.bottom,
                      keyRadius_ * 2, keyRadius_ * 2);
            SelectObject(memDc_, oldBrush);
            SelectObject(memDc_, oldPen);

            if (!mapped) {
                if (labelFont_ != nullptr) SelectObject(memDc_, labelFont_);
                SetTextColor(memDc_, active ? activeText : kMutedTextColor);
                DrawTextW(memDc_, key.latin, -1, &rect,
                          DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                continue;
            }

            if (keyFont_ != nullptr) SelectObject(memDc_, keyFont_);
            SetTextColor(memDc_, active ? activeText : kTextColor);
            RECT zhuyinRect = rect;
            zhuyinRect.top -= Scale(2, dpi_);
            DrawTextW(memDc_, key.zhuyin, -1, &zhuyinRect,
                      DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);

            if (labelFont_ != nullptr) SelectObject(memDc_, labelFont_);
            SetTextColor(memDc_, active ? activeText : kMutedTextColor);
            RECT labelRect = rect;
            labelRect.left += Scale(2, dpi_);
            labelRect.right -= Scale(3, dpi_);
            labelRect.top += Scale(1, dpi_);
            labelRect.bottom -= Scale(2, dpi_);
            DrawTextW(memDc_, key.latin, -1, &labelRect,
                      DT_RIGHT | DT_BOTTOM | DT_SINGLELINE | DT_NOPREFIX);
        }
    }

    // Connect highlighted keys with arrows in press order.
    for (size_t index = 1; index < highlightSteps_.size(); ++index) {
        const uint32_t fromVk = highlightSteps_[index - 1].vk;
        const uint32_t toVk = highlightSteps_[index].vk;
        if (fromVk >= std::size(keyRects) || toVk >= std::size(keyRects)) continue;
        if (!hasKeyRect[fromVk] || !hasKeyRect[toVk]) continue;
        DrawArrow(memDc_, keyRects[fromVk], keyRects[toVk],
                  highlightSteps_[index - 1].color, dpi_);
    }

    HPEN oldPen = static_cast<HPEN>(SelectObject(memDc_, borderPen_));
    HBRUSH oldBrush = static_cast<HBRUSH>(SelectObject(memDc_, GetStockObject(NULL_BRUSH)));
    Rectangle(memDc_, 0, 0, width_, height_);
    SelectObject(memDc_, oldBrush);
    SelectObject(memDc_, oldPen);

    BitBlt(target, 0, 0, width_, height_, memDc_, 0, 0, SRCCOPY);
}

LRESULT CALLBACK VirtualKeyboard::StaticWndProc(HWND hwnd, UINT message, WPARAM wParam,
                                                LPARAM lParam) {
    if (message == WM_NCCREATE) {
        auto* create = reinterpret_cast<CREATESTRUCTW*>(lParam);
        auto* self = static_cast<VirtualKeyboard*>(create->lpCreateParams);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
        if (self != nullptr) self->hwnd_ = hwnd;
    }
    auto* self = reinterpret_cast<VirtualKeyboard*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (self != nullptr) return self->WndProc(message, wParam, lParam);
    return DefWindowProcW(hwnd, message, wParam, lParam);
}

LRESULT VirtualKeyboard::WndProc(UINT message, WPARAM wParam, LPARAM lParam) {
    switch (message) {
        case WM_ERASEBKGND:
            return 1;
        case WM_PAINT: {
            PAINTSTRUCT ps{};
            HDC dc = BeginPaint(hwnd_, &ps);
            Paint(dc);
            EndPaint(hwnd_, &ps);
            return 0;
        }
        case WM_MOUSEACTIVATE:
            return MA_NOACTIVATE;
        case WM_DPICHANGED: {
            const int dpi = LOWORD(wParam);
            if (hasCandidateRect_) {
                Show(candidateRect_, dpi, title_, page_, pageCount_);
            } else {
                UpdateMetrics(dpi, width_);
                InvalidateRect(hwnd_, nullptr, FALSE);
            }
            return 0;
        }
        case WM_RBUTTONUP:
            OpenSettingsApp();
            return 0;
        case WM_NCHITTEST:
            return HTCLIENT;
        default:
            break;
    }
    return DefWindowProcW(hwnd_, message, wParam, lParam);
}

}  // namespace conime_win
