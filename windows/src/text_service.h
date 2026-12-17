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

class TextService final : public ITfTextInputProcessorEx,
                          public ITfKeyEventSink,
                          public ITfThreadMgrEventSink,
                          public ITfCompositionSink {
public:
    TextService();
    ~TextService();

    // IUnknown
    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override;
    STDMETHODIMP_(ULONG) AddRef() override;
    STDMETHODIMP_(ULONG) Release() override;

    // ITfTextInputProcessor / ITfTextInputProcessorEx
    STDMETHODIMP Activate(ITfThreadMgr* threadMgr, TfClientId clientId) override;
    STDMETHODIMP Deactivate() override;
    STDMETHODIMP ActivateEx(ITfThreadMgr* threadMgr, TfClientId clientId,
                            DWORD flags) override;

    // ITfKeyEventSink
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

    // ITfThreadMgrEventSink
    STDMETHODIMP OnInitDocumentMgr(ITfDocumentMgr* documentMgr) override;
    STDMETHODIMP OnUninitDocumentMgr(ITfDocumentMgr* documentMgr) override;
    STDMETHODIMP OnSetFocus(ITfDocumentMgr* focus, ITfDocumentMgr* previous) override;
    STDMETHODIMP OnPushContext(ITfContext* context) override;
    STDMETHODIMP OnPopContext(ITfContext* context) override;

    // ITfCompositionSink
    STDMETHODIMP OnCompositionTerminated(TfEditCookie ec,
                                         ITfComposition* composition) override;

private:
    friend class EditSession;

    static KeyInput BuildKeyInput(WPARAM wParam);
    HRESULT ActivateInternal(ITfThreadMgr* threadMgr, TfClientId clientId);
    void RefreshContextFromFocus();
    void SetActiveContext(ITfContext* context);
    std::wstring ResolveAssetDirectory() const;

    HRESULT RequestEdit(const std::wstring& commitText, const std::wstring& buffer,
                        bool hasBuffer);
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
    void UpdateVirtualKeyboard();

    std::atomic<ULONG> refCount_{1};
    Microsoft::WRL::ComPtr<ITfThreadMgr> threadMgr_;
    Microsoft::WRL::ComPtr<ITfKeystrokeMgr> keystrokeMgr_;
    TfClientId clientId_ = TF_CLIENTID_NULL;
    bool keySinkAdvised_ = false;
    DWORD threadSinkCookie_ = TF_INVALID_COOKIE;
    Microsoft::WRL::ComPtr<ITfContext> context_;
    Microsoft::WRL::ComPtr<ITfComposition> composition_;
    Engine engine_;
    CandidateWindow window_;
    VirtualKeyboard keyboard_;
    RECT anchor_{};
    bool hasAnchor_ = false;
    bool active_ = false;
    bool eatenKeys_[256] = {};
};

}  // namespace conime_win
