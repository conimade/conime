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
#include <vector>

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

    // Places the keyboard flush above candidateRect (screen coordinates),
    // matching its width. It always stays above the candidate window; callers
    // reserve HeightFor() above the candidate so it never needs to flip below.
    // The composition/page header is drawn at the top of the keyboard so it
    // stays above the keys instead of sitting between the keys and candidates.
    void Show(const RECT& candidateRect, int dpi, const std::wstring& title,
              int page, int pageCount);
    void Hide();

    // Height the keyboard would occupy for a candidate window of the given
    // width at the given DPI, without changing the current layout.
    int HeightFor(int candidateWidth, int dpi) const;

    // Which side of the candidate window the keyboard is attached to, so both
    // windows can square their touching corners and join without a gap.
    enum class Attachment { kNone, kAbove };
    Attachment attachment() const { return attachment_; }

    // Highlights the virtual key for vk and advances the colour cycle. Keys
    // stay highlighted until a character is committed or the service is
    // deactivated; pressing the same key again moves it to the newest colour.
    // Consecutive highlighted keys are connected with arrows in press order.
    // Returns false when vk has no key on the virtual keyboard.
    bool Highlight(uint32_t vk);

    // Removes the highlight and arrow connections for a key whose input was
    // deleted with Backspace, rolling the colour cycle back if it was the last.
    bool RemoveHighlight(uint32_t vk);

    // Clears every key highlight and arrow, and restarts the colour cycle at 赤.
    void ResetHighlights();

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
    int headerHeight_ = 0;
    int headerGap_ = 0;
    HFONT keyFont_ = nullptr;
    HFONT labelFont_ = nullptr;
    HFONT headerFont_ = nullptr;
    HBRUSH backgroundBrush_ = nullptr;
    HBRUSH keyBrush_ = nullptr;
    HBRUSH disabledBrush_ = nullptr;
    HBRUSH colorBrushes_[kVirtualKeyColorCount] = {};
    HPEN borderPen_ = nullptr;
    HPEN keyPen_ = nullptr;
    struct HighlightStep {
        uint32_t vk = 0;
        int color = -1;
    };
    int colorIndex_ = -1;
    int keyColors_[256] = {};
    std::vector<HighlightStep> highlightSteps_;
    std::wstring title_;
    int page_ = 0;
    int pageCount_ = 0;
    RECT candidateRect_{};
    bool hasCandidateRect_ = false;
    bool visible_ = false;
    Attachment attachment_ = Attachment::kNone;
};

}  // namespace conime_win
