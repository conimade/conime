#include <windows.h>
#include <unknwn.h>

#include "shell_service.h"
#include "tsf_guids.h"

#include <atomic>
#include <new>

HINSTANCE g_hModule = nullptr;

namespace {
std::atomic<long> g_liveObjects{0};

class ClassFactory final : public IClassFactory {
public:
    ClassFactory() {
        AddRefServerLock();
    }

    ~ClassFactory() {
        ReleaseServerLock();
    }

    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (ppv == nullptr) return E_POINTER;
        if (riid == IID_IUnknown || riid == IID_IClassFactory) {
            *ppv = static_cast<IClassFactory*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    STDMETHODIMP_(ULONG) AddRef() override {
        return ++refCount_;
    }

    STDMETHODIMP_(ULONG) Release() override {
        const ULONG count = --refCount_;
        if (count == 0) delete this;
        return count;
    }

    STDMETHODIMP CreateInstance(IUnknown* outer, REFIID riid, void** ppv) override {
        if (ppv == nullptr) return E_POINTER;
        *ppv = nullptr;
        if (outer != nullptr) return CLASS_E_NOAGGREGATION;
        auto* service = new (std::nothrow) conime_win::ShellTextService();
        if (service == nullptr) return E_OUTOFMEMORY;
        const HRESULT hr = service->QueryInterface(riid, ppv);
        service->Release();
        return hr;
    }

    STDMETHODIMP LockServer(BOOL lock) override {
        if (lock) {
            AddRefServerLock();
        } else {
            ReleaseServerLock();
        }
        return S_OK;
    }

private:
    std::atomic<ULONG> refCount_{1};
};

}  // namespace

void AddRefServerLock() {
    ++g_liveObjects;
}

void ReleaseServerLock() {
    --g_liveObjects;
}

BOOL APIENTRY DllMain(HMODULE module, DWORD reason, LPVOID /*reserved*/) {
    if (reason == DLL_PROCESS_ATTACH) {
        g_hModule = module;
        DisableThreadLibraryCalls(module);
    }
    return TRUE;
}

STDAPI DllGetClassObject(REFCLSID clsid, REFIID riid, LPVOID* ppv) {
    if (ppv == nullptr) return E_POINTER;
    *ppv = nullptr;
    if (!IsEqualGUID(clsid, conime_win::kClsidConimeTextService)) {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    auto* factory = new (std::nothrow) ClassFactory();
    if (factory == nullptr) return E_OUTOFMEMORY;
    const HRESULT hr = factory->QueryInterface(riid, ppv);
    factory->Release();
    return hr;
}

STDAPI DllCanUnloadNow(void) {
    conime_win::CleanupRetiredModules();
    return (g_liveObjects.load() == 0 && !conime_win::HasRetiredModules()) ? S_OK : S_FALSE;
}
