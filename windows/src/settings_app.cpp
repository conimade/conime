#include <windows.h>
#include <commctrl.h>
#include <commdlg.h>

#include "settings.h"

#include <algorithm>
#include <cstdlib>
#include <cwchar>
#include <iterator>
#include <string>
#include <vector>

namespace {

using namespace conime_win;

constexpr const wchar_t* kWindowClass = kSettingsWindowClass;
constexpr wchar_t kWindowTitle[] = L"Conime 注音输入法设置";

constexpr int IDC_SCRIPT_SC = 1001;
constexpr int IDC_SCRIPT_TC = 1002;
constexpr int IDC_SCRIPT_TC_SC = 1003;
constexpr int IDC_SCRIPT_SC_TC = 1004;
constexpr int IDC_FONT_SLIDER = 1010;
constexpr int IDC_FONT_VALUE = 1011;
constexpr int IDC_PREVIEW = 1012;
constexpr int IDC_STATUS = 1013;
constexpr int IDC_FONT_FAMILY = 1014;
constexpr int IDC_VIRTUAL_KEYBOARD = 1015;
constexpr int IDC_BADGE_COLOR = 1016;
constexpr int IDC_BADGE_SWATCH = 1017;
constexpr int IDC_SYMBOL_FULL = 1018;
constexpr int IDC_SYMBOL_HALF = 1019;
constexpr int IDC_ANIM_ENABLED = 1020;
constexpr int IDC_COLUMN_COLOR = 1021;
constexpr int IDC_COLUMN_SWATCH = 1022;
constexpr int IDC_ROW_COLOR = 1023;
constexpr int IDC_ROW_SWATCH = 1024;
constexpr int IDC_SELECTION_COLOR = 1025;
constexpr int IDC_SELECTION_SWATCH = 1026;
constexpr int IDC_COLUMN_DURATION = 1027;
constexpr int IDC_ROW_DURATION = 1028;
constexpr int IDC_SCALE_DURATION = 1029;
constexpr int IDC_SCALE_PERCENT = 1030;
constexpr int IDC_PARABOLA_MIN = 1031;
constexpr int IDC_PARABOLA_MAX = 1032;
constexpr int IDC_FLIGHT_DURATION = 1033;
constexpr int IDC_SPEED_INFLUENCE = 1034;
constexpr int IDC_COMMIT_DELAY = 1035;

int Scale(int value, int dpi) {
    return MulDiv(value, dpi, 96);
}

struct AppState {
    HINSTANCE instance = nullptr;
    HWND window = nullptr;
    HWND radioSc = nullptr;
    HWND radioTc = nullptr;
    HWND radioTcSc = nullptr;
    HWND radioScTc = nullptr;
    HWND slider = nullptr;
    HWND fontValue = nullptr;
    HWND fontCombo = nullptr;
    HWND preview = nullptr;
    HWND virtualKeyboardCheck = nullptr;
    HWND fullSymbolRadio = nullptr;
    HWND halfSymbolRadio = nullptr;
    HWND badgeColorButton = nullptr;
    HWND badgeSwatch = nullptr;
    HWND animEnabledCheck = nullptr;
    HWND columnColorButton = nullptr;
    HWND columnSwatch = nullptr;
    HWND rowColorButton = nullptr;
    HWND rowSwatch = nullptr;
    HWND selectionColorButton = nullptr;
    HWND selectionSwatch = nullptr;
    HWND columnDurationEdit = nullptr;
    HWND rowDurationEdit = nullptr;
    HWND commitDelayEdit = nullptr;
    HWND scaleDurationEdit = nullptr;
    HWND scalePercentEdit = nullptr;
    HWND parabolaMinEdit = nullptr;
    HWND parabolaMaxEdit = nullptr;
    HWND flightDurationEdit = nullptr;
    HWND speedInfluenceEdit = nullptr;
    HWND status = nullptr;
    HFONT uiFont = nullptr;
    HFONT previewFont = nullptr;
    HBRUSH badgeBrush = nullptr;
    HBRUSH columnBrush = nullptr;
    HBRUSH rowBrush = nullptr;
    HBRUSH selectionBrush = nullptr;
    COLORREF badgeColor = kDefaultCandidateBadgeColor;
    COLORREF columnFillColor = kDefaultColumnFillColor;
    COLORREF rowFillColor = kDefaultRowFillColor;
    COLORREF selectionColor = kDefaultSelectionColor;
    COLORREF customColors[16] = {};
    int dpi = 96;
    std::vector<std::wstring> fontFamilies;
};

AppState g_app;

int CALLBACK CollectFontFamily(const LOGFONTW* logFont, const TEXTMETRICW*, DWORD,
                               LPARAM lParam) {
    auto* families = reinterpret_cast<std::vector<std::wstring>*>(lParam);
    if (logFont == nullptr || families == nullptr) return 1;
    const std::wstring name = logFont->lfFaceName;
    if (name.empty() || name[0] == L'@') return 1;
    for (const std::wstring& existing : *families) {
        if (_wcsicmp(existing.c_str(), name.c_str()) == 0) return 1;
    }
    families->push_back(name);
    return 1;
}

void SetControlFont(HWND control, HFONT font) {
    if (control != nullptr && font != nullptr) {
        SendMessageW(control, WM_SETFONT, reinterpret_cast<WPARAM>(font), TRUE);
    }
}

std::wstring SelectedScriptMode() {
    if (SendMessageW(g_app.radioSc, BM_GETCHECK, 0, 0) == BST_CHECKED) return L"sc";
    if (SendMessageW(g_app.radioTc, BM_GETCHECK, 0, 0) == BST_CHECKED) return L"tc";
    if (SendMessageW(g_app.radioTcSc, BM_GETCHECK, 0, 0) == BST_CHECKED) return L"tc_sc";
    if (SendMessageW(g_app.radioScTc, BM_GETCHECK, 0, 0) == BST_CHECKED) return L"sc_tc";
    return L"tc";
}

int SliderValue() {
    return static_cast<int>(SendMessageW(g_app.slider, TBM_GETPOS, 0, 0));
}

std::wstring SelectedFontFamily() {
    if (g_app.fontCombo == nullptr) return kDefaultCandidateFontFamily;
    const int index = static_cast<int>(SendMessageW(g_app.fontCombo, CB_GETCURSEL, 0, 0));
    if (index >= 0 && index < static_cast<int>(g_app.fontFamilies.size())) {
        return g_app.fontFamilies[static_cast<size_t>(index)];
    }
    return kDefaultCandidateFontFamily;
}

void PopulateFontFamilies(const std::wstring& selected) {
    g_app.fontFamilies.clear();
    HDC dc = g_app.window != nullptr ? GetDC(g_app.window) : nullptr;
    if (dc != nullptr) {
        LOGFONTW filter{};
        filter.lfCharSet = DEFAULT_CHARSET;
        EnumFontFamiliesExW(dc, &filter, CollectFontFamily,
                            reinterpret_cast<LPARAM>(&g_app.fontFamilies), 0);
        ReleaseDC(g_app.window, dc);
    }
    std::sort(g_app.fontFamilies.begin(), g_app.fontFamilies.end(),
              [](const std::wstring& left, const std::wstring& right) {
                  return _wcsicmp(left.c_str(), right.c_str()) < 0;
              });
    const std::wstring wanted = NormalizeCandidateFontFamily(selected);
    int selectedIndex = -1;
    for (size_t i = 0; i < g_app.fontFamilies.size(); ++i) {
        if (_wcsicmp(g_app.fontFamilies[i].c_str(), wanted.c_str()) == 0) {
            selectedIndex = static_cast<int>(i);
            break;
        }
    }
    if (selectedIndex < 0) {
        g_app.fontFamilies.insert(g_app.fontFamilies.begin(), wanted);
        selectedIndex = 0;
    }
    if (g_app.fontCombo == nullptr) return;
    for (const std::wstring& family : g_app.fontFamilies) {
        SendMessageW(g_app.fontCombo, CB_ADDSTRING, 0,
                     reinterpret_cast<LPARAM>(family.c_str()));
    }
    SendMessageW(g_app.fontCombo, CB_SETCURSEL, static_cast<WPARAM>(selectedIndex), 0);
}

std::wstring ColorText(COLORREF color) {
    wchar_t buffer[16] = {};
    swprintf_s(buffer, L"#%02X%02X%02X", GetRValue(color), GetGValue(color),
               GetBValue(color));
    return buffer;
}

void UpdateSwatch(HWND swatch, HBRUSH& brush, COLORREF color) {
    if (swatch != nullptr) {
        const std::wstring text = ColorText(color);
        SetWindowTextW(swatch, text.c_str());
    }
    if (brush != nullptr) {
        DeleteObject(brush);
        brush = nullptr;
    }
    brush = CreateSolidBrush(color);
    if (swatch != nullptr) InvalidateRect(swatch, nullptr, TRUE);
}

void UpdateBadgeSwatch() {
    UpdateSwatch(g_app.badgeSwatch, g_app.badgeBrush, g_app.badgeColor);
}

void UpdateAnimationSwatches() {
    UpdateSwatch(g_app.columnSwatch, g_app.columnBrush, g_app.columnFillColor);
    UpdateSwatch(g_app.rowSwatch, g_app.rowBrush, g_app.rowFillColor);
    UpdateSwatch(g_app.selectionSwatch, g_app.selectionBrush, g_app.selectionColor);
}

bool ChooseColorFor(HWND owner, COLORREF& color) {
    CHOOSECOLORW chooser{};
    chooser.lStructSize = sizeof(chooser);
    chooser.hwndOwner = owner;
    chooser.rgbResult = color;
    chooser.lpCustColors = g_app.customColors;
    chooser.Flags = CC_FULLOPEN | CC_RGBINIT;
    if (!ChooseColorW(&chooser)) return false;
    color = NormalizeCandidateBadgeColor(chooser.rgbResult);
    return true;
}

void ChooseBadgeColor(HWND owner) {
    if (ChooseColorFor(owner, g_app.badgeColor)) UpdateBadgeSwatch();
}

void ChooseColumnColor(HWND owner) {
    if (ChooseColorFor(owner, g_app.columnFillColor)) {
        UpdateSwatch(g_app.columnSwatch, g_app.columnBrush, g_app.columnFillColor);
    }
}

void ChooseRowColor(HWND owner) {
    if (ChooseColorFor(owner, g_app.rowFillColor)) {
        UpdateSwatch(g_app.rowSwatch, g_app.rowBrush, g_app.rowFillColor);
    }
}

void ChooseSelectionColor(HWND owner) {
    if (ChooseColorFor(owner, g_app.selectionColor)) {
        UpdateSwatch(g_app.selectionSwatch, g_app.selectionBrush, g_app.selectionColor);
    }
}

int ReadEditInt(HWND edit, int fallback) {
    if (edit == nullptr) return fallback;
    wchar_t buffer[32] = {};
    GetWindowTextW(edit, buffer, static_cast<int>(std::size(buffer)));
    wchar_t* end = nullptr;
    const long value = wcstol(buffer, &end, 10);
    if (end == buffer) return fallback;
    return static_cast<int>(value);
}

void SetEditInt(HWND edit, int value) {
    if (edit == nullptr) return;
    const std::wstring text = std::to_wstring(value);
    SetWindowTextW(edit, text.c_str());
}

void UpdatePreview() {
    if (g_app.slider == nullptr || g_app.preview == nullptr) return;
    const int size = ClampCandidateFontSize(SliderValue());
    const std::wstring valueText = std::to_wstring(size) + L" px";
    SetWindowTextW(g_app.fontValue, valueText.c_str());

    const std::wstring family = SelectedFontFamily();
    HFONT newFont = CreateFontW(
        -Scale(size, g_app.dpi), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, family.c_str());
    if (newFont != nullptr) {
        HFONT oldFont = g_app.previewFont;
        g_app.previewFont = newFont;
        SetControlFont(g_app.preview, newFont);
        if (oldFont != nullptr) DeleteObject(oldFont);
    }

    const std::wstring mode = SelectedScriptMode();
    const bool traditionalDisplay = mode == L"tc" || mode == L"tc_sc";
    SetWindowTextW(g_app.preview, traditionalDisplay ? L"物 務 誤 無 五" : L"物 务 误 无 五");
    InvalidateRect(g_app.preview, nullptr, TRUE);
}

void SaveCurrentSettings() {
    AppSettings settings;
    settings.scriptMode = SelectedScriptMode();
    settings.candidateFontSize = ClampCandidateFontSize(SliderValue());
    settings.candidateFontFamily = SelectedFontFamily();
    settings.candidateBadgeColor = NormalizeCandidateBadgeColor(g_app.badgeColor);
    settings.showVirtualKeyboard =
        g_app.virtualKeyboardCheck != nullptr &&
        SendMessageW(g_app.virtualKeyboardCheck, BM_GETCHECK, 0, 0) == BST_CHECKED;
    settings.fullWidthSymbols =
        g_app.fullSymbolRadio == nullptr ||
        SendMessageW(g_app.fullSymbolRadio, BM_GETCHECK, 0, 0) == BST_CHECKED;
    AnimationSettings animation;
    animation.enabled = g_app.animEnabledCheck == nullptr ||
                        SendMessageW(g_app.animEnabledCheck, BM_GETCHECK, 0, 0) == BST_CHECKED;
    animation.columnFillDurationMs = ClampFillDurationMs(
        ReadEditInt(g_app.columnDurationEdit, kDefaultColumnFillDurationMs));
    animation.rowFillDurationMs = ClampFillDurationMs(
        ReadEditInt(g_app.rowDurationEdit, kDefaultRowFillDurationMs));
    animation.columnFillColor = g_app.columnFillColor;
    animation.rowFillColor = g_app.rowFillColor;
    animation.selectionColor = g_app.selectionColor;
    animation.commitDelayMs =
        ClampCommitDelayMs(ReadEditInt(g_app.commitDelayEdit, kDefaultCommitDelayMs));
    animation.scaleDurationMs =
        ClampScaleDurationMs(ReadEditInt(g_app.scaleDurationEdit, kDefaultScaleDurationMs));
    animation.scalePercent =
        ClampScalePercent(ReadEditInt(g_app.scalePercentEdit, kDefaultScalePercent));
    animation.parabolaMinHeight = ClampParabolaHeight(
        ReadEditInt(g_app.parabolaMinEdit, kDefaultParabolaMinHeight));
    animation.parabolaMaxHeight = ClampParabolaHeight(
        ReadEditInt(g_app.parabolaMaxEdit, kDefaultParabolaMaxHeight));
    animation.flightBaseDurationMs = ClampFlightDurationMs(
        ReadEditInt(g_app.flightDurationEdit, kDefaultFlightBaseDurationMs));
    animation.typingSpeedInfluence = ClampTypingSpeedInfluence(
        ReadEditInt(g_app.speedInfluenceEdit, kDefaultTypingSpeedInfluence));
    NormalizeAnimationSettings(animation);
    settings.animation = animation;
    if (SaveSettings(settings)) {
        NotifySettingsChanged();
        SetWindowTextW(g_app.status, L"已保存，设置立即生效。");
    } else {
        MessageBoxW(g_app.window, L"无法写入注册表设置，请检查当前用户权限。",
                    kWindowTitle, MB_OK | MB_ICONERROR);
    }
}

void CreateControls(HWND hwnd, const AppSettings& initial) {
    auto add = [&](const wchar_t* className, const wchar_t* text, DWORD style,
                   int id, int x, int y, int width, int height) -> HWND {
        HWND control = CreateWindowExW(
            0, className, text, WS_CHILD | WS_VISIBLE | style,
            Scale(x, g_app.dpi), Scale(y, g_app.dpi),
            Scale(width, g_app.dpi), Scale(height, g_app.dpi),
            hwnd, reinterpret_cast<HMENU>(static_cast<INT_PTR>(id)),
            g_app.instance, nullptr);
        if (control != nullptr) SetControlFont(control, g_app.uiFont);
        return control;
    };

    // Left column: existing script mode and candidate appearance settings.
    add(L"BUTTON", L"中文简繁模式", BS_GROUPBOX, 0, 16, 12, 448, 132);
    g_app.radioSc = add(L"BUTTON", L"简体（候选显示简体，上屏简体）",
                        BS_AUTORADIOBUTTON | WS_GROUP | WS_TABSTOP,
                        IDC_SCRIPT_SC, 30, 38, 420, 22);
    g_app.radioTc = add(L"BUTTON", L"繁体（候选显示繁体，上屏繁体，默认）",
                        BS_AUTORADIOBUTTON | WS_TABSTOP,
                        IDC_SCRIPT_TC, 30, 62, 420, 22);
    g_app.radioTcSc = add(L"BUTTON", L"繁简（候选显示繁体，上屏转简体）",
                          BS_AUTORADIOBUTTON | WS_TABSTOP,
                          IDC_SCRIPT_TC_SC, 30, 86, 420, 22);
    g_app.radioScTc = add(L"BUTTON", L"简繁（候选显示简体，上屏转繁体）",
                          BS_AUTORADIOBUTTON | WS_TABSTOP,
                          IDC_SCRIPT_SC_TC, 30, 110, 420, 22);

    add(L"STATIC",
        L"提示：默认“繁体”模式不显示简体候选，因此找不到“务”等字；需要输入简体请选择“简体”或“繁简”。",
        SS_LEFT, 0, 20, 150, 440, 34);

    add(L"BUTTON", L"候选字外观", BS_GROUPBOX, 0, 16, 192, 448, 214);
    add(L"STATIC", L"候选字体：", SS_LEFT, 0, 30, 220, 80, 20);
    g_app.fontCombo = add(L"COMBOBOX", L"",
                          CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                          IDC_FONT_FAMILY, 112, 216, 336, 240);
    add(L"STATIC", L"候选字大小：", SS_LEFT, 0, 30, 260, 100, 20);
    g_app.slider = add(TRACKBAR_CLASSW, L"",
                       TBS_HORZ | TBS_AUTOTICKS | WS_TABSTOP,
                       IDC_FONT_SLIDER, 128, 252, 250, 32);
    g_app.fontValue = add(L"STATIC", L"21 px", SS_LEFT, IDC_FONT_VALUE, 386, 260, 60, 20);
    g_app.preview = add(L"STATIC", L"", SS_CENTER | SS_CENTERIMAGE | WS_BORDER,
                        IDC_PREVIEW, 30, 296, 420, 64);
    add(L"STATIC", L"候选角标颜色：", SS_LEFT, 0, 30, 370, 108, 20);
    g_app.badgeColorButton = add(L"BUTTON", L"选择颜色…", BS_PUSHBUTTON | WS_TABSTOP,
                                 IDC_BADGE_COLOR, 144, 364, 100, 26);
    g_app.badgeSwatch = add(L"STATIC", L"", SS_CENTER | SS_CENTERIMAGE | WS_BORDER,
                            IDC_BADGE_SWATCH, 254, 366, 72, 22);
    add(L"STATIC", L"经纬角标 1–8 × 1–8", SS_LEFT, 0, 330, 370, 126, 20);
    g_app.virtualKeyboardCheck = add(
        L"BUTTON", L"展示虚拟键盘（候选窗上方显示按键，按键按色表循环高亮）",
        BS_AUTOCHECKBOX | WS_TABSTOP, IDC_VIRTUAL_KEYBOARD, 30, 414, 420, 24);

    add(L"BUTTON", L"符号宽度（Shift 标点与长按符号输入）", BS_GROUPBOX, 0, 16, 446, 448, 76);
    g_app.fullSymbolRadio = add(L"BUTTON", L"全角符号（默认）",
                                BS_AUTORADIOBUTTON | WS_GROUP | WS_TABSTOP,
                                IDC_SYMBOL_FULL, 30, 470, 190, 22);
    g_app.halfSymbolRadio = add(L"BUTTON", L"半角符号",
                                BS_AUTORADIOBUTTON | WS_TABSTOP,
                                IDC_SYMBOL_HALF, 230, 470, 190, 22);

    // Right column: selection grid fills and commit launch animation.
    add(L"BUTTON", L"选字动效", BS_GROUPBOX, 0, 476, 12, 228, 190);
    g_app.animEnabledCheck = add(
        L"BUTTON", L"启用选字与上屏动效",
        BS_AUTOCHECKBOX | WS_TABSTOP, IDC_ANIM_ENABLED, 490, 36, 204, 22);

    add(L"STATIC", L"列填充颜色：", SS_LEFT, 0, 490, 66, 84, 18);
    g_app.columnColorButton = add(L"BUTTON", L"选择…", BS_PUSHBUTTON | WS_TABSTOP,
                                  IDC_COLUMN_COLOR, 576, 61, 52, 24);
    g_app.columnSwatch = add(L"STATIC", L"", SS_CENTER | SS_CENTERIMAGE | WS_BORDER,
                             IDC_COLUMN_SWATCH, 634, 63, 62, 20);

    add(L"STATIC", L"列填充时长(ms)：", SS_LEFT, 0, 490, 92, 112, 18);
    g_app.columnDurationEdit = add(L"EDIT", L"", ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP,
                                   IDC_COLUMN_DURATION, 606, 88, 58, 22);

    add(L"STATIC", L"行填充颜色：", SS_LEFT, 0, 490, 115, 84, 18);
    g_app.rowColorButton = add(L"BUTTON", L"选择…", BS_PUSHBUTTON | WS_TABSTOP,
                               IDC_ROW_COLOR, 576, 110, 52, 24);
    g_app.rowSwatch = add(L"STATIC", L"", SS_CENTER | SS_CENTERIMAGE | WS_BORDER,
                          IDC_ROW_SWATCH, 634, 112, 62, 20);

    add(L"STATIC", L"行填充时长(ms)：", SS_LEFT, 0, 490, 141, 112, 18);
    g_app.rowDurationEdit = add(L"EDIT", L"", ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP,
                                IDC_ROW_DURATION, 606, 137, 58, 22);

    add(L"STATIC", L"选中底色：", SS_LEFT, 0, 490, 165, 84, 18);
    g_app.selectionColorButton = add(L"BUTTON", L"选择…", BS_PUSHBUTTON | WS_TABSTOP,
                                     IDC_SELECTION_COLOR, 576, 160, 52, 24);
    g_app.selectionSwatch = add(L"STATIC", L"", SS_CENTER | SS_CENTERIMAGE | WS_BORDER,
                                IDC_SELECTION_SWATCH, 634, 162, 62, 20);

    add(L"BUTTON", L"上屏抛射动效", BS_GROUPBOX, 0, 476, 206, 228, 306);
    add(L"STATIC", L"选字后上屏延迟(ms)：", SS_LEFT, 0, 490, 236, 136, 18);
    g_app.commitDelayEdit = add(L"EDIT", L"", ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP,
                                IDC_COMMIT_DELAY, 630, 232, 60, 22);
    add(L"STATIC", L"放大时长(ms)：", SS_LEFT, 0, 490, 264, 118, 18);
    g_app.scaleDurationEdit = add(L"EDIT", L"", ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP,
                                  IDC_SCALE_DURATION, 610, 260, 80, 22);
    add(L"STATIC", L"放大比例(%)：", SS_LEFT, 0, 490, 292, 118, 18);
    g_app.scalePercentEdit = add(L"EDIT", L"", ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP,
                                 IDC_SCALE_PERCENT, 610, 288, 80, 22);
    add(L"STATIC", L"抛物最低高度(px)：", SS_LEFT, 0, 490, 320, 136, 18);
    g_app.parabolaMinEdit = add(L"EDIT", L"", ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP,
                                IDC_PARABOLA_MIN, 630, 316, 60, 22);
    add(L"STATIC", L"抛物最高高度(px)：", SS_LEFT, 0, 490, 348, 136, 18);
    g_app.parabolaMaxEdit = add(L"EDIT", L"", ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP,
                                IDC_PARABOLA_MAX, 630, 344, 60, 22);
    add(L"STATIC", L"抛射基础时长(ms)：", SS_LEFT, 0, 490, 376, 136, 18);
    g_app.flightDurationEdit = add(L"EDIT", L"", ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP,
                                   IDC_FLIGHT_DURATION, 630, 372, 60, 22);
    add(L"STATIC", L"打字速度影响(%)：", SS_LEFT, 0, 490, 404, 136, 18);
    g_app.speedInfluenceEdit = add(L"EDIT", L"", ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP,
                                   IDC_SPEED_INFLUENCE, 630, 400, 60, 22);
    add(L"STATIC",
        L"说明：SHIFT 选字后先停留指定延迟再上屏；打字越快抛射越快，影响为 0 时速度固定；抛射高度在最低与最高之间随机。",
        SS_LEFT, 0, 490, 432, 204, 72);

    g_app.status = add(L"STATIC", L"设置保存后立即生效。", SS_LEFT, IDC_STATUS, 16, 534, 488, 22);
    add(L"BUTTON", L"保存", BS_DEFPUSHBUTTON | WS_TABSTOP, IDOK, 520, 528, 88, 30);
    add(L"BUTTON", L"关闭", BS_PUSHBUTTON | WS_TABSTOP, IDCANCEL, 616, 528, 88, 30);

    if (g_app.slider != nullptr) {
        SendMessageW(g_app.slider, TBM_SETRANGE, TRUE,
                     MAKELPARAM(kMinCandidateFontSize, kMaxCandidateFontSize));
        SendMessageW(g_app.slider, TBM_SETTICFREQ, 2, 0);
        SendMessageW(g_app.slider, TBM_SETLINESIZE, 0, 1);
        SendMessageW(g_app.slider, TBM_SETPAGESIZE, 0, 2);
        SendMessageW(g_app.slider, TBM_SETPOS, TRUE, initial.candidateFontSize);
    }

    const std::wstring mode = NormalizeScriptMode(initial.scriptMode);
    HWND selected = g_app.radioTc;
    if (mode == L"sc") selected = g_app.radioSc;
    else if (mode == L"tc_sc") selected = g_app.radioTcSc;
    else if (mode == L"sc_tc") selected = g_app.radioScTc;
    if (selected != nullptr) SendMessageW(selected, BM_SETCHECK, BST_CHECKED, 0);

    PopulateFontFamilies(initial.candidateFontFamily);
    if (g_app.virtualKeyboardCheck != nullptr) {
        SendMessageW(g_app.virtualKeyboardCheck, BM_SETCHECK,
                     initial.showVirtualKeyboard ? BST_CHECKED : BST_UNCHECKED, 0);
    }
    HWND symbolWidthSelected =
        initial.fullWidthSymbols ? g_app.fullSymbolRadio : g_app.halfSymbolRadio;
    if (symbolWidthSelected != nullptr) {
        SendMessageW(symbolWidthSelected, BM_SETCHECK, BST_CHECKED, 0);
    }
    if (g_app.animEnabledCheck != nullptr) {
        SendMessageW(g_app.animEnabledCheck, BM_SETCHECK,
                     initial.animation.enabled ? BST_CHECKED : BST_UNCHECKED, 0);
    }
    SetEditInt(g_app.columnDurationEdit, initial.animation.columnFillDurationMs);
    SetEditInt(g_app.rowDurationEdit, initial.animation.rowFillDurationMs);
    SetEditInt(g_app.commitDelayEdit, initial.animation.commitDelayMs);
    SetEditInt(g_app.scaleDurationEdit, initial.animation.scaleDurationMs);
    SetEditInt(g_app.scalePercentEdit, initial.animation.scalePercent);
    SetEditInt(g_app.parabolaMinEdit, initial.animation.parabolaMinHeight);
    SetEditInt(g_app.parabolaMaxEdit, initial.animation.parabolaMaxHeight);
    SetEditInt(g_app.flightDurationEdit, initial.animation.flightBaseDurationMs);
    SetEditInt(g_app.speedInfluenceEdit, initial.animation.typingSpeedInfluence);

    g_app.badgeColor = NormalizeCandidateBadgeColor(initial.candidateBadgeColor);
    g_app.columnFillColor = NormalizeCandidateBadgeColor(initial.animation.columnFillColor);
    g_app.rowFillColor = NormalizeCandidateBadgeColor(initial.animation.rowFillColor);
    g_app.selectionColor = NormalizeCandidateBadgeColor(initial.animation.selectionColor);
    UpdateBadgeSwatch();
    UpdateAnimationSwatches();
    UpdatePreview();
}

LRESULT CALLBACK WndProc(HWND hwnd, UINT message, WPARAM wParam, LPARAM lParam) {
    switch (message) {
        case WM_CLOSE:
            DestroyWindow(hwnd);
            return 0;
        case WM_DESTROY:
            if (g_app.previewFont != nullptr) {
                DeleteObject(g_app.previewFont);
                g_app.previewFont = nullptr;
            }
            if (g_app.uiFont != nullptr) {
                DeleteObject(g_app.uiFont);
                g_app.uiFont = nullptr;
            }
            if (g_app.badgeBrush != nullptr) {
                DeleteObject(g_app.badgeBrush);
                g_app.badgeBrush = nullptr;
            }
            if (g_app.columnBrush != nullptr) {
                DeleteObject(g_app.columnBrush);
                g_app.columnBrush = nullptr;
            }
            if (g_app.rowBrush != nullptr) {
                DeleteObject(g_app.rowBrush);
                g_app.rowBrush = nullptr;
            }
            if (g_app.selectionBrush != nullptr) {
                DeleteObject(g_app.selectionBrush);
                g_app.selectionBrush = nullptr;
            }
            PostQuitMessage(0);
            return 0;
        case WM_COMMAND: {
            const int id = LOWORD(wParam);
            if (id >= IDC_SCRIPT_SC && id <= IDC_SCRIPT_SC_TC) {
                if (HIWORD(wParam) == BN_CLICKED) UpdatePreview();
                return 0;
            }
            if (id == IDC_FONT_FAMILY) {
                if (HIWORD(wParam) == CBN_SELCHANGE) UpdatePreview();
                return 0;
            }
            if (id == IDC_BADGE_COLOR && HIWORD(wParam) == BN_CLICKED) {
                ChooseBadgeColor(hwnd);
                return 0;
            }
            if (id == IDC_COLUMN_COLOR && HIWORD(wParam) == BN_CLICKED) {
                ChooseColumnColor(hwnd);
                return 0;
            }
            if (id == IDC_ROW_COLOR && HIWORD(wParam) == BN_CLICKED) {
                ChooseRowColor(hwnd);
                return 0;
            }
            if (id == IDC_SELECTION_COLOR && HIWORD(wParam) == BN_CLICKED) {
                ChooseSelectionColor(hwnd);
                return 0;
            }
            if (id == IDOK) {
                SaveCurrentSettings();
                return 0;
            }
            if (id == IDCANCEL) {
                DestroyWindow(hwnd);
                return 0;
            }
            break;
        }
        case WM_HSCROLL:
            if (reinterpret_cast<HWND>(lParam) == g_app.slider) {
                UpdatePreview();
            }
            return 0;
        case WM_CTLCOLORSTATIC: {
            HDC dc = reinterpret_cast<HDC>(wParam);
            HWND control = reinterpret_cast<HWND>(lParam);
            if (control != nullptr && GetDlgCtrlID(control) == IDC_PREVIEW) {
                SetBkMode(dc, OPAQUE);
                SetBkColor(dc, RGB(255, 255, 255));
                return reinterpret_cast<LRESULT>(GetStockObject(WHITE_BRUSH));
            }
            if (control != nullptr) {
                const int id = GetDlgCtrlID(control);
                COLORREF swatchColor = 0;
                HBRUSH swatchBrush = nullptr;
                bool isSwatch = true;
                if (id == IDC_BADGE_SWATCH) {
                    swatchColor = g_app.badgeColor;
                    swatchBrush = g_app.badgeBrush;
                } else if (id == IDC_COLUMN_SWATCH) {
                    swatchColor = g_app.columnFillColor;
                    swatchBrush = g_app.columnBrush;
                } else if (id == IDC_ROW_SWATCH) {
                    swatchColor = g_app.rowFillColor;
                    swatchBrush = g_app.rowBrush;
                } else if (id == IDC_SELECTION_SWATCH) {
                    swatchColor = g_app.selectionColor;
                    swatchBrush = g_app.selectionBrush;
                } else {
                    isSwatch = false;
                }
                if (isSwatch && swatchBrush != nullptr) {
                    const int luminance = (GetRValue(swatchColor) * 299 +
                                           GetGValue(swatchColor) * 587 +
                                           GetBValue(swatchColor) * 114) /
                                          1000;
                    SetBkMode(dc, OPAQUE);
                    SetBkColor(dc, swatchColor);
                    SetTextColor(dc, luminance > 150 ? RGB(0, 0, 0) : RGB(255, 255, 255));
                    return reinterpret_cast<LRESULT>(swatchBrush);
                }
            }
            SetBkMode(dc, TRANSPARENT);
            return reinterpret_cast<LRESULT>(GetSysColorBrush(COLOR_BTNFACE));
        }
        case WM_KEYDOWN:
            if (wParam == VK_ESCAPE) {
                DestroyWindow(hwnd);
                return 0;
            }
            break;
        default:
            break;
    }
    return DefWindowProcW(hwnd, message, wParam, lParam);
}

}  // namespace

int WINAPI wWinMain(HINSTANCE instance, HINSTANCE, PWSTR, int showCommand) {
    HANDLE settingsMutex = CreateMutexW(nullptr, TRUE, L"Local\\ConimeSettingsSingleton");
    if (settingsMutex != nullptr && GetLastError() == ERROR_ALREADY_EXISTS) {
        HWND existing = FindWindowW(kSettingsWindowClass, nullptr);
        if (existing != nullptr) {
            if (IsIconic(existing)) {
                ShowWindow(existing, SW_RESTORE);
            } else {
                ShowWindow(existing, SW_SHOW);
            }
            SetForegroundWindow(existing);
        }
        CloseHandle(settingsMutex);
        return 0;
    }
    EnsureTrayRunning();
    SetProcessDPIAware();
    INITCOMMONCONTROLSEX icc{};
    icc.dwSize = sizeof(icc);
    icc.dwICC = ICC_BAR_CLASSES;
    InitCommonControlsEx(&icc);

    g_app.instance = instance;

    HDC screen = GetDC(nullptr);
    g_app.dpi = screen != nullptr ? GetDeviceCaps(screen, LOGPIXELSX) : 96;
    if (screen != nullptr) ReleaseDC(nullptr, screen);
    if (g_app.dpi <= 0) g_app.dpi = 96;

    NONCLIENTMETRICSW metrics{};
    metrics.cbSize = sizeof(metrics);
    if (SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, sizeof(metrics), &metrics, 0)) {
        g_app.uiFont = CreateFontIndirectW(&metrics.lfMessageFont);
    }
    if (g_app.uiFont == nullptr) {
        g_app.uiFont = CreateFontW(
            -Scale(13, g_app.dpi), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Microsoft YaHei UI");
    }

    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = WndProc;
    wc.hInstance = instance;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    wc.hIcon = LoadIconW(nullptr, IDI_APPLICATION);
    wc.hbrBackground = reinterpret_cast<HBRUSH>(COLOR_BTNFACE + 1);
    wc.lpszClassName = kWindowClass;
    if (RegisterClassExW(&wc) == 0) return 1;

    const DWORD style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    RECT rect{0, 0, Scale(720, g_app.dpi), Scale(576, g_app.dpi)};
    AdjustWindowRectEx(&rect, style, FALSE, 0);
    RECT work{};
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &work, 0);
    const int width = rect.right - rect.left;
    const int height = rect.bottom - rect.top;
    const int x = work.left + ((work.right - work.left) - width) / 2;
    const int y = work.top + ((work.bottom - work.top) - height) / 2;

    const AppSettings initial = LoadSettings();
    HWND hwnd = CreateWindowExW(
        0, kWindowClass, kWindowTitle, style,
        x, y, width, height, nullptr, nullptr, instance, nullptr);
    if (hwnd == nullptr) return 1;
    g_app.window = hwnd;
    CreateControls(hwnd, initial);

    ShowWindow(hwnd, showCommand == SW_SHOWMINIMIZED ? SW_SHOWNORMAL : showCommand);
    UpdateWindow(hwnd);

    MSG msg{};
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
        if (!IsDialogMessageW(hwnd, &msg)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if (settingsMutex != nullptr) CloseHandle(settingsMutex);
    return static_cast<int>(msg.wParam);
}
