#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <msctf.h>
#include <wrl/client.h>

#include <atomic>
#include <string>

#include "candidate_window.h"
#include "engine.h"
#include "impl_api.h"
#include "virtual_keyboard.h"

namespace conime_win {

class TextService;

class EditSession final : public ITfEditSession {
public:
    EditSession(Microsoft::WRL::ComPtr<TextService> service,
                Microsoft::WRL::ComPtr<ITfContext> context,
                std::wstring commitText,
                std::wstring buffer,
                bool hasBuffer);

    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override;
    STDMETHODIMP_(ULONG) AddRef() override;
    STDMETHODIMP_(ULONG) Release() override;
    STDMETHODIMP DoEditSession(TfEditCookie ec) override;

private:
    std::atomic<ULONG> refCount_{1};
    Microsoft::WRL::ComPtr<TextService> service_;
    Microsoft::WRL::ComPtr<ITfContext> context_;
    std::wstring commitText_;
    std::wstring buffer_;
    bool hasBuffer_ = false;
};

class TextService final : public IConimeImpl,
                          public ITfCompositionSink {
public:
    TextService();
    ~TextService();

    // IUnknown
    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override;
    STDMETHODIMP_(ULONG) AddRef() override;
    STDMETHODIMP_(ULONG) Release() override;

    // IConimeImpl
    STDMETHODIMP Activate(ITfThreadMgr* threadMgr, TfClientId clientId) override;
    STDMETHODIMP Deactivate() override;
    STDMETHODIMP_(BOOL) IsComposing() override;

    // IConimeImpl key sink callbacks
    STDMETHODIMP OnSetFocus(BOOL foreground) override;
    STDMETHODIMP OnTestKeyDown(ITfContext* context, WPARAM wParam, LPARAM lParam,
                               BOOL* eaten) override;
    STDMETHODIMP OnTestKeyUp(ITfContext* context, WPARAM wParam, LPARAM lParam,
                             BOOL* eaten) override;
    STDMETHODIMP OnKeyDown(ITfContext* context, WPARAM wParam, LPARAM lParam,
                           BOOL* eaten) override;
    STDMETHODIMP OnKeyUp(ITfContext* context, WPARAM wParam, LPARAM lParam,
                         BOOL* eaten) override;
    STDMETHODIMP OnPreservedKey(ITfContext* context, REFGUID guid, BOOL* eaten) override;

    // IConimeImpl thread manager event sink callbacks
    STDMETHODIMP OnInitDocumentMgr(ITfDocumentMgr* documentMgr) override;
    STDMETHODIMP OnUninitDocumentMgr(ITfDocumentMgr* documentMgr) override;
    STDMETHODIMP OnThreadSetFocus(ITfDocumentMgr* focus,
                                  ITfDocumentMgr* previous) override;
    STDMETHODIMP OnPushContext(ITfContext* context) override;
    STDMETHODIMP OnPopContext(ITfContext* context) override;

    // IConimeImpl composition callback (also implements ITfCompositionSink)
    STDMETHODIMP OnCompositionTerminated(TfEditCookie ec,
                                         ITfComposition* composition) override;

private:
    friend class EditSession;

    static KeyInput BuildKeyInput(WPARAM wParam);
    void RefreshContextFromFocus();
    void SetActiveContext(ITfContext* context);
    std::wstring ResolveAssetDirectory() const;

    HRESULT RequestEdit(const std::wstring& commitText, const std::wstring& buffer,
                        bool hasBuffer);
    bool ProcessKeyInput(const KeyInput& input, bool repeated, bool recordTyping);
    void ApplyEngineOutcome(const KeyInput& input, const EngineOutcome& outcome,
                            const WindowState& beforeState,
                            const std::wstring& previousBuffer, bool repeated,
                            bool recordTyping);
    bool IsLongPressEligible(const KeyInput& input) const;
    void OnLongPressTimer(int timerId);
    void FlushPendingLongPress();
    void CancelPendingLongPress();
    void FinishLongPressAndCommit();
    void CommitPendingBadgeOnShiftRelease(uint32_t shiftVk);
    void ApplyEditSession(TfEditCookie ec, ITfContext* context,
                          const std::wstring& commitText, const std::wstring& buffer,
                          bool hasBuffer);
    HRESULT StartComposition(ITfContext* context, TfEditCookie ec,
                             const std::wstring& text);
    HRESULT UpdateComposition(ITfContext* context, TfEditCookie ec,
                              const std::wstring& text);
    HRESULT FinishComposition(ITfContext* context, TfEditCookie ec,
                              const std::wstring& commitText);
    HRESULT InsertTextAtSelection(ITfContext* context, TfEditCookie ec,
                                  const std::wstring& text);
    void CaretAfterRange(ITfContext* context, TfEditCookie ec, ITfRange* range);
    void UpdateAnchor(ITfContext* context, TfEditCookie ec);
    void UpdateCandidateWindow();
    void UpdateVirtualKeyboard(const WindowState& state);
    void CommitPendingEdit();
    void RecordTypingKey();
    double TypingSpeedFactor() const;

    std::atomic<ULONG> refCount_{1};
    Microsoft::WRL::ComPtr<ITfThreadMgr> threadMgr_;
    TfClientId clientId_ = TF_CLIENTID_NULL;
    Microsoft::WRL::ComPtr<ITfContext> context_;
    Microsoft::WRL::ComPtr<ITfComposition> composition_;
    Engine engine_;
    CandidateWindow window_;
    VirtualKeyboard keyboard_;
    RECT anchor_{};
    bool hasAnchor_ = false;
    bool active_ = false;
    bool eatenKeys_[256] = {};
    ULONGLONG lastTypingKeyMs_ = 0;
    double averageKeyIntervalMs_ = 300.0;
    bool pendingCommitActive_ = false;
    std::wstring pendingCommitText_;
    std::wstring pendingCommitBuffer_;
    bool pendingCommitHasBuffer_ = false;
    bool longPressPending_ = false;
    uint32_t longPressVk_ = 0;
    KeyInput longPressInput_{};
    uint32_t badgeHeldVk_ = 0;
};

}  // namespace conime_win
