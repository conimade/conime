#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <msctf.h>
#include <objbase.h>

namespace conime_win {

// ABI version of the private interface between the resident conime_tsf.dll
// shell and the replaceable implementation DLL. Bump this whenever the vtable
// below changes; the shell refuses to load implementation DLLs with another ABI.
constexpr DWORD kConimeImplAbiVersion = 1;

struct IConimeImpl : public IUnknown {
    virtual HRESULT STDMETHODCALLTYPE Activate(ITfThreadMgr* threadMgr,
                                               TfClientId clientId) = 0;
    virtual HRESULT STDMETHODCALLTYPE Deactivate() = 0;
    virtual BOOL STDMETHODCALLTYPE IsComposing() = 0;
    virtual HRESULT STDMETHODCALLTYPE OnSetFocus(BOOL foreground) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnTestKeyDown(ITfContext* context, WPARAM wParam,
                                                    LPARAM lParam, BOOL* eaten) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnTestKeyUp(ITfContext* context, WPARAM wParam,
                                                  LPARAM lParam, BOOL* eaten) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnKeyDown(ITfContext* context, WPARAM wParam,
                                                LPARAM lParam, BOOL* eaten) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnKeyUp(ITfContext* context, WPARAM wParam,
                                              LPARAM lParam, BOOL* eaten) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnPreservedKey(ITfContext* context, REFGUID guid,
                                                     BOOL* eaten) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnInitDocumentMgr(ITfDocumentMgr* documentMgr) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnUninitDocumentMgr(ITfDocumentMgr* documentMgr) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnThreadSetFocus(ITfDocumentMgr* focus,
                                                       ITfDocumentMgr* previous) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnPushContext(ITfContext* context) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnPopContext(ITfContext* context) = 0;
    virtual HRESULT STDMETHODCALLTYPE OnCompositionTerminated(TfEditCookie ec,
                                                              ITfComposition* composition) = 0;
};

using ConimeImplAbiVersionFn = DWORD(STDAPICALLTYPE*)();
using ConimeImplCreateFn = HRESULT(STDAPICALLTYPE*)(IConimeImpl**);
using ConimeImplCanUnloadNowFn = HRESULT(STDAPICALLTYPE*)();

inline constexpr IID kIidConimeImpl = {
    0x9f6d0a1e, 0x2b34, 0x4f36, {0x9f, 0x62, 0x70, 0x46, 0xa7, 0x2d, 0x65, 0x24}};

}  // namespace conime_win
