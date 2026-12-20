#include <windows.h>
#include <msctf.h>
#include <wrl/client.h>

#include "text_service.h"
#include "settings.h"
#include "tsf_guids.h"

#include <algorithm>
#include <new>
#include <string>
#include <utility>

namespace conime_win {
namespace {

using Microsoft::WRL::ComPtr;

bool FileExists(const std::wstring& path) {
    const DWORD attributes = GetFileAttributesW(path.c_str());
    return attributes != INVALID_FILE_ATTRIBUTES &&
           (attributes & FILE_ATTRIBUTE_DIRECTORY) == 0;
}

std::wstring ModuleDirectory() {
    HMODULE module = nullptr;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                                GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                            reinterpret_cast<LPCWSTR>(&ModuleDirectory), &module)) {
        return {};
    }
    wchar_t buffer[MAX_PATH * 2] = {};
    const DWORD length = GetModuleFileNameW(module, buffer, static_cast<DWORD>(std::size(buffer)));
    if (length == 0 || length >= std::size(buffer)) return {};
    std::wstring path(buffer, length);
    const size_t slash = path.find_last_of(L"\\/");
    if (slash == std::wstring::npos) return path;
    return path.substr(0, slash);
}

constexpr int kLongPressStartTimerId = 2;
constexpr int kLongPressCycleTimerId = 3;
constexpr UINT kLongPressDelayMs = 450;
constexpr UINT kLongPressCycleMs = 500;

bool IsShiftKey(uint32_t vk) {
    return vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT;
}

}  // namespace

// ------------------------------------------------------------------ EditSession

EditSession::EditSession(ComPtr<TextService> service,
                         ComPtr<ITfContext> context,
                         std::wstring commitText,
                         std::wstring buffer,
                         bool hasBuffer)
    : service_(std::move(service)),
      context_(std::move(context)),
      commitText_(std::move(commitText)),
      buffer_(std::move(buffer)),
      hasBuffer_(hasBuffer) {}

STDMETHODIMP EditSession::QueryInterface(REFIID riid, void** ppv) {
    if (ppv == nullptr) return E_POINTER;
    if (riid == IID_IUnknown || riid == IID_ITfEditSession) {
        *ppv = static_cast<ITfEditSession*>(this);
        AddRef();
        return S_OK;
    }
    *ppv = nullptr;
    return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) EditSession::AddRef() {
    return ++refCount_;
}

STDMETHODIMP_(ULONG) EditSession::Release() {
    const ULONG count = --refCount_;
    if (count == 0) delete this;
    return count;
}

STDMETHODIMP EditSession::DoEditSession(TfEditCookie ec) {
    if (service_ != nullptr) {
        service_->ApplyEditSession(ec, context_.Get(), commitText_, buffer_, hasBuffer_);
        service_->UpdateCandidateWindow();
    }
    return S_OK;
}

// ------------------------------------------------------------------ TextService

TextService::TextService() {
    AddRefServerLock();
}

TextService::~TextService() {
    Deactivate();
    ReleaseServerLock();
}

STDMETHODIMP TextService::QueryInterface(REFIID riid, void** ppv) {
    if (ppv == nullptr) return E_POINTER;
    if (riid == IID_IUnknown || IsEqualGUID(riid, kIidConimeImpl)) {
        *ppv = static_cast<IConimeImpl*>(this);
    } else if (riid == IID_ITfCompositionSink) {
        *ppv = static_cast<ITfCompositionSink*>(this);
    } else {
        *ppv = nullptr;
        return E_NOINTERFACE;
    }
    AddRef();
    return S_OK;
}

STDMETHODIMP_(ULONG) TextService::AddRef() {
    return ++refCount_;
}

STDMETHODIMP_(ULONG) TextService::Release() {
    const ULONG count = --refCount_;
    if (count == 0) delete this;
    return count;
}

KeyInput TextService::BuildKeyInput(WPARAM wParam) {
    KeyInput input;
    input.vk = static_cast<uint32_t>(wParam);
    input.shift = (GetKeyState(VK_SHIFT) & 0x8000) != 0;
    input.ctrl = (GetKeyState(VK_CONTROL) & 0x8000) != 0;
    input.alt = (GetKeyState(VK_MENU) & 0x8000) != 0;
    return input;
}

std::wstring TextService::ResolveAssetDirectory() const {
    const std::wstring directory = ModuleDirectory();
    if (!directory.empty()) {
        if (FileExists(directory + L"\\conime_core.bin")) return directory;
        const std::wstring assets = directory + L"\\assets";
        if (FileExists(assets + L"\\conime_core.bin")) return assets;
    }
    if (FileExists(L"conime_core.bin")) return L".";
    return directory;
}

void TextService::RefreshContextFromFocus() {
    if (threadMgr_ == nullptr) {
        context_.Reset();
        return;
    }
    ComPtr<ITfDocumentMgr> document;
    if (FAILED(threadMgr_->GetFocus(document.GetAddressOf())) || document == nullptr) {
        context_.Reset();
        return;
    }
    ComPtr<ITfContext> context;
    if (FAILED(document->GetTop(context.GetAddressOf())) || context == nullptr) {
        context_.Reset();
        return;
    }
    context_ = context;
}

void TextService::SetActiveContext(ITfContext* context) {
    if (context == nullptr || context == context_.Get()) return;
    CancelPendingLongPress();
    badgeHeldVk_ = 0;
    composition_.Reset();
    engine_.Reset();
    context_ = context;
    anchor_ = {};
    hasAnchor_ = false;
    for (bool& key : eatenKeys_) key = false;
}

HRESULT TextService::Activate(ITfThreadMgr* threadMgr, TfClientId clientId) {
    if (active_) Deactivate();
    if (threadMgr == nullptr) return E_INVALIDARG;

    threadMgr_ = threadMgr;
    clientId_ = clientId;

    const std::wstring assets = ResolveAssetDirectory();
    if (!engine_.Initialize(assets)) {
        Deactivate();
        return E_FAIL;
    }
    if (!window_.Create(g_hModule)) {
        // The IME still works without its visual candidate window, but that
        // would be a broken user experience; fail activation so TSF can log it.
        Deactivate();
        return E_FAIL;
    }
    // The virtual keyboard is optional; activation continues without it.
    keyboard_.Create(g_hModule);
    window_.SetSettingsChangedCallback([this]() {
        engine_.ReloadScriptMode();
        engine_.ReloadSymbolWidth();
        UpdateCandidateWindow();
    });
    window_.SetCommitDelayCallback([this]() { CommitPendingEdit(); });
    window_.SetTimerCallback([this](int timerId) { OnLongPressTimer(timerId); });
    window_.SetItemClickedCallback([this](int index) {
        const WindowState before = engine_.GetWindowState();
        const EngineOutcome outcome = engine_.CommitAt(index);
        if (!outcome.eaten) return;
        if (!outcome.commitText.empty()) keyboard_.ResetHighlights();
        if (!outcome.commitText.empty() && before.visible && outcome.newBuffer.empty()) {
            window_.StartCommitAnimation(index, 0, 0, TypingSpeedFactor());
        }
        RequestEdit(outcome.commitText, outcome.newBuffer, !outcome.newBuffer.empty());
        if (window_.IsCommitAnimating()) {
            window_.SetCommitAnimationTarget(hasAnchor_ ? &anchor_ : nullptr);
        }
        UpdateCandidateWindow();
    });
    EnsureTrayRunning();

    active_ = true;
    RefreshContextFromFocus();
    return S_OK;
}

STDMETHODIMP_(BOOL) TextService::IsComposing() {
    return composition_ != nullptr ? TRUE : FALSE;
}

STDMETHODIMP TextService::Deactivate() {
    if (!active_ && threadMgr_ == nullptr) return S_OK;
    active_ = false;
    CommitPendingEdit();

    if (composition_ != nullptr && context_ != nullptr &&
        clientId_ != TF_CLIENTID_NULL) {
        RequestEdit(L"", L"", false);
    }
    CancelPendingLongPress();
    badgeHeldVk_ = 0;
    composition_.Reset();
    engine_.Reset();

    context_.Reset();
    window_.SetSettingsChangedCallback(nullptr);
    window_.SetItemClickedCallback(nullptr);
    window_.SetCommitDelayCallback(nullptr);
    window_.SetTimerCallback(nullptr);
    window_.Hide();
    keyboard_.Hide();
    keyboard_.ResetHighlights();
    window_.SetJoinEdge(WindowJoinEdge::kNone);
    keyboard_.Destroy();
    window_.Destroy();
    engine_.Shutdown();
    threadMgr_.Reset();
    clientId_ = TF_CLIENTID_NULL;
    anchor_ = {};
    hasAnchor_ = false;
    for (bool& key : eatenKeys_) key = false;
    lastTypingKeyMs_ = 0;
    averageKeyIntervalMs_ = 300.0;
    return S_OK;
}

// ------------------------------------------------------------------ key sink

STDMETHODIMP TextService::OnSetFocus(BOOL foreground) {
    if (!foreground) {
        CommitPendingEdit();
        CancelPendingLongPress();
        badgeHeldVk_ = 0;
        engine_.CancelPendingBadge();
        window_.Hide();
        keyboard_.Hide();
        keyboard_.ResetHighlights();
    } else {
        engine_.ReloadScriptMode();
        engine_.ReloadSymbolWidth();
        UpdateCandidateWindow();
    }
    return S_OK;
}

STDMETHODIMP TextService::OnTestKeyDown(ITfContext* /*context*/, WPARAM wParam,
                                        LPARAM /*lParam*/, BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    *eaten = FALSE;
    if (!active_ || !engine_.IsInitialized()) return S_OK;
    const KeyInput input = BuildKeyInput(wParam);
    *eaten = engine_.CanHandle(input) ? TRUE : FALSE;
    return S_OK;
}

STDMETHODIMP TextService::OnTestKeyUp(ITfContext* /*context*/, WPARAM wParam,
                                      LPARAM /*lParam*/, BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    *eaten = (wParam < 256 && eatenKeys_[wParam]) ? TRUE : FALSE;
    // Some hosts (Chromium/Electron/WebView2) only call OnKeyUp when
    // OnTestKeyUp reports the key as eaten, so a bare Shift release never
    // reaches OnKeyUp there. Handle the pending one-digit badge directly
    // during the test callback while still returning FALSE so the host keeps
    // its Shift key-up. Hosts like Notepad that call OnKeyUp without
    // OnTestKeyUp are covered by the same helper in OnKeyUp.
    if (active_ && engine_.IsInitialized() && engine_.HasPendingBadge() &&
        IsShiftKey(static_cast<uint32_t>(wParam))) {
        CommitPendingBadgeOnShiftRelease(static_cast<uint32_t>(wParam));
    }
    return S_OK;
}

bool TextService::IsLongPressEligible(const KeyInput& input) const {
    if (input.ctrl || input.alt || input.shift) return false;
    if (engine_.IsSymbolsOpen() || engine_.IsLongPressOpen()) return false;
    // While composing '-' is the previous-page key, not a long-press symbol key.
    if (input.vk == VK_OEM_MINUS && engine_.IsComposing()) return false;
    if (!engine_.CanHandle(input)) return false;
    return engine_.CanLongPress(input.vk);
}

void TextService::OnLongPressTimer(int timerId) {
    if (!active_ || !engine_.IsInitialized()) return;
    if (timerId == kLongPressStartTimerId) {
        if (!longPressPending_) return;
        window_.StopTimer(kLongPressStartTimerId);
        if (!engine_.BeginLongPress(longPressVk_)) {
            longPressPending_ = false;
            longPressVk_ = 0;
            longPressInput_ = KeyInput{};
            return;
        }
        longPressPending_ = false;
        keyboard_.Highlight(longPressVk_);
        window_.StartTimer(kLongPressCycleTimerId, kLongPressCycleMs);
        UpdateCandidateWindow();
        return;
    }
    if (timerId == kLongPressCycleTimerId) {
        if (!engine_.IsLongPressOpen()) {
            window_.StopTimer(kLongPressCycleTimerId);
            return;
        }
        engine_.CycleLongPress();
        UpdateCandidateWindow();
    }
}

void TextService::FlushPendingLongPress() {
    if (!longPressPending_) return;
    window_.StopTimer(kLongPressStartTimerId);
    longPressPending_ = false;
    const KeyInput pending = longPressInput_;
    longPressVk_ = 0;
    longPressInput_ = KeyInput{};
    if (engine_.CanHandle(pending)) {
        ProcessKeyInput(pending, false, true);
    }
}

void TextService::CancelPendingLongPress() {
    window_.StopTimer(kLongPressStartTimerId);
    window_.StopTimer(kLongPressCycleTimerId);
    longPressPending_ = false;
    longPressVk_ = 0;
    longPressInput_ = KeyInput{};
    engine_.CancelLongPress();
}

void TextService::FinishLongPressAndCommit() {
    window_.StopTimer(kLongPressStartTimerId);
    window_.StopTimer(kLongPressCycleTimerId);
    if (!engine_.IsLongPressOpen()) {
        longPressPending_ = false;
        longPressVk_ = 0;
        longPressInput_ = KeyInput{};
        return;
    }
    const WindowState beforeState = engine_.GetWindowState();
    const std::wstring previousBuffer = engine_.Buffer();
    const KeyInput input = longPressInput_;
    longPressPending_ = false;
    longPressVk_ = 0;
    const EngineOutcome outcome = engine_.FinishLongPress();
    longPressInput_ = KeyInput{};
    if (!outcome.eaten) return;
    ApplyEngineOutcome(input, outcome, beforeState, previousBuffer, false, false);
}

bool TextService::ProcessKeyInput(const KeyInput& input, bool repeated, bool recordTyping) {
    const WindowState beforeState = engine_.GetWindowState();
    const std::wstring previousBuffer = engine_.Buffer();
    const EngineOutcome outcome = engine_.HandleKey(input);
    if (!outcome.eaten) return false;
    ApplyEngineOutcome(input, outcome, beforeState, previousBuffer, repeated, recordTyping);
    return true;
}

void TextService::ApplyEngineOutcome(const KeyInput& input, const EngineOutcome& outcome,
                                     const WindowState& beforeState,
                                     const std::wstring& previousBuffer, bool repeated,
                                     bool recordTyping) {
    const bool gridWasVisible = beforeState.visible;
    const int previouslySelected = beforeState.selected;

    const bool isTypingKey =
        input.vk != VK_BACK && input.vk != VK_ESCAPE && input.vk != VK_TAB &&
        input.vk != VK_LEFT && input.vk != VK_RIGHT && input.vk != VK_UP &&
        input.vk != VK_DOWN && input.vk != VK_PRIOR && input.vk != VK_NEXT;
    if (recordTyping && !repeated && isTypingKey) RecordTypingKey();

    if (!outcome.commitText.empty()) {
        // A character was committed: clear the highlight trail and restart the
        // colour cycle at 赤. If this same key also starts a new syllable, it
        // becomes the first 赤 key of the new cycle.
        keyboard_.ResetHighlights();
        if (!outcome.newBuffer.empty() && !outcome.badgeInput) {
            keyboard_.Highlight(input.vk);
        }
    } else if (input.vk == VK_BACK && outcome.removedKey != 0) {
        // Backspace removed one key input: drop that key's highlight and line.
        // If an earlier symbol still came from the same key, keep its highlight.
        if (!outcome.removedKeyStillUsed) keyboard_.RemoveHighlight(outcome.removedKey);
    } else {
        // A tone replacement supersedes the previous tone key's highlight.
        if (outcome.replacedKey != 0 && !outcome.replacedKeyStillUsed) {
            keyboard_.RemoveHighlight(outcome.replacedKey);
        }
        if (!outcome.badgeInput) keyboard_.Highlight(input.vk);
    }

    // Badge selection animations. The first digit starts a top-to-bottom
    // column fill; the second digit (or Shift release for row 1) consumes it
    // and starts the row fill / selection / launch sequence.
    if (!outcome.badgeInput) {
        window_.CancelPendingSelection();
    } else {
        badgeHeldVk_ = engine_.HasPendingBadge() ? engine_.PendingBadgeVk() : 0;
        if (!outcome.badgeCommit) {
            if (engine_.HasPendingBadge()) {
                window_.StartColumnFill(engine_.PendingBadgeColumn());
            } else {
                window_.CancelPendingSelection();
            }
        }
    }

    bool deferredCommit = false;
    if (!outcome.commitText.empty() && gridWasVisible && outcome.newBuffer.empty()) {
        int animationIndex = previouslySelected;
        int badgeColumn = 0;
        int badgeRow = 0;
        if (outcome.badgeCommit) {
            badgeColumn = outcome.badgeColumn;
            badgeRow = outcome.badgeRow;
            animationIndex = LocalIndexForBadge(badgeColumn, badgeRow);
        }
        deferredCommit = window_.StartCommitAnimation(
            animationIndex, badgeColumn, badgeRow, TypingSpeedFactor());
    }

    // Navigation keys (Tab/arrows/page keys) only move the highlight. Avoid
    // rewriting the composition for them, otherwise some hosts recompute the
    // caret rectangle and make the candidate window jump on every key press.
    const bool bufferChanged = outcome.newBuffer != previousBuffer;
    const bool needEdit = !outcome.commitText.empty() || bufferChanged ||
                          (composition_ == nullptr && !outcome.newBuffer.empty());
    if (deferredCommit) {
        // SHIFT selection with a configured delay: keep the selected cell on
        // screen, then commit from CommitPendingEdit when the delay elapses.
        pendingCommitActive_ = true;
        pendingCommitText_ = outcome.commitText;
        pendingCommitBuffer_ = outcome.newBuffer;
        pendingCommitHasBuffer_ = !outcome.newBuffer.empty();
    } else {
        if (needEdit) {
            RequestEdit(outcome.commitText, outcome.newBuffer, !outcome.newBuffer.empty());
        }
        if (window_.IsCommitAnimating()) {
            window_.SetCommitAnimationTarget(hasAnchor_ ? &anchor_ : nullptr);
        }
    }
    UpdateCandidateWindow();
}

STDMETHODIMP TextService::OnKeyDown(ITfContext* context, WPARAM wParam, LPARAM lParam,
                                    BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    *eaten = FALSE;
    if (!active_ || !engine_.IsInitialized()) return S_OK;

    const KeyInput input = BuildKeyInput(wParam);
    const bool repeated = (lParam & (1LL << 30)) != 0;

    // Swallow auto-repeat of a key that is waiting for or driving the
    // long-press chooser; its timers own the popup and selection cycling.
    if ((longPressPending_ || engine_.IsLongPressOpen()) && input.vk == longPressVk_) {
        if (input.vk < 256) eatenKeys_[input.vk] = true;
        *eaten = TRUE;
        return S_OK;
    }
    // If Shift was released to commit a single badge column while its digit
    // is still physically held, swallow that digit's auto-repeat.
    if (repeated && badgeHeldVk_ != 0 && input.vk == badgeHeldVk_) {
        if (input.vk < 256) eatenKeys_[input.vk] = true;
        *eaten = TRUE;
        return S_OK;
    }

    // A previous SHIFT selection may still be waiting out its pre-commit
    // delay; apply it before processing the new key so text stays in order.
    CommitPendingEdit();
    engine_.ReloadScriptMode();
    engine_.ReloadSymbolWidth();

    // Another key arriving while a chooser or held symbol key is still open
    // completes that gesture first so text stays in order.
    if (engine_.IsLongPressOpen() && input.vk != longPressVk_) FinishLongPressAndCommit();
    if (longPressPending_ && input.vk != longPressVk_) FlushPendingLongPress();
    if (!engine_.CanHandle(input)) return S_OK;

    // Ignore auto-repeat of the first coordinate digit so holding Shift+1
    // does not accidentally commit badge 11 before the latitude digit.
    if (repeated && input.shift && input.vk >= '0' && input.vk <= '9' &&
        engine_.HasPendingBadge()) {
        if (input.vk < 256) eatenKeys_[input.vk] = true;
        *eaten = TRUE;
        return S_OK;
    }

    if (context != nullptr) SetActiveContext(context);

    if (IsLongPressEligible(input)) {
        longPressPending_ = true;
        longPressVk_ = input.vk;
        longPressInput_ = input;
        if (input.vk < 256) eatenKeys_[input.vk] = true;
        *eaten = TRUE;
        window_.StartTimer(kLongPressStartTimerId, kLongPressDelayMs);
        return S_OK;
    }

    if (!ProcessKeyInput(input, repeated, true)) return S_OK;
    if (input.vk < 256) eatenKeys_[input.vk] = true;
    *eaten = TRUE;
    return S_OK;
}

STDMETHODIMP TextService::OnKeyUp(ITfContext* /*context*/, WPARAM wParam, LPARAM /*lParam*/,
                                  BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    const bool matched = wParam < 256 && eatenKeys_[wParam];
    if (matched) eatenKeys_[wParam] = false;
    *eaten = matched ? TRUE : FALSE;
    if (!active_) return S_OK;

    if (longPressPending_ && wParam == longPressVk_) {
        CommitPendingEdit();
        engine_.ReloadScriptMode();
        engine_.ReloadSymbolWidth();
        FlushPendingLongPress();
        if (wParam < 256 && badgeHeldVk_ == wParam) badgeHeldVk_ = 0;
        return S_OK;
    }
    if (engine_.IsLongPressOpen() && wParam == longPressVk_) {
        CommitPendingEdit();
        engine_.ReloadScriptMode();
        engine_.ReloadSymbolWidth();
        FinishLongPressAndCommit();
        if (wParam < 256 && badgeHeldVk_ == wParam) badgeHeldVk_ = 0;
        return S_OK;
    }
    // Releasing Shift with only the longitude digit entered selects row 1 of
    // that column (for example Shift+7 release commits column 7, row 1).
    if (engine_.HasPendingBadge() && IsShiftKey(static_cast<uint32_t>(wParam))) {
        CommitPendingBadgeOnShiftRelease(static_cast<uint32_t>(wParam));
    }
    if (wParam < 256 && badgeHeldVk_ == wParam) badgeHeldVk_ = 0;
    return S_OK;
}

void TextService::CommitPendingBadgeOnShiftRelease(uint32_t shiftVk) {
    if (!engine_.HasPendingBadge()) return;
    CommitPendingEdit();
    engine_.ReloadScriptMode();
    engine_.ReloadSymbolWidth();
    const uint32_t pendingVk = engine_.PendingBadgeVk();
    // Only swallow auto-repeat of the coordinate digit if it is still held;
    // if the digit was released first, its key-up already cleared the guard.
    const bool digitStillHeld =
        pendingVk < 256 &&
        (GetAsyncKeyState(static_cast<int>(pendingVk)) & 0x8000) != 0;
    const WindowState beforeState = engine_.GetWindowState();
    const std::wstring previousBuffer = engine_.Buffer();
    const EngineOutcome outcome = engine_.CommitPendingBadge();
    if (!outcome.eaten) return;
    KeyInput input;
    input.vk = shiftVk;
    ApplyEngineOutcome(input, outcome, beforeState, previousBuffer, false, false);
    if (digitStillHeld) badgeHeldVk_ = pendingVk;
}

STDMETHODIMP TextService::OnPreservedKey(ITfContext* /*context*/, REFGUID /*guid*/,
                                         BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    *eaten = FALSE;
    return S_OK;
}

// ------------------------------------------------------------------ thread event sink

STDMETHODIMP TextService::OnInitDocumentMgr(ITfDocumentMgr* /*documentMgr*/) {
    return S_OK;
}

STDMETHODIMP TextService::OnUninitDocumentMgr(ITfDocumentMgr* /*documentMgr*/) {
    return S_OK;
}

STDMETHODIMP TextService::OnThreadSetFocus(ITfDocumentMgr* focus,
                                            ITfDocumentMgr* /*previous*/) {
    ComPtr<ITfContext> context;
    if (focus != nullptr) {
        ComPtr<ITfDocumentMgr> document;
        document = focus;
        document->GetTop(context.GetAddressOf());
    }
    if (context.Get() != context_.Get()) {
        CommitPendingEdit();
        CancelPendingLongPress();
        badgeHeldVk_ = 0;
        composition_.Reset();
        engine_.Reset();
        context_ = context;
        anchor_ = {};
        hasAnchor_ = false;
        for (bool& key : eatenKeys_) key = false;
        UpdateCandidateWindow();
    }
    return S_OK;
}

STDMETHODIMP TextService::OnPushContext(ITfContext* context) {
    if (context != nullptr) {
        const bool changed = context != context_.Get();
        if (changed) CommitPendingEdit();
        SetActiveContext(context);
        if (changed) UpdateCandidateWindow();
    }
    return S_OK;
}

STDMETHODIMP TextService::OnPopContext(ITfContext* context) {
    if (context != nullptr && context == context_.Get()) {
        CommitPendingEdit();
        CancelPendingLongPress();
        badgeHeldVk_ = 0;
        composition_.Reset();
        engine_.Reset();
        context_.Reset();
        RefreshContextFromFocus();
        anchor_ = {};
        hasAnchor_ = false;
        for (bool& key : eatenKeys_) key = false;
        UpdateCandidateWindow();
    }
    return S_OK;
}

STDMETHODIMP TextService::OnCompositionTerminated(TfEditCookie /*ec*/,
                                                  ITfComposition* composition) {
    if (composition != nullptr && composition == composition_.Get()) {
        composition_.Reset();
        CommitPendingEdit();
        CancelPendingLongPress();
        badgeHeldVk_ = 0;
        engine_.Reset();
        for (bool& key : eatenKeys_) key = false;
        UpdateCandidateWindow();
    }
    return S_OK;
}

// ------------------------------------------------------------------ editing

HRESULT TextService::RequestEdit(const std::wstring& commitText, const std::wstring& buffer,
                                 bool hasBuffer) {
    if (context_ == nullptr || clientId_ == TF_CLIENTID_NULL) return E_FAIL;

    ComPtr<TextService> self(this);
    ComPtr<ITfContext> context = context_;
    auto* session = new (std::nothrow)
        EditSession(self, context, commitText, buffer, hasBuffer);
    if (session == nullptr) return E_OUTOFMEMORY;

    HRESULT sessionResult = S_OK;
    HRESULT hr = context->RequestEditSession(clientId_, session,
                                             TF_ES_SYNC | TF_ES_READWRITE,
                                             &sessionResult);
    session->Release();
    if (SUCCEEDED(hr) && FAILED(sessionResult)) hr = sessionResult;

    if (FAILED(hr)) {
        // Some hosts refuse synchronous edit sessions. Queue the same work
        // asynchronously so normal text services still apply it.
        auto* asyncSession = new (std::nothrow)
            EditSession(self, context, commitText, buffer, hasBuffer);
        if (asyncSession != nullptr) {
            HRESULT asyncResult = S_OK;
            const HRESULT asyncHr =
                context->RequestEditSession(clientId_, asyncSession,
                                            TF_ES_ASYNCDONTCARE | TF_ES_READWRITE,
                                            &asyncResult);
            asyncSession->Release();
            if (SUCCEEDED(asyncHr)) hr = S_OK;
        }
    }
    return hr;
}

void TextService::CaretAfterRange(ITfContext* context, TfEditCookie ec, ITfRange* range) {
    if (context == nullptr || range == nullptr) return;
    ComPtr<ITfRange> caret;
    if (FAILED(range->Clone(caret.GetAddressOf())) || caret == nullptr) return;
    caret->Collapse(ec, TF_ANCHOR_END);
    TF_SELECTION selection{};
    selection.range = caret.Get();
    selection.style.ase = TF_AE_NONE;
    selection.style.fInterimChar = FALSE;
    context->SetSelection(ec, 1, &selection);
}

HRESULT TextService::StartComposition(ITfContext* context, TfEditCookie ec,
                                      const std::wstring& text) {
    if (context == nullptr) return E_INVALIDARG;
    ComPtr<ITfInsertAtSelection> insert;
    HRESULT hr = context->QueryInterface(IID_PPV_ARGS(&insert));
    if (FAILED(hr) || insert == nullptr) return FAILED(hr) ? hr : E_FAIL;

    ComPtr<ITfRange> range;
    hr = insert->InsertTextAtSelection(ec, TF_IAS_QUERYONLY, nullptr, 0,
                                       range.GetAddressOf());
    if (FAILED(hr) || range == nullptr) return FAILED(hr) ? hr : E_FAIL;

    ComPtr<ITfContextComposition> contextComposition;
    hr = context->QueryInterface(IID_PPV_ARGS(&contextComposition));
    if (FAILED(hr) || contextComposition == nullptr) return FAILED(hr) ? hr : E_FAIL;

    ComPtr<ITfComposition> composition;
    hr = contextComposition->StartComposition(
        ec, range.Get(), static_cast<ITfCompositionSink*>(this),
        composition.GetAddressOf());
    if (FAILED(hr) || composition == nullptr) return FAILED(hr) ? hr : E_FAIL;
    composition_ = composition;

    if (!text.empty()) {
        hr = range->SetText(ec, 0, text.c_str(), static_cast<LONG>(text.size()));
        if (FAILED(hr)) {
            ComPtr<ITfComposition> failed = composition_;
            composition_.Reset();
            failed->EndComposition(ec);
            return hr;
        }
    }
    CaretAfterRange(context, ec, range.Get());
    return S_OK;
}

HRESULT TextService::UpdateComposition(ITfContext* context, TfEditCookie ec,
                                       const std::wstring& text) {
    if (composition_ == nullptr) return E_FAIL;
    ComPtr<ITfRange> range;
    HRESULT hr = composition_->GetRange(range.GetAddressOf());
    if (FAILED(hr) || range == nullptr) return FAILED(hr) ? hr : E_FAIL;
    hr = range->SetText(ec, 0, text.c_str(), static_cast<LONG>(text.size()));
    if (SUCCEEDED(hr)) CaretAfterRange(context, ec, range.Get());
    return hr;
}

HRESULT TextService::FinishComposition(ITfContext* context, TfEditCookie ec,
                                       const std::wstring& commitText) {
    if (composition_ == nullptr) return S_OK;
    ComPtr<ITfComposition> composition = composition_;
    // Detach first so our OnCompositionTerminated sink does not clear the new
    // buffer that may be started immediately after this composition ends.
    composition_.Reset();

    ComPtr<ITfRange> range;
    HRESULT textHr = composition->GetRange(range.GetAddressOf());
    if (SUCCEEDED(textHr) && range != nullptr) {
        textHr = range->SetText(ec, 0, commitText.empty() ? nullptr : commitText.c_str(),
                                static_cast<LONG>(commitText.size()));
        range->Collapse(ec, TF_ANCHOR_END);
    }
    const HRESULT endHr = composition->EndComposition(ec);

    if (range != nullptr) {
        TF_SELECTION selection{};
        selection.range = range.Get();
        selection.style.ase = TF_AE_NONE;
        selection.style.fInterimChar = FALSE;
        context->SetSelection(ec, 1, &selection);
    }
    return FAILED(textHr) ? textHr : endHr;
}

HRESULT TextService::InsertTextAtSelection(ITfContext* context, TfEditCookie ec,
                                           const std::wstring& text) {
    if (context == nullptr) return E_INVALIDARG;
    ComPtr<ITfInsertAtSelection> insert;
    HRESULT hr = context->QueryInterface(IID_PPV_ARGS(&insert));
    if (FAILED(hr) || insert == nullptr) return FAILED(hr) ? hr : E_FAIL;

    ComPtr<ITfRange> range;
    hr = insert->InsertTextAtSelection(ec, 0, text.c_str(),
                                       static_cast<LONG>(text.size()),
                                       range.GetAddressOf());
    if (SUCCEEDED(hr) && range != nullptr) {
        range->Collapse(ec, TF_ANCHOR_END);
        TF_SELECTION selection{};
        selection.range = range.Get();
        selection.style.ase = TF_AE_NONE;
        selection.style.fInterimChar = FALSE;
        context->SetSelection(ec, 1, &selection);
    }
    return hr;
}

void TextService::ApplyEditSession(TfEditCookie ec, ITfContext* context,
                                   const std::wstring& commitText,
                                   const std::wstring& buffer, bool hasBuffer) {
    if (context == nullptr) return;

    const bool hadComposition = composition_ != nullptr;
    const bool hasCommit = !commitText.empty();

    if (hadComposition && hasBuffer && !hasCommit) {
        // Ordinary keystroke while composing: mutate the existing range.
        UpdateComposition(context, ec, buffer);
    } else {
        if (hadComposition) {
            FinishComposition(context, ec, commitText);
        } else if (hasCommit) {
            InsertTextAtSelection(context, ec, commitText);
        }
        if (hasBuffer) {
            StartComposition(context, ec, buffer);
        }
    }
    UpdateAnchor(context, ec);
}

void TextService::UpdateAnchor(ITfContext* context, TfEditCookie ec) {
    hasAnchor_ = false;
    if (context == nullptr) return;

    ComPtr<ITfRange> range;
    if (composition_ != nullptr) {
        composition_->GetRange(range.GetAddressOf());
    }
    if (range == nullptr) {
        TF_SELECTION selection{};
        ULONG fetched = 0;
        if (SUCCEEDED(context->GetSelection(ec, TF_DEFAULT_SELECTION, 1,
                                            &selection, &fetched)) &&
            fetched > 0 && selection.range != nullptr) {
            range.Attach(selection.range);
        } else if (selection.range != nullptr) {
            selection.range->Release();
        }
    }
    if (range == nullptr) return;

    ComPtr<ITfContextView> view;
    if (FAILED(context->GetActiveView(view.GetAddressOf())) || view == nullptr) return;
    RECT rect{};
    BOOL clipped = FALSE;
    if (SUCCEEDED(view->GetTextExt(ec, range.Get(), &rect, &clipped))) {
        if (rect.right > rect.left || rect.bottom > rect.top) {
            anchor_ = rect;
            hasAnchor_ = true;
        }
    }
}

void TextService::RecordTypingKey() {
    const ULONGLONG now = GetTickCount64();
    if (lastTypingKeyMs_ != 0 && now > lastTypingKeyMs_) {
        const double interval =
            std::clamp(static_cast<double>(now - lastTypingKeyMs_), 20.0, 2000.0);
        averageKeyIntervalMs_ = averageKeyIntervalMs_ * 0.65 + interval * 0.35;
    }
    lastTypingKeyMs_ = now;
}

double TextService::TypingSpeedFactor() const {
    // Map the smoothed key interval to 0..1: slower than 450 ms is 0 (slow),
    // 80 ms or faster is 1 (fast). Commit flight duration maps this to speed.
    const double factor =
        (450.0 - averageKeyIntervalMs_) / (450.0 - 80.0);
    return std::clamp(factor, 0.0, 1.0);
}

void TextService::CommitPendingEdit() {
    if (!pendingCommitActive_) return;
    pendingCommitActive_ = false;
    std::wstring commitText = std::move(pendingCommitText_);
    std::wstring buffer = std::move(pendingCommitBuffer_);
    const bool hasBuffer = pendingCommitHasBuffer_;
    pendingCommitText_.clear();
    pendingCommitBuffer_.clear();
    pendingCommitHasBuffer_ = false;
    RequestEdit(commitText, buffer, hasBuffer);
    if (window_.IsCommitAnimating()) {
        window_.SetCommitAnimationTarget(hasAnchor_ ? &anchor_ : nullptr);
    }
}

void TextService::UpdateCandidateWindow() {
    if (!active_ || window_.hwnd() == nullptr) {
        engine_.CancelPendingBadge();
        window_.CancelPendingSelection();
        window_.Hide();
        keyboard_.Hide();
        keyboard_.ResetHighlights();
        window_.SetJoinEdge(WindowJoinEdge::kNone);
        return;
    }
    const WindowState state = engine_.GetWindowState();
    if (!state.visible) {
        engine_.CancelPendingBadge();
        keyboard_.Hide();
        keyboard_.ResetHighlights();
        window_.SetJoinEdge(WindowJoinEdge::kNone);
        if (window_.IsCommitAnimating()) {
            // Keep the frozen candidate grid on screen while the commit
            // animation finishes its row fill, scale-up and parabolic flight.
            return;
        }
        window_.CancelPendingSelection();
        window_.Hide();
        return;
    }
    // The virtual keyboard renders the composition/page header above its keys,
    // so the candidate window drops its own header and becomes a pure grid.
    const bool showKeyboard = LoadShowVirtualKeyboard();
    window_.SetHeaderVisible(!showKeyboard);
    RECT anchor = anchor_;
    window_.Update(state, hasAnchor_ ? &anchor : nullptr);
    if (showKeyboard && keyboard_.hwnd() != nullptr) {
        RECT candidate{};
        if (GetWindowRect(window_.hwnd(), &candidate)) {
            const int keyboardHeight = keyboard_.HeightFor(
                candidate.right - candidate.left, GetDpiForWindow(window_.hwnd()));
            window_.SetReservedAbove(keyboardHeight);
        }
    } else {
        window_.SetReservedAbove(0);
    }
    UpdateVirtualKeyboard(state);
}

void TextService::UpdateVirtualKeyboard(const WindowState& state) {
    if (keyboard_.hwnd() == nullptr) return;
    if (!LoadShowVirtualKeyboard()) {
        keyboard_.Hide();
        window_.SetJoinEdge(WindowJoinEdge::kNone);
        return;
    }
    RECT candidate{};
    if (window_.hwnd() == nullptr || !IsWindowVisible(window_.hwnd()) ||
        !GetWindowRect(window_.hwnd(), &candidate)) {
        keyboard_.Hide();
        window_.SetJoinEdge(WindowJoinEdge::kNone);
        return;
    }
    keyboard_.Show(candidate, GetDpiForWindow(window_.hwnd()), state.title,
                   state.page, state.pageCount);
    switch (keyboard_.attachment()) {
        case VirtualKeyboard::Attachment::kAbove:
            window_.SetJoinEdge(WindowJoinEdge::kTop);
            break;
        default:
            window_.SetJoinEdge(WindowJoinEdge::kNone);
            break;
    }
}


}  // namespace conime_win
