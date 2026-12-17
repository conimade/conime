#include <windows.h>
#include <unknwn.h>

#include "impl_api.h"
#include "text_service.h"
#include "tsf_guids.h"

#include <atomic>
#include <new>

HINSTANCE g_hModule = nullptr;

namespace {
std::atomic<long> g_liveObjects{0};
}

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

extern "C" __declspec(dllexport) DWORD STDAPICALLTYPE ConimeImplAbiVersion() {
    return conime_win::kConimeImplAbiVersion;
}

extern "C" __declspec(dllexport) HRESULT STDAPICALLTYPE
ConimeImplCreate(conime_win::IConimeImpl** ppv) {
    if (ppv == nullptr) return E_POINTER;
    *ppv = nullptr;
    auto* service = new (std::nothrow) conime_win::TextService();
    if (service == nullptr) return E_OUTOFMEMORY;
    *ppv = static_cast<conime_win::IConimeImpl*>(service);
    return S_OK;
}

extern "C" __declspec(dllexport) HRESULT STDAPICALLTYPE ConimeImplCanUnloadNow() {
    return g_liveObjects.load() == 0 ? S_OK : S_FALSE;
}
