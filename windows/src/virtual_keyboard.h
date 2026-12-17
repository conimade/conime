#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <cstdint>
#include <string>

namespace conime_win {

constexpr int kVirtualKeyColorCount = 7;

// 赤 -> 橙 -> 黄 -> 绿 -> 青 -> 蓝 -> 紫 -> 赤 ...
constexpr int NextVirtualKeyColor(int current) {
    if (current < 0 || current >= kVirtualKeyColorCount - 1) return 0;
    return current + 1;
}

class VirtualKeyboard {
public:
    VirtualKeyboard();
    ~VirtualKeyboard();

    bool Create(HINSTANCE instance);
    void Destroy();
    HWND hwnd() const { return hwnd_; }

    // Places the keyboard directly above candidateRect (screen coordinates),
    // matching its width. Falls back below when there is no room above.
    void Show(const RECT& candidateRect, int dpi);
    void Hide();

    // Highlights the virtual key for vk and advances the colour cycle.
    // Returns false when vk has no key on the virtual keyboard.
    bool Highlight(uint32_t vk);

private:
    static LRESULT CALLBACK StaticWndProc(HWND hwnd, UINT message, WPARAM wParam, LPARAM lParam);
    LRESULT WndProc(UINT message, WPARAM wParam, LPARAM lParam);

    void UpdateMetrics(int dpi, int width);
    void RecreateBackBuffer(HDC reference);
    void Paint(HDC target);
    void UpdateRegion();

    std::wstring class_name_;
    HWND hwnd_ = nullptr;
    HINSTANCE instance_ = nullptr;
    HDC memDc_ = nullptr;
    HBITMAP memBitmap_ = nullptr;
    HBITMAP oldBitmap_ = nullptr;
    int memWidth_ = 0;
    int memHeight_ = 0;

    int dpi_ = 96;
    int width_ = 0;
    int height_ = 0;
    int pad_ = 0;
    int gap_ = 0;
    int keyWidth_ = 0;
    int keyHeight_ = 0;
    int keyRadius_ = 0;
    int radius_ = 0;
    HFONT keyFont_ = nullptr;
    HFONT labelFont_ = nullptr;
    HBRUSH backgroundBrush_ = nullptr;
    HBRUSH keyBrush_ = nullptr;
    HBRUSH disabledBrush_ = nullptr;
    HBRUSH colorBrushes_[kVirtualKeyColorCount] = {};
    HPEN borderPen_ = nullptr;
    HPEN keyPen_ = nullptr;
    int colorIndex_ = -1;
    uint32_t activeVk_ = 0;
    RECT candidateRect_{};
    bool hasCandidateRect_ = false;
    bool visible_ = false;
};

}  // namespace conime_win
