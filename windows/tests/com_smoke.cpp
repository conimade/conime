#include <windows.h>
#include <msctf.h>
#include <objbase.h>

#include "tsf_guids.h"

#include <cstdio>

namespace {

int g_failures = 0;

void Check(bool condition, const char* expression, int line) {
    if (!condition) {
        ++g_failures;
        std::printf("FAIL %s:%d  %s\n", __FILE__, line, expression);
    }
}

#define CHECK(expr) Check((expr), #expr, __LINE__)

using GetClassObjectFn = HRESULT(STDAPICALLTYPE*)(REFCLSID, REFIID, LPVOID*);
using CanUnloadNowFn = HRESULT(STDAPICALLTYPE*)();

}  // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc < 2) {
        std::printf("usage: com_smoke <path-to-conime_tsf.dll>\n");
        return 2;
    }

    HMODULE module = LoadLibraryExW(argv[1], nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (module == nullptr) {
        std::printf("LoadLibraryExW failed: %lu\n", GetLastError());
        return 1;
    }

    auto getClassObject = reinterpret_cast<GetClassObjectFn>(
        GetProcAddress(module, "DllGetClassObject"));
    auto canUnloadNow = reinterpret_cast<CanUnloadNowFn>(
        GetProcAddress(module, "DllCanUnloadNow"));
    CHECK(getClassObject != nullptr);
    CHECK(canUnloadNow != nullptr);
    if (getClassObject == nullptr || canUnloadNow == nullptr) {
        FreeLibrary(module);
        return 1;
    }

    CHECK(canUnloadNow() == S_OK);

    IClassFactory* wrongFactory = nullptr;
    HRESULT hr = getClassObject(IID_IUnknown, IID_IClassFactory,
                                reinterpret_cast<void**>(&wrongFactory));
    CHECK(hr == CLASS_E_CLASSNOTAVAILABLE);
    CHECK(wrongFactory == nullptr);

    IClassFactory* factory = nullptr;
    hr = getClassObject(conime_win::kClsidConimeTextService, IID_IClassFactory,
                        reinterpret_cast<void**>(&factory));
    CHECK(hr == S_OK);
    CHECK(factory != nullptr);
    if (FAILED(hr) || factory == nullptr) {
        FreeLibrary(module);
        return 1;
    }
    CHECK(canUnloadNow() == S_FALSE);

    IUnknown* unknown = nullptr;
    hr = factory->CreateInstance(nullptr, IID_IUnknown, reinterpret_cast<void**>(&unknown));
    CHECK(hr == S_OK);
    CHECK(unknown != nullptr);
    factory->Release();
    factory = nullptr;
    CHECK(unknown != nullptr);
    if (unknown == nullptr) {
        FreeLibrary(module);
        return 1;
    }
    CHECK(canUnloadNow() == S_FALSE);

    const IID interfaces[] = {
        IID_ITfTextInputProcessorEx,
        IID_ITfTextInputProcessor,
        IID_ITfKeyEventSink,
        IID_ITfThreadMgrEventSink,
        IID_ITfCompositionSink,
    };
    for (const IID& iid : interfaces) {
        IUnknown* queried = nullptr;
        hr = unknown->QueryInterface(iid, reinterpret_cast<void**>(&queried));
        CHECK(hr == S_OK);
        CHECK(queried != nullptr);
        if (queried != nullptr) queried->Release();
    }
    IUnknown* editSession = nullptr;
    hr = unknown->QueryInterface(IID_ITfEditSession,
                                 reinterpret_cast<void**>(&editSession));
    CHECK(hr == E_NOINTERFACE);
    CHECK(editSession == nullptr);

    unknown->Release();
    unknown = nullptr;
    CHECK(canUnloadNow() == S_OK);

    CHECK(FreeLibrary(module) != FALSE);

    if (g_failures == 0) {
        std::printf("com_smoke: all checks passed\n");
        return 0;
    }
    std::printf("com_smoke: %d failure(s)\n", g_failures);
    return 1;
}
