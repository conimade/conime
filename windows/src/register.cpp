#include <windows.h>
#include <msctf.h>
#include <wrl/client.h>

#include "tsf_guids.h"

#include <string>

using Microsoft::WRL::ComPtr;

namespace conime_win {
namespace {

struct ProfileDefinition {
    LANGID langid;
    const GUID* guid;
    const wchar_t* description;
};

const ProfileDefinition kProfiles[] = {
    {kLangPrc, &kProfileGuidPrc, L"Conime 注音输入法"},
};

// Earlier builds also registered a Taiwanese profile. The output script is
// now a Conime setting, so only one Simplified Chinese profile is registered
// and the legacy profile is removed from machines upgraded from old builds.
const ProfileDefinition kLegacyProfiles[] = {
    {kLangTaiwan, &kProfileGuidTaiwan, L"Conime 注音輸入法"},
};

std::wstring GuidToString(REFGUID guid) {
    wchar_t buffer[64] = {};
    if (StringFromGUID2(guid, buffer, static_cast<int>(std::size(buffer))) == 0) {
        return {};
    }
    return buffer;
}

std::wstring LangIdToKey(LANGID langid) {
    wchar_t buffer[16] = {};
    swprintf_s(buffer, L"0x%08X", static_cast<unsigned int>(langid));
    return buffer;
}

std::wstring ProfileInstallString(const ProfileDefinition& profile) {
    wchar_t langid[16] = {};
    swprintf_s(langid, L"0x%04X", static_cast<unsigned int>(profile.langid));
    return std::wstring(langid) + L":" +
           GuidToString(kClsidConimeTextService) + GuidToString(*profile.guid);
}

bool CallInstallLayoutOrTip(const std::wstring& profileList, DWORD flags) {
    // input.dll is present on every supported Windows version. Adding the
    // profile to the current user's enabled input-method list is what makes
    // it selectable from the language bar / Win+Space; RegisterProfile alone
    // only registers it machine-wide.
    HMODULE input = LoadLibraryW(L"input.dll");
    if (input == nullptr) return false;
    using InstallLayoutOrTipFn = BOOL(WINAPI*)(LPCWSTR, DWORD);
    auto install = reinterpret_cast<InstallLayoutOrTipFn>(
        GetProcAddress(input, "InstallLayoutOrTip"));
    const bool ok = install != nullptr &&
                    install(profileList.c_str(), flags) != FALSE;
    FreeLibrary(input);
    return ok;
}

std::wstring ModulePath() {
    wchar_t buffer[MAX_PATH * 4] = {};
    const DWORD length = GetModuleFileNameW(g_hModule, buffer,
                                            static_cast<DWORD>(std::size(buffer)));
    if (length == 0 || length >= std::size(buffer)) return {};
    return std::wstring(buffer, length);
}

bool SetRegString(HKEY root, const std::wstring& subkey, const wchar_t* name,
                  const std::wstring& value) {
    HKEY key = nullptr;
    if (RegCreateKeyExW(root, subkey.c_str(), 0, nullptr, 0, KEY_WRITE, nullptr, &key,
                        nullptr) != ERROR_SUCCESS) {
        return false;
    }
    const LONG result = RegSetValueExW(
        key, name, 0, REG_SZ,
        reinterpret_cast<const BYTE*>(value.c_str()),
        static_cast<DWORD>((value.size() + 1) * sizeof(wchar_t)));
    RegCloseKey(key);
    return result == ERROR_SUCCESS;
}

bool SetRegDword(HKEY root, const std::wstring& subkey, const wchar_t* name, DWORD value) {
    HKEY key = nullptr;
    if (RegCreateKeyExW(root, subkey.c_str(), 0, nullptr, 0, KEY_WRITE, nullptr, &key,
                        nullptr) != ERROR_SUCCESS) {
        return false;
    }
    const LONG result = RegSetValueExW(key, name, 0, REG_DWORD,
                                       reinterpret_cast<const BYTE*>(&value),
                                       sizeof(value));
    RegCloseKey(key);
    return result == ERROR_SUCCESS;
}

void DeleteKeyTree(HKEY root, const std::wstring& subkey) {
    RegDeleteTreeW(root, subkey.c_str());
}

std::wstring ClsidKey() {
    return L"SOFTWARE\\Classes\\CLSID\\" + GuidToString(kClsidConimeTextService);
}

std::wstring TipKey() {
    return L"SOFTWARE\\Microsoft\\CTF\\TIP\\" +
           GuidToString(kClsidConimeTextService);
}

HRESULT RegisterComKeys(const std::wstring& dllPath) {
    if (dllPath.empty()) return E_FAIL;
    const std::wstring clsidKey = ClsidKey();
    const std::wstring inprocKey = clsidKey + L"\\InprocServer32";
    if (!SetRegString(HKEY_LOCAL_MACHINE, clsidKey, nullptr,
                      L"Conime Zhuyin Text Service") ||
        !SetRegString(HKEY_LOCAL_MACHINE, inprocKey, nullptr, dllPath) ||
        !SetRegString(HKEY_LOCAL_MACHINE, inprocKey, L"ThreadingModel", L"Apartment")) {
        DeleteKeyTree(HKEY_LOCAL_MACHINE, clsidKey);
        return E_FAIL;
    }
    return S_OK;
}

std::wstring ProfileUserValueName(const ProfileDefinition& profile) {
    wchar_t langid[16] = {};
    swprintf_s(langid, L"%04X", static_cast<unsigned int>(profile.langid));
    return std::wstring(langid) + L":" + GuidToString(kClsidConimeTextService) +
           GuidToString(*profile.guid);
}

void DeleteUserProfileValue(const std::wstring& valueName) {
    HKEY languages = nullptr;
    if (RegOpenKeyExW(HKEY_CURRENT_USER,
                      L"Control Panel\\International\\User Profile", 0,
                      KEY_READ, &languages) != ERROR_SUCCESS) {
        return;
    }
    for (DWORD index = 0;; ++index) {
        wchar_t subkey[128] = {};
        DWORD length = static_cast<DWORD>(std::size(subkey));
        if (RegEnumKeyExW(languages, index, subkey, &length, nullptr, nullptr,
                          nullptr, nullptr) != ERROR_SUCCESS) {
            break;
        }
        const std::wstring languageKey =
            std::wstring(L"Control Panel\\International\\User Profile\\") + subkey;
        HKEY language = nullptr;
        if (RegOpenKeyExW(HKEY_CURRENT_USER, languageKey.c_str(), 0, KEY_SET_VALUE,
                          &language) == ERROR_SUCCESS) {
            RegDeleteValueW(language, valueName.c_str());
            RegCloseKey(language);
        }
    }
    RegCloseKey(languages);
}

void RemoveLegacyUserProfiles() {
    const std::wstring tipKey = TipKey();
    for (const ProfileDefinition& profile : kLegacyProfiles) {
        CallInstallLayoutOrTip(ProfileInstallString(profile), 0x00000001);
        // InstallLayoutOrTip can refuse after the machine profile is already
        // gone; drop the user's language-list entry directly as well.
        DeleteUserProfileValue(ProfileUserValueName(profile));
        DeleteKeyTree(HKEY_CURRENT_USER,
                      tipKey + L"\\LanguageProfile\\" + LangIdToKey(profile.langid));
    }
}

void RemoveLegacyMachineProfiles(ITfInputProcessorProfiles* profiles,
                                 ITfInputProcessorProfileMgr* profileMgr) {
    const std::wstring tipKey = TipKey();
    for (const ProfileDefinition& profile : kLegacyProfiles) {
        if (profileMgr != nullptr) {
            profileMgr->UnregisterProfile(kClsidConimeTextService, profile.langid,
                                          *profile.guid, 0);
        }
        if (profiles != nullptr) {
            profiles->RemoveLanguageProfile(kClsidConimeTextService, profile.langid,
                                            *profile.guid);
        }
        DeleteKeyTree(HKEY_LOCAL_MACHINE,
                      tipKey + L"\\LanguageProfile\\" + LangIdToKey(profile.langid));
    }
}

HRESULT RegisterUserProfiles() {
    // Add the profiles to the current user's language input list. This is a
    // per-user operation and must run in the user's context, not as SYSTEM.
    // InstallLayoutOrTip refreshes per-user CTF state and can clear enabled
    // flags, so enable the profiles afterwards.
    RemoveLegacyUserProfiles();
    for (const ProfileDefinition& profile : kProfiles) {
        CallInstallLayoutOrTip(ProfileInstallString(profile), 0);
    }
    ComPtr<ITfInputProcessorProfiles> profiles;
    const HRESULT hr = CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr,
                                        CLSCTX_INPROC_SERVER,
                                        IID_PPV_ARGS(&profiles));
    if (FAILED(hr) || profiles == nullptr) return FAILED(hr) ? hr : E_FAIL;
    const std::wstring tipKey = TipKey();
    for (const ProfileDefinition& profile : kProfiles) {
        profiles->EnableLanguageProfile(kClsidConimeTextService, profile.langid,
                                        *profile.guid, TRUE);
        const std::wstring profileKey =
            tipKey + L"\\LanguageProfile\\" + LangIdToKey(profile.langid) +
            L"\\" + GuidToString(*profile.guid);
        SetRegDword(HKEY_CURRENT_USER, profileKey, L"Enable", 1);
    }
    return S_OK;
}

HRESULT UnregisterUserProfiles() {
    for (const ProfileDefinition& profile : kProfiles) {
        CallInstallLayoutOrTip(ProfileInstallString(profile), 0x00000001);
    }
    for (const ProfileDefinition& profile : kLegacyProfiles) {
        CallInstallLayoutOrTip(ProfileInstallString(profile), 0x00000001);
    }
    DeleteKeyTree(HKEY_CURRENT_USER, TipKey());
    return S_OK;
}

HRESULT RegisterTsfProfiles(const std::wstring& iconPath) {
    ComPtr<ITfInputProcessorProfiles> profiles;
    HRESULT hr = CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr,
                                  CLSCTX_INPROC_SERVER,
                                  IID_PPV_ARGS(&profiles));
    if (FAILED(hr) || profiles == nullptr) return FAILED(hr) ? hr : E_FAIL;

    hr = profiles->Register(kClsidConimeTextService);
    if (FAILED(hr)) return hr;

    ComPtr<ITfCategoryMgr> categoryMgr;
    hr = CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER,
                          IID_PPV_ARGS(&categoryMgr));
    if (SUCCEEDED(hr) && categoryMgr != nullptr) {
        categoryMgr->RegisterCategory(kClsidConimeTextService,
                                      GUID_TFCAT_TIP_KEYBOARD,
                                      kClsidConimeTextService);
    }

    ComPtr<ITfInputProcessorProfileMgr> profileMgr;
    hr = CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER,
                          IID_PPV_ARGS(&profileMgr));
    const bool hasProfileMgr = SUCCEEDED(hr) && profileMgr != nullptr;

    for (const ProfileDefinition& profile : kProfiles) {
        bool registered = false;
        if (hasProfileMgr) {
            const HRESULT profileHr = profileMgr->RegisterProfile(
                kClsidConimeTextService, profile.langid, *profile.guid,
                profile.description, static_cast<ULONG>(wcslen(profile.description)),
                iconPath.c_str(), static_cast<ULONG>(iconPath.size()), 0,
                nullptr, 0, FALSE, 0);
            registered = SUCCEEDED(profileHr);
        }
        if (!registered) {
            const HRESULT legacyHr = profiles->AddLanguageProfile(
                kClsidConimeTextService, profile.langid, *profile.guid,
                profile.description, static_cast<ULONG>(wcslen(profile.description)),
                iconPath.c_str(), static_cast<ULONG>(iconPath.size()), 0);
            registered = SUCCEEDED(legacyHr);
        }
        if (!registered) return E_FAIL;
    }

    // Keep the profile registry values explicit as well; this mirrors what
    // RegisterProfile writes and keeps older TSF builds happy.
    const std::wstring tipKey = TipKey();
    SetRegDword(HKEY_LOCAL_MACHINE, tipKey, L"Enable", 1);
    for (const ProfileDefinition& profile : kProfiles) {
        const std::wstring profileKey =
            tipKey + L"\\LanguageProfile\\" + LangIdToKey(profile.langid) +
            L"\\" + GuidToString(*profile.guid);
        SetRegString(HKEY_LOCAL_MACHINE, profileKey, L"Description",
                     profile.description);
        SetRegDword(HKEY_LOCAL_MACHINE, profileKey, L"Enable", 1);
    }
    RemoveLegacyMachineProfiles(profiles.Get(), hasProfileMgr ? profileMgr.Get() : nullptr);
    return S_OK;
}

HRESULT UnregisterTsfProfiles() {
    ComPtr<ITfInputProcessorProfiles> profiles;
    CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr,
                     CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&profiles));

    ComPtr<ITfInputProcessorProfileMgr> profileMgr;
    const bool hasProfileMgr =
        SUCCEEDED(CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr,
                                   CLSCTX_INPROC_SERVER,
                                   IID_PPV_ARGS(&profileMgr))) &&
        profileMgr != nullptr;
    for (const ProfileDefinition& profile : kProfiles) {
        if (hasProfileMgr) {
            profileMgr->UnregisterProfile(kClsidConimeTextService, profile.langid,
                                          *profile.guid, 0);
        } else if (profiles != nullptr) {
            profiles->RemoveLanguageProfile(kClsidConimeTextService, profile.langid,
                                            *profile.guid);
        }
    }
    RemoveLegacyMachineProfiles(profiles.Get(), hasProfileMgr ? profileMgr.Get() : nullptr);

    ComPtr<ITfCategoryMgr> categoryMgr;
    if (SUCCEEDED(CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER,
                                   IID_PPV_ARGS(&categoryMgr))) &&
        categoryMgr != nullptr) {
        categoryMgr->UnregisterCategory(kClsidConimeTextService,
                                        GUID_TFCAT_TIP_KEYBOARD,
                                        kClsidConimeTextService);
    }

    if (profiles != nullptr) {
        profiles->Unregister(kClsidConimeTextService);
    }
    return S_OK;
}

}  // namespace
}  // namespace conime_win

extern "C" __declspec(dllexport) HRESULT STDAPICALLTYPE DllRegisterServer(void) {
    using namespace conime_win;
    const std::wstring modulePath = ModulePath();
    if (modulePath.empty()) return E_FAIL;

    const HRESULT initHr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    const bool shouldUninitialize = SUCCEEDED(initHr);

    HRESULT hr = RegisterComKeys(modulePath);
    if (SUCCEEDED(hr)) {
        hr = RegisterTsfProfiles(modulePath);
        if (FAILED(hr)) {
            UnregisterTsfProfiles();
            DeleteKeyTree(HKEY_LOCAL_MACHINE, TipKey());
            DeleteKeyTree(HKEY_LOCAL_MACHINE, ClsidKey());
        }
    }
    if (shouldUninitialize) CoUninitialize();
    return hr;
}

extern "C" __declspec(dllexport) HRESULT STDAPICALLTYPE DllUnregisterServer(void) {
    using namespace conime_win;
    const HRESULT initHr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    const bool shouldUninitialize = SUCCEEDED(initHr);

    UnregisterTsfProfiles();
    DeleteKeyTree(HKEY_LOCAL_MACHINE, TipKey());
    DeleteKeyTree(HKEY_LOCAL_MACHINE, ClsidKey());

    if (shouldUninitialize) CoUninitialize();
    return S_OK;
}

extern "C" __declspec(dllexport) HRESULT STDAPICALLTYPE DllInstall(BOOL bInstall,
                                                                  PCWSTR pszCmdLine) {
    using namespace conime_win;
    if (pszCmdLine != nullptr && lstrcmpiW(pszCmdLine, L"user") == 0) {
        const HRESULT initHr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
        const bool shouldUninitialize = SUCCEEDED(initHr);
        const HRESULT hr = bInstall ? RegisterUserProfiles()
                                    : UnregisterUserProfiles();
        if (shouldUninitialize) CoUninitialize();
        return hr;
    }
    return bInstall ? DllRegisterServer() : DllUnregisterServer();
}
