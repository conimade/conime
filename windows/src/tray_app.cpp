#include <windows.h>
#include <shellapi.h>

#include "settings.h"

#include <vector>

namespace {

using namespace conime_win;

constexpr wchar_t kTrayWindowClass[] = L"ConimeTrayWindowClass";
constexpr wchar_t kTrayMutexName[] = L"Local\\ConimeTraySingleton";
constexpr UINT kTrayCallbackMessage = WM_APP + 1;
constexpr UINT kTrayIconId = 1;

HICON g_icon = nullptr;
bool g_iconOwned = false;
NOTIFYICONDATAW g_nid{};
bool g_iconAdded = false;
UINT g_taskbarCreatedMessage = 0;
ULONGLONG g_lastOpenTick = 0;

HICON CreateTrayIcon(int size) {
    if (size < 8) size = 16;
    BITMAPINFO bmi{};
    bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    HDC screen = GetDC(nullptr);
    HDC dc = CreateCompatibleDC(screen);
    void* bits = nullptr;
    HBITMAP color = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &bits, nullptr, 0);
    if (screen == nullptr || dc == nullptr || color == nullptr || bits == nullptr) {
        if (color != nullptr) DeleteObject(color);
        if (dc != nullptr) DeleteDC(dc);
        if (screen != nullptr) ReleaseDC(nullptr, screen);
        return nullptr;
    }

    HGDIOBJ oldBitmap = SelectObject(dc, color);
    RECT full{0, 0, size, size};
    HBRUSH background = CreateSolidBrush(RGB(47, 107, 255));
    FillRect(dc, &full, background);
    DeleteObject(background);

    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, RGB(255, 255, 255));
    HFONT font = CreateFontW(
        -MulDiv(size, 70, 100), 0, 0, 0, FW_BOLD, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Microsoft YaHei UI");
    HGDIOBJ oldFont = SelectObject(dc, font);
    DrawTextW(dc, L"注", 1, &full,
              DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    SelectObject(dc, oldFont);
    if (font != nullptr) DeleteObject(font);
    SelectObject(dc, oldBitmap);
    GdiFlush();

    const int radius = size / 5;
    auto* pixels = static_cast<uint32_t*>(bits);
    const int rowWords = (size + 15) / 16;
    const int maskStride = rowWords * 2;
    std::vector<BYTE> mask(static_cast<size_t>(maskStride) * size, 0);
    for (int y = 0; y < size; ++y) {
        for (int x = 0; x < size; ++x) {
            bool inside = true;
            bool inCorner = false;
            int cornerX = 0;
            int cornerY = 0;
            if (x < radius && y < radius) {
                inCorner = true;
                cornerX = radius;
                cornerY = radius;
            } else if (x >= size - radius && y < radius) {
                inCorner = true;
                cornerX = size - radius;
                cornerY = radius;
            } else if (x < radius && y >= size - radius) {
                inCorner = true;
                cornerX = radius;
                cornerY = size - radius;
            } else if (x >= size - radius && y >= size - radius) {
                inCorner = true;
                cornerX = size - radius;
                cornerY = size - radius;
            }
            if (inCorner) {
                const int dx = (2 * x + 1) - 2 * cornerX;
                const int dy = (2 * y + 1) - 2 * cornerY;
                inside = dx * dx + dy * dy <= (2 * radius) * (2 * radius);
            }
            uint32_t& pixel = pixels[y * size + x];
            if (inside) {
                pixel |= 0xFF000000u;
            } else {
                pixel = 0;
                mask[static_cast<size_t>(y) * maskStride + x / 8] |=
                    static_cast<BYTE>(0x80 >> (x % 8));
            }
        }
    }

    HBITMAP maskBitmap = CreateBitmap(size, size, 1, 1, mask.data());
    ICONINFO info{};
    info.fIcon = TRUE;
    info.hbmMask = maskBitmap;
    info.hbmColor = color;
    HICON icon = CreateIconIndirect(&info);
    if (maskBitmap != nullptr) DeleteObject(maskBitmap);
    DeleteObject(color);
    DeleteDC(dc);
    ReleaseDC(nullptr, screen);
    return icon;
}

void AddTrayIcon(HWND hwnd) {
    g_nid = {};
    g_nid.cbSize = sizeof(g_nid);
    g_nid.hWnd = hwnd;
    g_nid.uID = kTrayIconId;
    g_nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    g_nid.uCallbackMessage = kTrayCallbackMessage;
    g_nid.hIcon = g_icon;
    lstrcpynW(g_nid.szTip, L"Conime 注音输入法（右键打开设置）",
              ARRAYSIZE(g_nid.szTip));
    if (Shell_NotifyIconW(NIM_ADD, &g_nid)) {
        g_iconAdded = true;
    }
}

void RemoveTrayIcon() {
    if (!g_iconAdded) return;
    Shell_NotifyIconW(NIM_DELETE, &g_nid);
    g_iconAdded = false;
}

void OpenSettingsFromTray() {
    const ULONGLONG now = GetTickCount64();
    if (now - g_lastOpenTick < 400) return;
    g_lastOpenTick = now;
    OpenSettingsApp();
}

LRESULT CALLBACK WndProc(HWND hwnd, UINT message, WPARAM wParam, LPARAM lParam) {
    if (g_taskbarCreatedMessage != 0 && message == g_taskbarCreatedMessage) {
        g_iconAdded = false;
        AddTrayIcon(hwnd);
        return 0;
    }
    switch (message) {
        case kTrayCallbackMessage: {
            if (wParam != kTrayIconId) return 0;
            const UINT event = LOWORD(lParam);
            if (event == WM_RBUTTONUP || event == WM_CONTEXTMENU ||
                event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK) {
                OpenSettingsFromTray();
            }
            return 0;
        }
        case WM_DESTROY:
            RemoveTrayIcon();
            PostQuitMessage(0);
            return 0;
        default:
            break;
    }
    return DefWindowProcW(hwnd, message, wParam, lParam);
}

}  // namespace

int WINAPI wWinMain(HINSTANCE instance, HINSTANCE, PWSTR, int) {
    HANDLE mutex = CreateMutexW(nullptr, TRUE, kTrayMutexName);
    if (mutex == nullptr || GetLastError() == ERROR_ALREADY_EXISTS) {
        if (mutex != nullptr) CloseHandle(mutex);
        return 0;
    }

    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = WndProc;
    wc.hInstance = instance;
    wc.lpszClassName = kTrayWindowClass;
    if (RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
        CloseHandle(mutex);
        return 1;
    }

    HWND hwnd = CreateWindowExW(0, kTrayWindowClass, L"Conime Tray", WS_OVERLAPPED,
                                0, 0, 0, 0, nullptr, nullptr, instance, nullptr);
    if (hwnd == nullptr) {
        CloseHandle(mutex);
        return 1;
    }

    g_taskbarCreatedMessage = RegisterWindowMessageW(L"TaskbarCreated");
    g_icon = CreateTrayIcon(32);
    if (g_icon != nullptr) {
        g_iconOwned = true;
    } else {
        g_icon = LoadIconW(nullptr, IDI_APPLICATION);
    }
    AddTrayIcon(hwnd);

    MSG msg{};
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    if (g_iconOwned && g_icon != nullptr) DestroyIcon(g_icon);
    g_icon = nullptr;
    CloseHandle(mutex);
    return static_cast<int>(msg.wParam);
}
