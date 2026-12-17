#include <windows.h>
#include <msctf.h>
#include <wrl/client.h>

#include "shell_service.h"
#include "settings.h"
#include "tsf_guids.h"

#include <cwchar>
#include <mutex>
#include <new>
#include <string>
#include <utility>
#include <vector>

namespace conime_win {
namespace {

using Microsoft::WRL::ComPtr;

constexpr wchar_t kImplementationKey[] = L"Software\\Conime\\IME";
constexpr wchar_t kImplementationValue[] = L"ImplementationDll";
constexpr wchar_t kDefaultImplFileName[] = L"conime_tsf_impl.dll";
constexpr wchar_t kWatcherClass[] = L"ConimeTsfShellWatcherClass";

std::mutex g_retiredMutex;
std::vector<HMODULE> g_retiredModules;

std::wstring ShellDirectory() {
    wchar_t buffer[MAX_PATH * 4] = {};
    const DWORD length = GetModuleFileNameW(g_hModule, buffer, static_cast<DWORD>(std::size(buffer)));
    if (length == 0 || length >= std::size(buffer)) return {};
    std::wstring path(buffer, length);
    const size_t slash = path.find_last_of(L"\\/");
    if (slash == std::wstring::npos) return {};
    return path.substr(0, slash);
}

bool ReadImplementationFileName(std::wstring& name) {
    DWORD type = 0;
    DWORD bytes = 0;
    LSTATUS status = RegGetValueW(HKEY_LOCAL_MACHINE, kImplementationKey,
                                  kImplementationValue, RRF_RT_REG_SZ, &type,
                                  nullptr, &bytes);
    if (status != ERROR_SUCCESS || bytes == 0) return false;
    std::wstring buffer(bytes / sizeof(wchar_t), L'\0');
    status = RegGetValueW(HKEY_LOCAL_MACHINE, kImplementationKey,
                          kImplementationValue, RRF_RT_REG_SZ, &type,
                          buffer.data(), &bytes);
    if (status != ERROR_SUCCESS) return false;
    const size_t terminator = buffer.find(L'\0');
    if (terminator != std::wstring::npos) buffer.resize(terminator);
    if (buffer.empty() || buffer == L"." || buffer == L"..") return false;
    if (buffer.find_first_of(L"\\/:") != std::wstring::npos) return false;
    name = std::move(buffer);
    return true;
}

bool IsFile(const std::wstring& path) {
    const DWORD attributes = GetFileAttributesW(path.c_str());
    return attributes != INVALID_FILE_ATTRIBUTES &&
           (attributes & FILE_ATTRIBUTE_DIRECTORY) == 0;
}

bool TryResolveModulePath(const std::wstring& directory, const std::wstring& name,
                          std::wstring& path) {
    if (directory.empty() || name.empty()) return false;
    std::wstring candidate = directory + L"\\" + name;
    if (!IsFile(candidate)) return false;
    path = std::move(candidate);
    return true;
}

bool SamePath(const std::wstring& left, const std::wstring& right) {
    return _wcsicmp(left.c_str(), right.c_str()) == 0;
}

}  // namespace

void CleanupRetiredModules() {
    std::vector<HMODULE> pending;
    {
        std::lock_guard<std::mutex> lock(g_retiredMutex);
        pending.swap(g_retiredModules);
    }
    if (pending.empty()) return;

    std::vector<HMODULE> keep;
    for (HMODULE module : pending) {
        if (module == nullptr) continue;
        auto canUnload = reinterpret_cast<ConimeImplCanUnloadNowFn>(
            GetProcAddress(module, "ConimeImplCanUnloadNow"));
        if (canUnload == nullptr || canUnload() == S_OK) {
            FreeLibrary(module);
        } else {
            keep.push_back(module);
        }
    }
    if (!keep.empty()) {
        std::lock_guard<std::mutex> lock(g_retiredMutex);
        g_retiredModules.insert(g_retiredModules.end(), keep.begin(), keep.end());
    }
}

bool HasRetiredModules() {
    std::lock_guard<std::mutex> lock(g_retiredMutex);
    return !g_retiredModules.empty();
}

ShellTextService::ShellTextService() {
    AddRefServerLock();
}

ShellTextService::~ShellTextService() {
    Deactivate();
    ReleaseServerLock();
}

STDMETHODIMP ShellTextService::QueryInterface(REFIID riid, void** ppv) {
    if (ppv == nullptr) return E_POINTER;
    if (riid == IID_IUnknown || riid == IID_ITfTextInputProcessorEx ||
        riid == IID_ITfTextInputProcessor) {
        *ppv = static_cast<ITfTextInputProcessorEx*>(this);
    } else if (riid == IID_ITfKeyEventSink) {
        *ppv = static_cast<ITfKeyEventSink*>(this);
    } else if (riid == IID_ITfThreadMgrEventSink) {
        *ppv = static_cast<ITfThreadMgrEventSink*>(this);
    } else if (riid == IID_ITfCompositionSink) {
        *ppv = static_cast<ITfCompositionSink*>(this);
    } else {
        *ppv = nullptr;
        return E_NOINTERFACE;
    }
    AddRef();
    return S_OK;
}

STDMETHODIMP_(ULONG) ShellTextService::AddRef() {
    return ++refCount_;
}

STDMETHODIMP_(ULONG) ShellTextService::Release() {
    const ULONG count = --refCount_;
    if (count == 0) delete this;
    return count;
}

bool ShellTextService::EnsureWatcher() {
    if (watcher_ != nullptr) return true;
    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = &ShellTextService::WatcherWndProc;
    wc.hInstance = g_hModule;
    wc.lpszClassName = kWatcherClass;
    if (RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
        return false;
    }
    watcher_ = CreateWindowExW(WS_EX_TOOLWINDOW, kWatcherClass, L"", WS_OVERLAPPED,
                               0, 0, 0, 0, nullptr, nullptr, g_hModule, this);
    return watcher_ != nullptr;
}

void ShellTextService::DestroyWatcher() {
    if (watcher_ != nullptr) {
        DestroyWindow(watcher_);
        watcher_ = nullptr;
        UnregisterClassW(kWatcherClass, g_hModule);
    }
}

LRESULT CALLBACK ShellTextService::WatcherWndProc(HWND hwnd, UINT message,
                                                  WPARAM wParam, LPARAM lParam) {
    if (message == WM_NCCREATE) {
        auto* create = reinterpret_cast<CREATESTRUCTW*>(lParam);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA,
                          reinterpret_cast<LONG_PTR>(create->lpCreateParams));
    }
    auto* self = reinterpret_cast<ShellTextService*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (self != nullptr) return self->WatcherProc(hwnd, message, wParam, lParam);
    return DefWindowProcW(hwnd, message, wParam, lParam);
}

LRESULT ShellTextService::WatcherProc(HWND hwnd, UINT message, WPARAM wParam,
                                      LPARAM lParam) {
    const UINT settingsMessage = SettingsChangedMessage();
    if (settingsMessage != 0 && message == settingsMessage) {
        HandleSettingsChanged();
        return 0;
    }
    if (message == WM_NCDESTROY) {
        if (watcher_ == hwnd) watcher_ = nullptr;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    return DefWindowProcW(hwnd, message, wParam, lParam);
}

void ShellTextService::HandleSettingsChanged() {
    if (!active_) return;
    reloadPending_ = true;
    failedImplPath_.clear();
    lastFailedTick_ = 0;
    MaybeReload();
}

void ShellTextService::RequestReloadCheck() {
    if (!active_) return;
    reloadPending_ = true;
}

bool ShellTextService::ResolveCurrentImplementationPath(std::wstring& path) const {
    const std::wstring directory = ShellDirectory();
    if (directory.empty()) return false;
    std::wstring name;
    if (ReadImplementationFileName(name) &&
        TryResolveModulePath(directory, name, path)) {
        return true;
    }
    return TryResolveModulePath(directory, kDefaultImplFileName, path);
}

bool ShellTextService::LoadAndActivateImpl(const std::wstring& path,
                                           HMODULE* moduleOut,
                                           IConimeImpl** implOut) {
    if (moduleOut == nullptr || implOut == nullptr) return false;
    *moduleOut = nullptr;
    *implOut = nullptr;

    HMODULE module = LoadLibraryExW(path.c_str(), nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (module == nullptr) return false;

    auto abiVersion = reinterpret_cast<ConimeImplAbiVersionFn>(
        GetProcAddress(module, "ConimeImplAbiVersion"));
    auto create = reinterpret_cast<ConimeImplCreateFn>(
        GetProcAddress(module, "ConimeImplCreate"));
    auto canUnload = reinterpret_cast<ConimeImplCanUnloadNowFn>(
        GetProcAddress(module, "ConimeImplCanUnloadNow"));
    if (abiVersion == nullptr || create == nullptr || canUnload == nullptr ||
        abiVersion() != kConimeImplAbiVersion) {
        FreeLibrary(module);
        return false;
    }

    IConimeImpl* impl = nullptr;
    HRESULT hr = create(&impl);
    if (FAILED(hr) || impl == nullptr) {
        FreeLibrary(module);
        return false;
    }
    hr = impl->Activate(threadMgr_.Get(), clientId_);
    if (FAILED(hr)) {
        impl->Release();
        ReleaseModule(module);
        return false;
    }
    *moduleOut = module;
    *implOut = impl;
    return true;
}

void ShellTextService::ReleaseModule(HMODULE module) {
    if (module == nullptr) return;
    auto canUnload = reinterpret_cast<ConimeImplCanUnloadNowFn>(
        GetProcAddress(module, "ConimeImplCanUnloadNow"));
    if (canUnload == nullptr || canUnload() == S_OK) {
        FreeLibrary(module);
        return;
    }
    std::lock_guard<std::mutex> lock(g_retiredMutex);
    g_retiredModules.push_back(module);
}

void ShellTextService::DeactivateImpl() {
    if (impl_ != nullptr) {
        impl_->Deactivate();
        impl_->Release();
        impl_ = nullptr;
    }
    if (implModule_ != nullptr) {
        HMODULE module = implModule_;
        implModule_ = nullptr;
        ReleaseModule(module);
    }
    currentImplPath_.clear();
}

void ShellTextService::MaybeReload() {
    if (!active_ || impl_ == nullptr || !reloadPending_) return;

    std::wstring target;
    if (!ResolveCurrentImplementationPath(target)) return;
    if (SamePath(target, currentImplPath_)) {
        reloadPending_ = false;
        failedImplPath_.clear();
        lastFailedTick_ = 0;
        return;
    }
    if (impl_->IsComposing()) return;

    const ULONGLONG now = GetTickCount64();
    if (!failedImplPath_.empty() && SamePath(failedImplPath_, target) &&
        now - lastFailedTick_ < 5000) {
        return;
    }

    HMODULE newModule = nullptr;
    IConimeImpl* newImpl = nullptr;
    if (!LoadAndActivateImpl(target, &newModule, &newImpl)) {
        failedImplPath_ = target;
        lastFailedTick_ = now;
        return;
    }

    IConimeImpl* oldImpl = impl_;
    HMODULE oldModule = implModule_;
    impl_ = newImpl;
    implModule_ = newModule;
    currentImplPath_ = target;
    reloadPending_ = false;
    failedImplPath_.clear();
    lastFailedTick_ = 0;

    if (oldImpl != nullptr) {
        oldImpl->Deactivate();
        oldImpl->Release();
    }
    if (oldModule != nullptr) ReleaseModule(oldModule);
    CleanupRetiredModules();
}

HRESULT ShellTextService::ActivateInternal(ITfThreadMgr* threadMgr, TfClientId clientId) {
    if (active_) Deactivate();
    if (threadMgr == nullptr) return E_INVALIDARG;

    threadMgr_ = threadMgr;
    clientId_ = clientId;
    active_ = true;
    EnsureWatcher();

    std::wstring path;
    HMODULE module = nullptr;
    IConimeImpl* impl = nullptr;
    if (!ResolveCurrentImplementationPath(path) ||
        !LoadAndActivateImpl(path, &module, &impl)) {
        Deactivate();
        return E_FAIL;
    }
    implModule_ = module;
    impl_ = impl;
    currentImplPath_ = path;

    ComPtr<ITfKeystrokeMgr> keystrokeMgr;
    HRESULT hr = threadMgr_.As(&keystrokeMgr);
    if (FAILED(hr) || keystrokeMgr == nullptr) {
        Deactivate();
        return FAILED(hr) ? hr : E_FAIL;
    }
    hr = keystrokeMgr->AdviseKeyEventSink(clientId_, static_cast<ITfKeyEventSink*>(this),
                                          TRUE);
    if (FAILED(hr)) {
        Deactivate();
        return hr;
    }
    keystrokeMgr_ = keystrokeMgr;
    keySinkAdvised_ = true;

    ComPtr<ITfSource> source;
    if (SUCCEEDED(threadMgr_.As(&source)) && source != nullptr) {
        hr = source->AdviseSink(IID_ITfThreadMgrEventSink,
                                static_cast<ITfThreadMgrEventSink*>(this),
                                &threadSinkCookie_);
        if (FAILED(hr)) threadSinkCookie_ = TF_INVALID_COOKIE;
    } else {
        Deactivate();
        return E_FAIL;
    }
    return S_OK;
}

STDMETHODIMP ShellTextService::Activate(ITfThreadMgr* threadMgr, TfClientId clientId) {
    return ActivateInternal(threadMgr, clientId);
}

STDMETHODIMP ShellTextService::ActivateEx(ITfThreadMgr* threadMgr, TfClientId clientId,
                                          DWORD /*flags*/) {
    return ActivateInternal(threadMgr, clientId);
}

STDMETHODIMP ShellTextService::Deactivate() {
    if (!active_ && threadMgr_ == nullptr && impl_ == nullptr) return S_OK;
    active_ = false;
    DeactivateImpl();
    reloadPending_ = false;
    failedImplPath_.clear();
    lastFailedTick_ = 0;

    if (keySinkAdvised_ && keystrokeMgr_ != nullptr && clientId_ != TF_CLIENTID_NULL) {
        keystrokeMgr_->UnadviseKeyEventSink(clientId_);
    }
    keySinkAdvised_ = false;
    keystrokeMgr_.Reset();

    if (threadMgr_ != nullptr && threadSinkCookie_ != TF_INVALID_COOKIE) {
        ComPtr<ITfSource> source;
        if (SUCCEEDED(threadMgr_.As(&source)) && source != nullptr) {
            source->UnadviseSink(threadSinkCookie_);
        }
    }
    threadSinkCookie_ = TF_INVALID_COOKIE;
    DestroyWatcher();
    threadMgr_.Reset();
    clientId_ = TF_CLIENTID_NULL;
    CleanupRetiredModules();
    return S_OK;
}

STDMETHODIMP ShellTextService::OnSetFocus(BOOL foreground) {
    RequestReloadCheck();
    MaybeReload();
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnSetFocus(foreground);
}

STDMETHODIMP ShellTextService::OnTestKeyDown(ITfContext* context, WPARAM wParam,
                                             LPARAM lParam, BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    *eaten = FALSE;
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnTestKeyDown(context, wParam, lParam, eaten);
}

STDMETHODIMP ShellTextService::OnTestKeyUp(ITfContext* context, WPARAM wParam,
                                           LPARAM lParam, BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    *eaten = FALSE;
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnTestKeyUp(context, wParam, lParam, eaten);
}

STDMETHODIMP ShellTextService::OnKeyDown(ITfContext* context, WPARAM wParam,
                                         LPARAM lParam, BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    *eaten = FALSE;
    RequestReloadCheck();
    MaybeReload();
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnKeyDown(context, wParam, lParam, eaten);
}

STDMETHODIMP ShellTextService::OnKeyUp(ITfContext* context, WPARAM wParam,
                                       LPARAM lParam, BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    *eaten = FALSE;
    if (!active_ || impl_ == nullptr) return S_OK;
    const HRESULT hr = impl_->OnKeyUp(context, wParam, lParam, eaten);
    // A deferred reload waits for the composition to end. Swapping after the
    // committing/cancelling key is released keeps the key-down/key-up pair on
    // the old implementation and avoids losing its eaten-key bookkeeping.
    if (reloadPending_) MaybeReload();
    return hr;
}

STDMETHODIMP ShellTextService::OnPreservedKey(ITfContext* context, REFGUID guid,
                                              BOOL* eaten) {
    if (eaten == nullptr) return E_POINTER;
    *eaten = FALSE;
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnPreservedKey(context, guid, eaten);
}

STDMETHODIMP ShellTextService::OnInitDocumentMgr(ITfDocumentMgr* documentMgr) {
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnInitDocumentMgr(documentMgr);
}

STDMETHODIMP ShellTextService::OnUninitDocumentMgr(ITfDocumentMgr* documentMgr) {
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnUninitDocumentMgr(documentMgr);
}

STDMETHODIMP ShellTextService::OnSetFocus(ITfDocumentMgr* focus,
                                          ITfDocumentMgr* previous) {
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnThreadSetFocus(focus, previous);
}

STDMETHODIMP ShellTextService::OnPushContext(ITfContext* context) {
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnPushContext(context);
}

STDMETHODIMP ShellTextService::OnPopContext(ITfContext* context) {
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnPopContext(context);
}

STDMETHODIMP ShellTextService::OnCompositionTerminated(TfEditCookie ec,
                                                       ITfComposition* composition) {
    if (!active_ || impl_ == nullptr) return S_OK;
    return impl_->OnCompositionTerminated(ec, composition);
}

}  // namespace conime_win
