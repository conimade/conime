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

#include "impl_api.h"

namespace conime_win {

void CleanupRetiredModules();
bool HasRetiredModules();

class ShellTextService final : public ITfTextInputProcessorEx,
                              public ITfKeyEventSink,
                              public ITfThreadMgrEventSink,
                              public ITfCompositionSink {
public:
    ShellTextService();
    ~ShellTextService();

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
    static LRESULT CALLBACK WatcherWndProc(HWND hwnd, UINT message, WPARAM wParam,
                                           LPARAM lParam);
    LRESULT WatcherProc(HWND hwnd, UINT message, WPARAM wParam, LPARAM lParam);

    HRESULT ActivateInternal(ITfThreadMgr* threadMgr, TfClientId clientId);
    void DeactivateImpl();
    void RequestReloadCheck();
    void MaybeReload();
    void HandleSettingsChanged();
    bool EnsureWatcher();
    void DestroyWatcher();
    bool ResolveCurrentImplementationPath(std::wstring& path) const;
    bool LoadAndActivateImpl(const std::wstring& path, HMODULE* moduleOut,
                             IConimeImpl** implOut);
    static void ReleaseModule(HMODULE module);

    std::atomic<ULONG> refCount_{1};
    Microsoft::WRL::ComPtr<ITfThreadMgr> threadMgr_;
    Microsoft::WRL::ComPtr<ITfKeystrokeMgr> keystrokeMgr_;
    TfClientId clientId_ = TF_CLIENTID_NULL;
    bool keySinkAdvised_ = false;
    DWORD threadSinkCookie_ = TF_INVALID_COOKIE;
    bool active_ = false;
    bool reloadPending_ = false;
    std::wstring currentImplPath_;
    std::wstring failedImplPath_;
    ULONGLONG lastFailedTick_ = 0;
    HMODULE implModule_ = nullptr;
    IConimeImpl* impl_ = nullptr;
    HWND watcher_ = nullptr;
};

}  // namespace conime_win
