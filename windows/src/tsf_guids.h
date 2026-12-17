#pragma once

#include <guiddef.h>
#include <windows.h>

namespace conime_win {

// COM class identifier of the text service.
inline const CLSID kClsidConimeTextService = {
    0x529d6494, 0x4925, 0x46aa, {0xa9, 0x66, 0xea, 0x9b, 0xd2, 0x25, 0xa7, 0x63}};

// Language profiles: Traditional Chinese (Taiwan) and Simplified Chinese (PRC).
inline const GUID kProfileGuidTaiwan = {
    0x371e2706, 0x9033, 0x47ea, {0xbf, 0x6d, 0x7a, 0x52, 0x0c, 0x29, 0x51, 0xf3}};
inline const GUID kProfileGuidPrc = {
    0x64c62ec6, 0x9a2b, 0x4fc9, {0x8e, 0xee, 0xd3, 0xce, 0x78, 0xae, 0xff, 0xc8}};

constexpr LANGID kLangTaiwan = 0x0404;
constexpr LANGID kLangPrc = 0x0804;

}  // namespace conime_win

extern HINSTANCE g_hModule;

void AddRefServerLock();
void ReleaseServerLock();
