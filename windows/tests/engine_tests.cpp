#include "engine.h"
#include "settings.h"
#include "virtual_keyboard.h"

#include <windows.h>

#include <cstdio>
#include <initializer_list>
#include <string>

namespace {

int g_failures = 0;

void Check(bool condition, const char* expression, int line) {
    if (!condition) {
        ++g_failures;
        std::printf("FAIL %s:%d  %s\n", __FILE__, line, expression);
    }
}

#define CHECK(expr) Check((expr), #expr, __LINE__)

conime_win::KeyInput Key(uint32_t vk, bool shift = false, bool ctrl = false,
                         bool alt = false) {
    conime_win::KeyInput input;
    input.vk = vk;
    input.shift = shift;
    input.ctrl = ctrl;
    input.alt = alt;
    return input;
}

conime_win::EngineOutcome Press(conime_win::Engine& engine, uint32_t vk,
                                bool shift = false) {
    return engine.HandleKey(Key(vk, shift));
}

void Type(conime_win::Engine& engine, std::initializer_list<uint32_t> keys) {
    for (uint32_t vk : keys) Press(engine, vk);
}

const wchar_t kㄅ[] = L"\u3105";
const wchar_t kㄆ[] = L"\u3106";
const wchar_t kㄇ[] = L"\u3107";
const wchar_t kㄧ[] = L"\u3127";
const wchar_t kㄨ[] = L"\u3128";
const wchar_t kㄩ[] = L"\u3129";
const wchar_t kㄚ[] = L"\u311A";
const wchar_t kㄛ[] = L"\u311B";
const wchar_t kㄜ[] = L"\u311C";
const wchar_t kㄝ[] = L"\u311D";
const wchar_t kㄞ[] = L"\u311E";
const wchar_t kㄦ[] = L"\u3126";
const wchar_t kTone2[] = L"\u02CA";
const wchar_t kTone3[] = L"\u02C7";
const wchar_t kTone4[] = L"\u02CB";

}  // namespace

int wmain(int argc, wchar_t** argv) {
    using namespace conime_win;

    CHECK(ClampCandidateFontSize(0) == kMinCandidateFontSize);
    CHECK(ClampCandidateFontSize(21) == 21);
    CHECK(ClampCandidateFontSize(999) == kMaxCandidateFontSize);
    CHECK(NormalizeScriptMode(L"SC") == L"sc");
    CHECK(NormalizeScriptMode(L"tc_sc") == L"tc_sc");
    CHECK(NormalizeScriptMode(L"bogus") == L"tc");
    CHECK(NormalizeCandidateFontFamily(L"") == std::wstring(kDefaultCandidateFontFamily));
    CHECK(NormalizeCandidateFontFamily(L"   ") == std::wstring(kDefaultCandidateFontFamily));
    CHECK(NormalizeCandidateFontFamily(L"  SimSun  ") == L"SimSun");
    CHECK(NormalizeCandidateFontFamily(std::wstring(64, L'A')).size() == LF_FACESIZE - 1);
    CHECK(NextVirtualKeyColor(-1) == 0);
    CHECK(NextVirtualKeyColor(0) == 1);
    CHECK(NextVirtualKeyColor(5) == 6);
    CHECK(NextVirtualKeyColor(6) == 0);
    CHECK(NextVirtualKeyColor(7) == 0);
    CHECK(AppSettings{}.fullWidthSymbols);
    CHECK(NormalizeCandidateBadgeColor(RGB(1, 2, 3)) == RGB(1, 2, 3));
    CHECK((NormalizeCandidateBadgeColor(0xAA123456u) & 0xFF000000u) == 0);
    CHECK(ClampFillDurationMs(-5) == 0);
    CHECK(ClampFillDurationMs(99999) == kMaxFillDurationMs);
    CHECK(ClampCommitDelayMs(-1) == 0);
    CHECK(ClampCommitDelayMs(350) == 350);
    CHECK(ClampCommitDelayMs(99999) == kMaxCommitDelayMs);
    CHECK(kDefaultCommitDelayMs == 350);
    CHECK(ClampScaleDurationMs(100) == 100);
    CHECK(ClampScalePercent(10) == kMinScalePercent);
    CHECK(ClampScalePercent(999) == kMaxScalePercent);
    CHECK(ClampParabolaHeight(-1) == 0);
    CHECK(ClampParabolaHeight(9999) == kMaxParabolaHeight);
    CHECK(ClampFlightDurationMs(0) == kMinFlightDurationMs);
    CHECK(ClampFlightDurationMs(9999) == kMaxFlightDurationMs);
    CHECK(ClampTypingSpeedInfluence(150) == kMaxTypingSpeedInfluence);
    {
        AnimationSettings animation;
        animation.columnFillDurationMs = -1;
        animation.rowFillDurationMs = 5000;
        animation.columnFillColor = 0xFF112233u;
        animation.rowFillColor = 0xFF445566u;
        animation.selectionColor = 0xFF778899u;
        animation.commitDelayMs = 99999;
        animation.scaleDurationMs = 9999;
        animation.scalePercent = 1;
        animation.parabolaMinHeight = 600;
        animation.parabolaMaxHeight = 100;
        animation.flightBaseDurationMs = 1;
        animation.typingSpeedInfluence = 500;
        NormalizeAnimationSettings(animation);
        CHECK(animation.columnFillDurationMs == 0);
        CHECK(animation.rowFillDurationMs == kMaxFillDurationMs);
        CHECK(animation.columnFillColor == 0x00112233u);
        CHECK(animation.rowFillColor == 0x00445566u);
        CHECK(animation.selectionColor == 0x00778899u);
        CHECK(animation.commitDelayMs == kMaxCommitDelayMs);
        CHECK(animation.scaleDurationMs == kMaxScaleDurationMs);
        CHECK(animation.scalePercent == kMinScalePercent);
        CHECK(animation.parabolaMinHeight == 100 && animation.parabolaMaxHeight == 600);
        CHECK(animation.flightBaseDurationMs == kMinFlightDurationMs);
        CHECK(animation.typingSpeedInfluence == kMaxTypingSpeedInfluence);
    }
    {
        VirtualKeyboard keyboard;
        CHECK(keyboard.Highlight('1'));
        CHECK(keyboard.Highlight('U'));
        CHECK(keyboard.Highlight('Q'));
        CHECK(keyboard.RemoveHighlight('Q'));
        CHECK(!keyboard.RemoveHighlight('Q'));
        CHECK(keyboard.RemoveHighlight('U'));
        keyboard.ResetHighlights();
        CHECK(!keyboard.RemoveHighlight('1'));
    }

    wchar_t tempPath[MAX_PATH] = {};
    GetTempPathW(MAX_PATH, tempPath);
    std::wstring appDataRoot =
        std::wstring(tempPath) + L"ConimeTests_" + std::to_wstring(GetCurrentProcessId());
    CreateDirectoryW(appDataRoot.c_str(), nullptr);
    SetEnvironmentVariableW(L"APPDATA", appDataRoot.c_str());

    std::wstring assetDir;
    if (argc > 1) {
        assetDir = argv[1];
    } else {
        const wchar_t* candidates[] = {L"windows\\assets", L"assets", L"."};
        for (const wchar_t* candidate : candidates) {
            std::wstring probe = std::wstring(candidate) + L"\\conime_core.bin";
            if (GetFileAttributesW(probe.c_str()) != INVALID_FILE_ATTRIBUTES) {
                assetDir = candidate;
                break;
            }
        }
    }
    if (assetDir.empty()) {
        std::printf("Unable to locate conime_core.bin\n");
        return 2;
    }

    {
        Engine engine;
        CHECK(engine.Initialize(assetDir));
        CHECK(engine.IsInitialized());
        engine.SetScriptMode(ScriptMode::Traditional);
        engine.SetFullWidthSymbols(true);
        CHECK(engine.FullWidthSymbols());

        // Idle keys outside the zhuyin/command set pass through.
        CHECK(!engine.CanHandle(Key(VK_F1)));
        CHECK(!engine.CanHandle(Key(VK_TAB, false)));
        CHECK(engine.CanHandle(Key(VK_TAB, true)));
        CHECK(!engine.CanHandle(Key(VK_SPACE, false)));
        CHECK(!engine.CanHandle(Key(VK_RETURN, false)));
        CHECK(!engine.CanHandle(Key(VK_BACK, false)));
        CHECK(!engine.CanHandle(Key(VK_ESCAPE, false)));
        CHECK(!engine.CanHandle(Key('1', false, true, false)));
        CHECK(!engine.CanHandle(Key('1', false, false, true)));
        CHECK(!engine.CanHandle(Key('1', true, true, false)));
        CHECK(engine.CanHandle(Key('Q')));
        CHECK(engine.CanHandle(Key(VK_OEM_MINUS, false)));
        CHECK(!engine.CanHandle(Key(VK_OEM_MINUS, true)));
        CHECK(!engine.CanHandle(Key(VK_OEM_PLUS, false)));
        CHECK(engine.CanHandle(Key(VK_OEM_5, false)));
        // Shift punctuation is always a command.
        CHECK(engine.CanHandle(Key(VK_OEM_COMMA, true)));
        CHECK(engine.CanHandle(Key(VK_OEM_PERIOD, true)));
        CHECK(engine.CanHandle(Key(VK_OEM_2, true)));

        // ---------------------------------------------------------- basic compose
        {
            EngineOutcome out = Press(engine, '1');
            CHECK(out.eaten);
            CHECK(engine.Buffer() == std::wstring(kㄅ));
            CHECK(out.newBuffer == engine.Buffer());
            CHECK(engine.IsComposing());

            WindowState state = engine.GetWindowState();
            CHECK(state.visible);
            CHECK(!state.symbols);
            CHECK(state.items != nullptr);
            CHECK(state.items->size() > 128);
            CHECK(state.page == 0);
            CHECK(state.pageStart == 0);
            CHECK(state.pageCount == static_cast<int>((state.items->size() + 63) / 64));
            CHECK(state.itemCount == 64);
            CHECK(state.selected == 0);
            CHECK(state.title == engine.Buffer());

            const std::wstring first = (*state.items)[0];
            out = Press(engine, VK_SPACE);
            CHECK(out.eaten);
            CHECK(out.commitText == first);
            CHECK(out.newBuffer.empty());
            CHECK(!engine.IsComposing());
            CHECK(!engine.GetWindowState().visible);

            // Space at idle is not ours.
            out = Press(engine, VK_SPACE);
            CHECK(!out.eaten);
        }

        // ---------------------------------------------------------- Tab and arrows
        {
            Press(engine, '1');
            WindowState state = engine.GetWindowState();
            CHECK(state.items->size() > 16);
            const std::wstring chosen = (*state.items)[2];

            Press(engine, VK_TAB);
            state = engine.GetWindowState();
            CHECK(state.selected == 1);
            Press(engine, VK_TAB);
            state = engine.GetWindowState();
            CHECK(state.selected == 2);
            Press(engine, VK_RIGHT);
            CHECK(engine.GetWindowState().selected == 3);
            Press(engine, VK_DOWN);
            CHECK(engine.GetWindowState().selected == 11);
            Press(engine, VK_LEFT);
            CHECK(engine.GetWindowState().selected == 10);
            Press(engine, VK_UP);
            CHECK(engine.GetWindowState().selected == 2);

            EngineOutcome out = Press(engine, VK_SPACE);
            CHECK(out.eaten);
            CHECK(out.commitText == chosen);
            CHECK(!engine.IsComposing());
        }

        // ---------------------------------------------------------- paging 64/page
        {
            Press(engine, '1');
            WindowState state = engine.GetWindowState();
            CHECK(state.pageCount > 1);
            const std::wstring secondPageFirst = (*state.items)[64];

            Press(engine, VK_OEM_PLUS);
            state = engine.GetWindowState();
            CHECK(state.page == 1);
            CHECK(state.pageStart == 64);
            CHECK(state.selected == 0);

            EngineOutcome out = Press(engine, VK_OEM_MINUS);
            CHECK(out.eaten);
            state = engine.GetWindowState();
            CHECK(state.page == 0);
            CHECK(state.selected == 0);

            Press(engine, VK_NEXT);
            state = engine.GetWindowState();
            CHECK(state.page == 1);
            Press(engine, VK_PRIOR);
            CHECK(engine.GetWindowState().page == 0);
            Press(engine, VK_OEM_MINUS);  // first page: stays
            CHECK(engine.GetWindowState().page == 0);

            Press(engine, VK_OEM_PLUS);
            state = engine.GetWindowState();
            CHECK((*state.items)[state.pageStart + state.selected] == secondPageFirst);
            out = Press(engine, VK_SPACE);
            CHECK(out.commitText == secondPageFirst);
        }

        // ---------------------------------------------------------- Tab wraps
        {
            Press(engine, '1');
            WindowState state = engine.GetWindowState();
            CHECK(state.page == 0 && state.itemCount == 64 && state.selected == 0);
            for (int i = 0; i < 63; ++i) Press(engine, VK_TAB);
            CHECK(engine.GetWindowState().selected == 63);
            Press(engine, VK_TAB);
            CHECK(engine.GetWindowState().selected == 0);
            Press(engine, VK_TAB);
            CHECK(engine.GetWindowState().selected == 1);
            Press(engine, VK_ESCAPE);
        }

        // ---------------------------------------------------------- tones and auto-commit
        {
            Type(engine, {'1', 'U', '3'});
            CHECK(engine.Buffer() == std::wstring(kㄅ) + kㄧ + kTone3);
            EngineOutcome out = Press(engine, '4');
            CHECK(engine.Buffer() == std::wstring(kㄅ) + kㄧ + kTone4);
            CHECK(out.replacedKey == '3');
            CHECK(!out.replacedKeyStillUsed);
            WindowState state = engine.GetWindowState();
            CHECK(state.visible && state.items != nullptr && !state.items->empty());
            const std::wstring expected = (*state.items)[0];

            out = Press(engine, '1');
            CHECK(out.eaten);
            CHECK(out.commitText == expected);
            CHECK(out.newBuffer == std::wstring(kㄅ));
            CHECK(engine.Buffer() == std::wstring(kㄅ));

            // A second initial starts a new syllable and commits the first.
            out = Press(engine, 'Q');
            CHECK(out.eaten);
            CHECK(!out.commitText.empty());
            CHECK(out.newBuffer == std::wstring(kㄆ));
            CHECK(engine.Buffer() == std::wstring(kㄆ));
            Press(engine, VK_ESCAPE);
            CHECK(!engine.IsComposing());

            // Tone alone at idle is swallowed and does not start a buffer.
            out = Press(engine, '6');
            CHECK(out.eaten);
            CHECK(!engine.IsComposing());
        }

        // ---------------------------------------------------------- invalid continuation
        {
            Press(engine, '8');  // ㄚ
            CHECK(engine.Buffer() == std::wstring(kㄚ));
            WindowState state = engine.GetWindowState();
            const std::wstring first = (*state.items)[0];
            EngineOutcome out = Press(engine, 'I');  // ㄛ; ㄚㄛ is not a syllable
            CHECK(out.eaten);
            CHECK(out.commitText == first);
            CHECK(out.newBuffer == std::wstring(kㄛ));
        }
        Press(engine, VK_ESCAPE);

        // ---------------------------------------------------------- backspace and escape
        {
            Type(engine, {'1', 'U'});
            CHECK(engine.Buffer() == std::wstring(kㄅ) + kㄧ);
            EngineOutcome out = Press(engine, VK_BACK);
            CHECK(out.eaten);
            CHECK(out.removedKey == 'U');
            CHECK(engine.Buffer() == std::wstring(kㄅ));
            CHECK(engine.GetWindowState().visible);
            out = Press(engine, VK_BACK);
            CHECK(out.eaten);
            CHECK(out.removedKey == '1');
            CHECK(!engine.IsComposing());
            CHECK(!engine.GetWindowState().visible);
            out = Press(engine, VK_BACK);
            CHECK(!out.eaten);

            // Replacing a tone supersedes its key; Backspace drops the new one.
            Type(engine, {'1', 'U', '3'});
            out = Press(engine, '4');
            CHECK(out.replacedKey == '3' && !out.replacedKeyStillUsed);
            out = Press(engine, VK_BACK);
            CHECK(out.eaten && out.removedKey == '4');
            CHECK(engine.Buffer() == std::wstring(kㄅ) + kㄧ);
            Press(engine, VK_ESCAPE);

            Press(engine, '1');
            out = Press(engine, VK_ESCAPE);
            CHECK(out.eaten);
            CHECK(out.commitText.empty());
            CHECK(!engine.IsComposing());
            out = Press(engine, VK_ESCAPE);
            CHECK(!out.eaten);
        }

        // ---------------------------------------------------------- Shift+digit coordinate badge selection
        {
            CHECK(BadgeColumnForIndex(0) == 1 && BadgeRowForIndex(0) == 1);
            CHECK(BadgeColumnForIndex(LocalIndexForBadge(1, 6)) == 1);
            CHECK(BadgeRowForIndex(LocalIndexForBadge(1, 6)) == 6);
            CHECK(LocalIndexForBadge(2, 3) == 17);

            Press(engine, '1');
            WindowState state = engine.GetWindowState();
            CHECK(state.visible && !state.symbols && state.itemCount == 64);
            // Badge "16" = longitude 1 (column 1), latitude 6 (row 6).
            const std::wstring item16 =
                (*state.items)[state.pageStart + LocalIndexForBadge(1, 6)];
            EngineOutcome out = engine.HandleKey(Key('1', true));
            CHECK(out.eaten);
            CHECK(out.badgeInput);
            CHECK(out.commitText.empty());
            CHECK(engine.HasPendingBadge());
            out = engine.HandleKey(Key('6', true));
            CHECK(out.eaten);
            CHECK(out.badgeInput);
            CHECK(out.badgeCommit);
            CHECK(out.badgeColumn == 1 && out.badgeRow == 6);
            CHECK(out.commitText == item16);
            CHECK(!engine.IsComposing());
            CHECK(!engine.HasPendingBadge());

            // Badge "23" = longitude 2 (column 2), latitude 3 (row 3).
            Press(engine, '1');
            state = engine.GetWindowState();
            const std::wstring item23 =
                (*state.items)[state.pageStart + LocalIndexForBadge(2, 3)];
            out = Press(engine, '2', true);
            CHECK(out.eaten && out.badgeInput && out.commitText.empty());
            CHECK(engine.HasPendingBadge());
            out = Press(engine, '3', true);
            CHECK(out.eaten && out.badgeInput && out.commitText == item23);
            CHECK(!engine.IsComposing());
            CHECK(!engine.HasPendingBadge());

            // Only digits 1-8 are valid on either axis.
            Press(engine, '1');
            out = Press(engine, '0', true);
            CHECK(out.eaten && out.badgeInput && out.commitText.empty());
            CHECK(!engine.HasPendingBadge() && engine.IsComposing());
            out = Press(engine, '9', true);
            CHECK(out.eaten && out.badgeInput && out.commitText.empty());
            CHECK(!engine.HasPendingBadge() && engine.IsComposing());
            Press(engine, VK_ESCAPE);

            // Invalid second digit cancels the pending longitude.
            Press(engine, '1');
            out = Press(engine, '1', true);
            CHECK(out.commitText.empty() && engine.HasPendingBadge());
            out = Press(engine, '0', true);
            CHECK(out.eaten && out.badgeInput && out.commitText.empty());
            CHECK(!engine.HasPendingBadge() && engine.IsComposing());
            out = Press(engine, '9', true);
            CHECK(out.eaten && out.badgeInput && out.commitText.empty());
            CHECK(!engine.HasPendingBadge() && engine.IsComposing());
            Press(engine, VK_ESCAPE);

            // Releasing Shift after only the first longitude digit selects
            // row 1 of that column: Shift+7 release commits badge 71.
            Press(engine, '1');
            state = engine.GetWindowState();
            const std::wstring item71 =
                (*state.items)[state.pageStart + LocalIndexForBadge(7, 1)];
            out = Press(engine, '7', true);
            CHECK(out.eaten && out.badgeInput && out.commitText.empty());
            CHECK(engine.HasPendingBadge());
            CHECK(engine.PendingBadgeColumn() == 7);
            CHECK(engine.PendingBadgeVk() == '7');
            out = engine.CommitPendingBadge();
            CHECK(out.eaten && out.badgeInput && out.badgeCommit);
            CHECK(out.badgeColumn == 7 && out.badgeRow == 1);
            CHECK(out.commitText == item71);
            CHECK(!engine.HasPendingBadge() && !engine.IsComposing());

            // The single-digit release path also works for the symbol palette.
            Press(engine, VK_TAB, true);
            state = engine.GetWindowState();
            const std::wstring symbol21 = (*state.items)[LocalIndexForBadge(2, 1)];
            out = Press(engine, '2', true);
            CHECK(out.commitText.empty() && engine.HasPendingBadge());
            out = engine.CommitPendingBadge();
            CHECK(out.eaten && out.badgeCommit && out.badgeColumn == 2 && out.badgeRow == 1);
            CHECK(out.commitText == symbol21 && !engine.IsSymbolsOpen());

            // Cancelling (for example on focus loss) discards a half-typed badge.
            Press(engine, '1');
            out = Press(engine, '1', true);
            CHECK(out.commitText.empty() && engine.HasPendingBadge());
            engine.CancelPendingBadge();
            CHECK(!engine.HasPendingBadge() && engine.IsComposing());
            Press(engine, VK_ESCAPE);

            // The symbol palette shares the same longitude/latitude badges.
            Press(engine, VK_ESCAPE);
            Press(engine, VK_TAB, true);
            state = engine.GetWindowState();
            CHECK(engine.IsSymbolsOpen() && state.symbols);
            const std::wstring symbol16 = (*state.items)[LocalIndexForBadge(1, 6)];
            out = Press(engine, '1', true);
            CHECK(out.commitText.empty() && engine.HasPendingBadge());
            out = Press(engine, '6', true);
            CHECK(out.eaten && out.commitText == symbol16);
            CHECK(!engine.IsSymbolsOpen());

            // Empty cells on the last page have no target but valid coordinate
            // digits are still swallowed and leave the palette open.
            Press(engine, VK_TAB, true);
            for (int i = 0; i < 7; ++i) Press(engine, VK_OEM_PLUS);
            state = engine.GetWindowState();
            CHECK(state.page == 7 && state.itemCount == 29);
            out = Press(engine, '1', true);
            CHECK(out.commitText.empty() && engine.HasPendingBadge());
            out = Press(engine, '6', true);
            CHECK(out.eaten && out.badgeInput && out.commitText.empty());
            CHECK(!engine.HasPendingBadge() && engine.IsSymbolsOpen());
            Press(engine, VK_ESCAPE);
        }

        // ---------------------------------------------------------- long-press symbols
        {
            CHECK(engine.CanLongPress(VK_OEM_COMMA));
            CHECK(engine.CanLongPress('Q'));
            CHECK(!engine.CanLongPress(VK_SPACE));
            CHECK(!engine.CanLongPress(VK_BACK));

            // The comma key offers ㄝ, '，' and '＜' in full-width mode (default).
            CHECK(engine.BeginLongPress(VK_OEM_COMMA));
            CHECK(engine.IsLongPressOpen());
            WindowState state = engine.GetWindowState();
            CHECK(state.visible && state.symbols && state.itemCount == 3);
            CHECK(state.selected == 0);
            CHECK(state.items != nullptr && state.items->size() == 3);
            CHECK((*state.items)[0] == std::wstring(L"\u311D"));
            CHECK((*state.items)[1] == std::wstring(L"\uFF0C"));
            CHECK((*state.items)[2] == std::wstring(L"\uFF1C"));
            CHECK(!engine.IsComposing());

            // Selection cycles through all symbols in order and wraps around.
            CHECK(engine.CycleLongPress());
            CHECK(engine.GetWindowState().selected == 1);
            CHECK(engine.CycleLongPress());
            CHECK(engine.GetWindowState().selected == 2);
            CHECK(engine.CycleLongPress());
            CHECK(engine.GetWindowState().selected == 0);

            // Releasing commits the currently selected symbol.
            EngineOutcome out = engine.FinishLongPress();
            CHECK(out.eaten);
            CHECK(out.commitText == std::wstring(L"\u311D"));
            CHECK(out.newBuffer.empty());
            CHECK(!engine.IsLongPressOpen());
            CHECK(!engine.GetWindowState().visible);

            CHECK(engine.BeginLongPress(VK_OEM_COMMA));
            CHECK(engine.CycleLongPress());
            out = engine.FinishLongPress();
            CHECK(out.eaten && out.commitText == std::wstring(L"\uFF0C"));

            CHECK(engine.BeginLongPress(VK_OEM_COMMA));
            CHECK(engine.CycleLongPress());
            CHECK(engine.CycleLongPress());
            out = engine.FinishLongPress();
            CHECK(out.eaten && out.commitText == std::wstring(L"\uFF1C"));

            // Letter keys list bopomofo, lowercase and uppercase: Q -> ㄆ q Q.
            CHECK(engine.BeginLongPress('Q'));
            state = engine.GetWindowState();
            CHECK(state.itemCount == 3);
            CHECK((*state.items)[0] == std::wstring(L"\u3106"));
            CHECK((*state.items)[1] == std::wstring(L"q"));
            CHECK((*state.items)[2] == std::wstring(L"Q"));
            engine.CancelLongPress();

            // Other punctuation keys also convert to full-width forms while
            // ASCII letters and digits keep their half-width forms.
            CHECK(engine.BeginLongPress('1'));
            state = engine.GetWindowState();
            CHECK(state.itemCount == 3);
            CHECK((*state.items)[0] == std::wstring(L"\u3105"));
            CHECK((*state.items)[1] == std::wstring(L"1"));
            CHECK((*state.items)[2] == std::wstring(L"\uFF01"));
            engine.CancelLongPress();
            CHECK(engine.BeginLongPress(VK_OEM_2));
            state = engine.GetWindowState();
            CHECK(state.items != nullptr && state.itemCount == 3);
            CHECK((*state.items)[1] == std::wstring(L"\uFF0F"));
            CHECK((*state.items)[2] == std::wstring(L"\uFF1F"));
            engine.CancelLongPress();
            CHECK(engine.BeginLongPress(VK_OEM_1));
            state = engine.GetWindowState();
            CHECK(state.items != nullptr && state.itemCount == 3);
            CHECK((*state.items)[1] == std::wstring(L"\uFF1B"));
            CHECK((*state.items)[2] == std::wstring(L"\uFF1A"));
            engine.CancelLongPress();
            CHECK(engine.BeginLongPress(VK_OEM_MINUS));
            state = engine.GetWindowState();
            CHECK(state.items != nullptr && state.itemCount == 3);
            CHECK((*state.items)[1] == std::wstring(L"\uFF0D"));
            CHECK((*state.items)[2] == std::wstring(L"\uFF3F"));
            engine.CancelLongPress();
            CHECK(engine.BeginLongPress(VK_OEM_5));
            state = engine.GetWindowState();
            CHECK(state.items != nullptr && state.itemCount == 3);
            CHECK((*state.items)[1] == std::wstring(L"\uFF3C"));
            CHECK((*state.items)[2] == std::wstring(L"\uFF5C"));
            engine.CancelLongPress();

            // Releasing while composing finalizes the preferred candidate and
            // appends the chosen symbol, matching Shift-punctuation ordering.
            Press(engine, '1');
            Press(engine, 'U');
            state = engine.GetWindowState();
            const std::wstring preferred = (*state.items)[0];
            CHECK(engine.BeginLongPress(VK_OEM_COMMA));
            CHECK(engine.CycleLongPress());
            out = engine.FinishLongPress();
            CHECK(out.eaten);
            CHECK(out.commitText == preferred + std::wstring(L"\uFF0C"));
            CHECK(out.newBuffer.empty());
            CHECK(!engine.IsComposing());

            // Cancelling closes the chooser without committing or clearing.
            Press(engine, '1');
            CHECK(engine.BeginLongPress(VK_OEM_COMMA));
            engine.CancelLongPress();
            CHECK(!engine.IsLongPressOpen());
            CHECK(engine.IsComposing());
            Press(engine, VK_ESCAPE);
        }

        // ---------------------------------------------------------- symbols palette
        {
            EngineOutcome out = Press(engine, VK_TAB, true);
            CHECK(out.eaten);
            CHECK(engine.IsSymbolsOpen());
            WindowState state = engine.GetWindowState();
            CHECK(state.visible);
            CHECK(state.symbols);
            CHECK(state.title == std::wstring(L"\u7B26\u865F"));
            CHECK(state.page == 0);
            CHECK(state.pageCount == 8);
            CHECK(state.pageStart == 0);
            CHECK(state.itemCount == 64);
            CHECK(state.selected == 0);
            CHECK(state.items != nullptr);
            CHECK(state.items->size() == 477);
            CHECK((*state.items)[0] == std::wstring(L"1"));

            // Every non-modifier key is swallowed while the palette is open.
            out = Press(engine, '1');
            CHECK(out.eaten);
            CHECK(out.commitText.empty());
            CHECK(!engine.IsComposing());

            Press(engine, VK_TAB);
            CHECK(engine.GetWindowState().selected == 1);
            Press(engine, VK_TAB);
            CHECK(engine.GetWindowState().selected == 2);
            Press(engine, VK_RIGHT);
            CHECK(engine.GetWindowState().selected == 3);
            Press(engine, VK_DOWN);
            CHECK(engine.GetWindowState().selected == 11);
            Press(engine, VK_UP);
            CHECK(engine.GetWindowState().selected == 3);
            Press(engine, VK_LEFT);
            CHECK(engine.GetWindowState().selected == 2);

            out = Press(engine, VK_OEM_PLUS);
            CHECK(out.eaten);
            state = engine.GetWindowState();
            CHECK(state.page == 1);
            CHECK(state.pageStart == 64);
            CHECK(state.selected == 0);
            const std::wstring symbol = (*state.items)[64];

            out = Press(engine, VK_SPACE);
            CHECK(out.eaten);
            CHECK(out.commitText == symbol);
            CHECK(out.newBuffer.empty());
            CHECK(!engine.IsSymbolsOpen());
            CHECK(!engine.GetWindowState().visible);

            // Last page holds 477 - 7*64 = 29 items and clamps there.
            Press(engine, VK_TAB, true);
            for (int i = 0; i < 12; ++i) Press(engine, VK_OEM_PLUS);
            state = engine.GetWindowState();
            CHECK(state.page == 7);
            CHECK(state.pageCount == 8);
            CHECK(state.pageStart == 448);
            CHECK(state.itemCount == 29);
            const std::wstring last = (*state.items)[448 + 28];
            Press(engine, VK_END);  // ignored
            Press(engine, VK_DOWN);
            Press(engine, VK_DOWN);
            Press(engine, VK_DOWN);
            Press(engine, VK_DOWN);
            out = Press(engine, VK_RETURN);
            CHECK(out.eaten);
            CHECK(out.commitText == last);
            CHECK(!engine.IsSymbolsOpen());

            // Escape and Backspace close the palette without output.
            Press(engine, VK_TAB, true);
            Press(engine, VK_LEFT);
            out = Press(engine, VK_ESCAPE);
            CHECK(out.eaten);
            CHECK(out.commitText.empty());
            CHECK(!engine.IsSymbolsOpen());
            Press(engine, VK_TAB, true);
            out = Press(engine, VK_BACK);
            CHECK(out.eaten);
            CHECK(!engine.IsSymbolsOpen());

            // Shift+Tab toggles the palette closed while it is open.
            Press(engine, VK_TAB, true);
            out = Press(engine, VK_TAB, true);
            CHECK(out.eaten);
            CHECK(!engine.IsSymbolsOpen());
            CHECK(!engine.IsComposing());

            // Shift+Tab while composing cycles candidate selection backwards.
            Press(engine, '1');
            state = engine.GetWindowState();
            CHECK(state.selected == 0 && state.itemCount == 64);
            out = Press(engine, VK_TAB, true);
            CHECK(out.eaten);
            CHECK(out.commitText.empty());
            CHECK(engine.IsComposing());
            CHECK(!engine.IsSymbolsOpen());
            CHECK(engine.GetWindowState().selected == 63);
            out = Press(engine, VK_TAB, true);
            CHECK(out.eaten);
            CHECK(engine.GetWindowState().selected == 62);
            Press(engine, VK_TAB);
            CHECK(engine.GetWindowState().selected == 63);
            Press(engine, VK_ESCAPE);
            // From idle Shift+Tab still opens the palette.
            out = Press(engine, VK_TAB, true);
            CHECK(out.eaten);
            CHECK(engine.IsSymbolsOpen());
            out = Press(engine, VK_TAB, true);
            CHECK(out.eaten);
            CHECK(!engine.IsSymbolsOpen());
        }

        // ---------------------------------------------------------- direct click commit
        {
            Press(engine, '1');
            WindowState state = engine.GetWindowState();
            CHECK(state.visible && !state.symbols && state.itemCount > 2);
            const std::wstring chosen = (*state.items)[2];
            EngineOutcome out = engine.CommitAt(2);
            CHECK(out.eaten);
            CHECK(out.commitText == chosen);
            CHECK(out.newBuffer.empty());
            CHECK(!engine.IsComposing());
            CHECK(!engine.GetWindowState().visible);

            // Invalid cells are ignored and keep the composition alive.
            Press(engine, '1');
            out = engine.CommitAt(64);
            CHECK(!out.eaten);
            CHECK(engine.IsComposing());
            out = engine.CommitAt(-1);
            CHECK(!out.eaten);
            CHECK(engine.IsComposing());
            Press(engine, VK_ESCAPE);

            // Clicking on a later page uses the page offset.
            Press(engine, '1');
            Press(engine, VK_OEM_PLUS);
            state = engine.GetWindowState();
            CHECK(state.page == 1 && state.itemCount > 3);
            const std::wstring secondPageChosen = (*state.items)[state.pageStart + 3];
            out = engine.CommitAt(3);
            CHECK(out.eaten);
            CHECK(out.commitText == secondPageChosen);
            CHECK(!engine.IsComposing());

            // Clicking a symbol in the palette commits it and closes the palette.
            Press(engine, VK_TAB, true);
            state = engine.GetWindowState();
            CHECK(engine.IsSymbolsOpen());
            const std::wstring symbol = (*state.items)[state.pageStart + 5];
            out = engine.CommitAt(5);
            CHECK(out.eaten);
            CHECK(out.commitText == symbol);
            CHECK(!engine.IsSymbolsOpen());
            CHECK(!engine.GetWindowState().visible);
        }

        // ---------------------------------------------------------- Shift punctuation
        {
            // Default setting is full-width symbols.
            EngineOutcome out = Press(engine, VK_OEM_COMMA, true);
            CHECK(out.eaten);
            CHECK(out.commitText == std::wstring(L"\uFF0C"));
            out = Press(engine, VK_OEM_PERIOD, true);
            CHECK(out.eaten);
            CHECK(out.commitText == std::wstring(L"\u3002"));
            out = Press(engine, VK_OEM_2, true);
            CHECK(out.eaten);
            CHECK(out.commitText == std::wstring(L"\uFF1F"));

            Press(engine, '1');
            WindowState state = engine.GetWindowState();
            const std::wstring expected = (*state.items)[0];
            out = Press(engine, VK_OEM_COMMA, true);
            CHECK(out.eaten);
            CHECK(out.commitText == expected + std::wstring(L"\uFF0C"));
            CHECK(out.newBuffer.empty());
            CHECK(!engine.IsComposing());

            // Half-width mode restores literal ASCII punctuation and symbols.
            engine.SetFullWidthSymbols(false);
            CHECK(!engine.FullWidthSymbols());
            out = Press(engine, VK_OEM_COMMA, true);
            CHECK(out.eaten && out.commitText == std::wstring(L","));
            out = Press(engine, VK_OEM_PERIOD, true);
            CHECK(out.eaten && out.commitText == std::wstring(L"."));
            out = Press(engine, VK_OEM_2, true);
            CHECK(out.eaten && out.commitText == std::wstring(L"?"));
            CHECK(engine.BeginLongPress(VK_OEM_COMMA));
            state = engine.GetWindowState();
            CHECK(state.items != nullptr && state.itemCount == 3);
            CHECK((*state.items)[1] == std::wstring(L","));
            CHECK((*state.items)[2] == std::wstring(L"<"));
            CHECK(engine.CycleLongPress());
            out = engine.FinishLongPress();
            CHECK(out.eaten && out.commitText == std::wstring(L","));
            engine.SetFullWidthSymbols(true);
            CHECK(engine.FullWidthSymbols());
        }

        // ---------------------------------------------------------- minus/equals and ㄦ
        {
            EngineOutcome out = Press(engine, VK_OEM_MINUS);
            CHECK(out.eaten);
            CHECK(engine.Buffer() == std::wstring(kㄦ));
            const WindowState state = engine.GetWindowState();
            CHECK(state.visible && state.items != nullptr && !state.items->empty());
            out = Press(engine, VK_SPACE);
            CHECK(!out.commitText.empty());
            CHECK(!engine.IsComposing());

            out = Press(engine, VK_OEM_MINUS, true);  // underscore passes through
            CHECK(!out.eaten);
            CHECK(!engine.IsComposing());
            out = Press(engine, VK_OEM_PLUS);  // '+' passes through at idle
            CHECK(!out.eaten);
            out = Press(engine, VK_OEM_PLUS, true);
            CHECK(!out.eaten);

            Press(engine, '1');
            out = Press(engine, VK_OEM_MINUS);
            CHECK(out.eaten);
            CHECK(engine.Buffer() == std::wstring(kㄅ));

            // Backslash is a second physical ㄦ key; it starts ㄦ when composing.
            out = Press(engine, VK_OEM_5);
            CHECK(out.eaten);
            CHECK(out.newBuffer == std::wstring(kㄦ));
            CHECK(engine.Buffer() == std::wstring(kㄦ));
            Press(engine, VK_ESCAPE);
        }

        // ---------------------------------------------------------- plain punctuation stays zhuyin
        {
            EngineOutcome out = Press(engine, VK_OEM_COMMA);  // ㄝ
            CHECK(out.eaten);
            CHECK(engine.Buffer() == std::wstring(kㄝ));
            Press(engine, VK_ESCAPE);
            out = Press(engine, VK_OEM_PERIOD);  // ㄡ
            CHECK(out.eaten);
            CHECK(engine.Buffer() == std::wstring(L"\u3121"));
            Press(engine, VK_ESCAPE);
            out = Press(engine, VK_OEM_2);  // ㄥ
            CHECK(out.eaten);
            CHECK(engine.Buffer() == std::wstring(L"\u3125"));
            Press(engine, VK_ESCAPE);
        }

        // ---------------------------------------------------------- script modes
        {
            Engine traditional;
            CHECK(traditional.Initialize(assetDir));
            traditional.SetScriptMode(ScriptMode::Traditional);
            Type(traditional, {'V', 'M', VK_OEM_COMMA, '6'});  // ㄒㄩㄝˊ
            WindowState state = traditional.GetWindowState();
            CHECK(state.items != nullptr && !state.items->empty());
            const std::wstring tradDisplay = (*state.items)[0];
            const EngineOutcome out = Press(traditional, VK_SPACE);
            CHECK(out.commitText == tradDisplay);

            Engine simplified;
            CHECK(simplified.Initialize(assetDir));
            simplified.SetScriptMode(ScriptMode::Simplified);
            Type(simplified, {'V', 'M', VK_OEM_COMMA, '6'});
            state = simplified.GetWindowState();
            CHECK(state.items != nullptr && !state.items->empty());
            const std::wstring simpDisplay = (*state.items)[0];
            CHECK(simpDisplay != tradDisplay);
            const EngineOutcome simpOut = Press(simplified, VK_SPACE);
            CHECK(simpOut.commitText == simpDisplay);

            // Traditional display, Simplified output.
            Engine t2s;
            CHECK(t2s.Initialize(assetDir));
            t2s.SetScriptMode(ScriptMode::TraditionalToSimplified);
            Type(t2s, {'V', 'M', VK_OEM_COMMA, '6'});
            state = t2s.GetWindowState();
            CHECK(state.items != nullptr && (*state.items)[0] == tradDisplay);
            const EngineOutcome t2sOut = Press(t2s, VK_SPACE);
            CHECK(t2sOut.commitText == simpDisplay);

            // Simplified display, Traditional output.
            Engine s2t;
            CHECK(s2t.Initialize(assetDir));
            s2t.SetScriptMode(ScriptMode::SimplifiedToTraditional);
            Type(s2t, {'V', 'M', VK_OEM_COMMA, '6'});
            state = s2t.GetWindowState();
            CHECK(state.items != nullptr && (*state.items)[0] == simpDisplay);
            const EngineOutcome s2tOut = Press(s2t, VK_SPACE);
            CHECK(s2tOut.commitText == tradDisplay);
        }

        // ---------------------------------------------------------- simplified-only glyph "务"
        {
            auto findCandidate = [](const WindowState& state, const std::wstring& target) -> int {
                if (state.items == nullptr) return -1;
                for (size_t i = 0; i < state.items->size(); ++i) {
                    if ((*state.items)[i] == target) return static_cast<int>(i);
                }
                return -1;
            };
            auto selectCandidate = [&](Engine& engine, const std::wstring& target) -> bool {
                const WindowState state = engine.GetWindowState();
                const int index = findCandidate(state, target);
                if (index < 0 || index >= kPageSize) return false;
                if (index > 0) {
                    Press(engine, VK_TAB);
                    for (int i = 1; i < index; ++i) Press(engine, VK_RIGHT);
                }
                const WindowState selected = engine.GetWindowState();
                return selected.selected == index && selected.items != nullptr &&
                       (*selected.items)[static_cast<size_t>(selected.pageStart + index)] == target;
            };

            Engine sc;
            CHECK(sc.Initialize(assetDir));
            sc.SetScriptMode(ScriptMode::Simplified);
            Type(sc, {'J', '4'});  // ㄨˋ
            WindowState state = sc.GetWindowState();
            CHECK(state.items != nullptr);
            CHECK(findCandidate(state, L"务") >= 0);
            CHECK(selectCandidate(sc, L"务"));
            const EngineOutcome scOut = Press(sc, VK_SPACE);
            CHECK(scOut.commitText == L"务");

            Engine tc;
            CHECK(tc.Initialize(assetDir));
            tc.SetScriptMode(ScriptMode::Traditional);
            Type(tc, {'J', '4'});
            state = tc.GetWindowState();
            CHECK(state.items != nullptr);
            CHECK(findCandidate(state, L"务") < 0);
            CHECK(findCandidate(state, L"務") >= 0);

            Engine t2s;
            CHECK(t2s.Initialize(assetDir));
            t2s.SetScriptMode(ScriptMode::TraditionalToSimplified);
            Type(t2s, {'J', '4'});
            state = t2s.GetWindowState();
            CHECK(state.items != nullptr);
            CHECK(findCandidate(state, L"务") < 0);
            CHECK(findCandidate(state, L"務") >= 0);
            CHECK(selectCandidate(t2s, L"務"));
            const EngineOutcome t2sOut = Press(t2s, VK_SPACE);
            CHECK(t2sOut.commitText == L"务");
        }

        // ---------------------------------------------------------- learning round trip
        {
            const std::wstring learnedFile = appDataRoot + L"\\Conime\\zhuyin_learned.txt";
            DeleteFileW(learnedFile.c_str());
            std::wstring chosen;
            {
                Engine learn;
                CHECK(learn.Initialize(assetDir));
                learn.SetScriptMode(ScriptMode::Traditional);
                Press(learn, '1');
                WindowState state = learn.GetWindowState();
                CHECK(state.items != nullptr && state.items->size() > 4);
                chosen = (*state.items)[3];
                Press(learn, VK_TAB);
                Press(learn, VK_TAB);
                Press(learn, VK_TAB);
                CHECK(learn.GetWindowState().selected == 3);
                const EngineOutcome out = Press(learn, VK_SPACE);
                CHECK(out.commitText == chosen);
            }
            {
                Engine reloaded;
                CHECK(reloaded.Initialize(assetDir));
                reloaded.SetScriptMode(ScriptMode::Traditional);
                Press(reloaded, '1');
                const WindowState state = reloaded.GetWindowState();
                CHECK(state.items != nullptr && !state.items->empty());
                CHECK((*state.items)[0] == chosen);
            }
            CHECK(GetFileAttributesW(learnedFile.c_str()) != INVALID_FILE_ATTRIBUTES);
        }

        // ---------------------------------------------------------- frequent candidates first
        {
            const std::wstring learnedFile = appDataRoot + L"\\Conime\\zhuyin_learned.txt";
            DeleteFileW(learnedFile.c_str());
            auto selectByText = [](Engine& target, const std::wstring& text) -> bool {
                const WindowState state = target.GetWindowState();
                if (state.items == nullptr) return false;
                int index = -1;
                for (size_t i = 0; i < state.items->size(); ++i) {
                    if ((*state.items)[i] == text) {
                        index = static_cast<int>(i);
                        break;
                    }
                }
                if (index < 0 || index >= kPageSize) return false;
                if (index > 0) {
                    Press(target, VK_TAB);
                    for (int i = 1; i < index; ++i) Press(target, VK_RIGHT);
                }
                const EngineOutcome out = Press(target, VK_SPACE);
                return out.commitText == text;
            };

            std::wstring candidateA;
            std::wstring candidateB;
            {
                Engine learn;
                CHECK(learn.Initialize(assetDir));
                learn.SetScriptMode(ScriptMode::Traditional);
                Press(learn, '2');
                WindowState state = learn.GetWindowState();
                CHECK(state.items != nullptr && state.items->size() > 2);
                candidateA = (*state.items)[0];
                candidateB = (*state.items)[1];

                Press(learn, VK_TAB);
                EngineOutcome out = Press(learn, VK_SPACE);
                CHECK(out.commitText == candidateB);

                Press(learn, '2');
                CHECK(selectByText(learn, candidateA));
                Press(learn, '2');
                CHECK(selectByText(learn, candidateA));
            }
            {
                Engine reloaded;
                CHECK(reloaded.Initialize(assetDir));
                reloaded.SetScriptMode(ScriptMode::Traditional);
                Press(reloaded, '2');
                const WindowState state = reloaded.GetWindowState();
                CHECK(state.items != nullptr && state.items->size() > 2);
                CHECK((*state.items)[0] == candidateA);
                CHECK((*state.items)[1] == candidateB);
            }
            DeleteFileW(learnedFile.c_str());
        }
    }

    DeleteFileW((appDataRoot + L"\\Conime\\zhuyin_learned.txt").c_str());
    RemoveDirectoryW((appDataRoot + L"\\Conime").c_str());
    RemoveDirectoryW(appDataRoot.c_str());

    if (g_failures == 0) {
        std::printf("engine_tests: all checks passed\n");
        return 0;
    }
    std::printf("engine_tests: %d failure(s)\n", g_failures);
    return 1;
}
