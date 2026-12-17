#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <functional>
#include <string>
#include <vector>

namespace conime_win {

struct WindowState;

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
    void SetSettingsChangedCallback(std::function<void()> callback);
    void SetItemClickedCallback(std::function<void(int)> callback);

private:
    static LRESULT CALLBACK StaticWndProc(HWND hwnd, UINT message, WPARAM wParam, LPARAM lParam);
    LRESULT WndProc(UINT message, WPARAM wParam, LPARAM lParam);

    void UpdateMetrics(int dpi);
    void RecreateBackBuffer(HDC reference);
    void Paint(HDC target);
    void PositionAndShow();

    std::wstring class_name_;
    HWND hwnd_ = nullptr;
    HINSTANCE instance_ = nullptr;
    HDC memDc_ = nullptr;
    HBITMAP memBitmap_ = nullptr;
    HBITMAP oldBitmap_ = nullptr;
    int memWidth_ = 0;
    int memHeight_ = 0;

    int dpi_ = 96;
    int candidateFontSize_ = 21;
    std::wstring candidateFontFamily_ = L"Microsoft JhengHei UI";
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
    HBRUSH backgroundBrush_ = nullptr;
    HBRUSH cellBrush_ = nullptr;
    HBRUSH selectedBrush_ = nullptr;
    HBRUSH borderBrush_ = nullptr;
    HPEN borderPen_ = nullptr;

    bool visible_ = false;
    bool symbols_ = false;
    std::wstring title_;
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
};

}  // namespace conime_win
