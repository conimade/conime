cmake_minimum_required(VERSION 3.22.1)
if(POLICY CMP0091)
    cmake_policy(SET CMP0091 NEW)
endif()
project(conime_windows LANGUAGES CXX)

# Link the MSVC runtime statically so the IME DLL has no VC redistributable
# dependency in host processes.
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")

if(NOT WIN32)
    message(FATAL_ERROR "The Conime Windows IME can only be built on Windows.")
endif()

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(CONIME_BIN_DIR "${CMAKE_BINARY_DIR}/bin")
foreach(config DEBUG RELEASE RELWITHDEBINFO MINSIZEREL)
    set(CMAKE_RUNTIME_OUTPUT_DIRECTORY_${config} "${CONIME_BIN_DIR}")
    set(CMAKE_LIBRARY_OUTPUT_DIRECTORY_${config} "${CONIME_BIN_DIR}")
    set(CMAKE_ARCHIVE_OUTPUT_DIRECTORY_${config} "${CMAKE_BINARY_DIR}/lib")
endforeach()

set(CONIME_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/..")
set(CONIME_ASSETS_DIR "${CMAKE_CURRENT_SOURCE_DIR}/assets")
set(CONIME_CORE_ASSET "${CONIME_ROOT}/app/src/main/assets/conime_core.bin")

# Reuse the portable C++17 dictionary core from the Android project.
add_library(conime_core STATIC
    "${CONIME_ROOT}/app/src/main/cpp/core.cpp"
)
target_include_directories(conime_core PUBLIC "${CONIME_ROOT}/app/src/main/cpp")
target_compile_features(conime_core PUBLIC cxx_std_17)
target_compile_options(conime_core PRIVATE /O2 /W4 /permissive- /utf-8)

add_library(conime_config STATIC
    src/settings.cpp
)
target_include_directories(conime_config PUBLIC src)
target_compile_definitions(conime_config PUBLIC UNICODE _UNICODE NOMINMAX WIN32_LEAN_AND_MEAN)
target_compile_options(conime_config PRIVATE /O2 /W4 /permissive- /utf-8)
target_link_libraries(conime_config PUBLIC advapi32 user32 shell32)

add_library(conime_engine STATIC
    src/engine.cpp
)
target_include_directories(conime_engine PUBLIC src)
target_compile_definitions(conime_engine PUBLIC UNICODE _UNICODE NOMINMAX WIN32_LEAN_AND_MEAN)
target_compile_options(conime_engine PRIVATE /O2 /W4 /permissive- /utf-8)
target_link_libraries(conime_engine PUBLIC conime_core conime_config advapi32)

# Replaceable implementation DLL. The resident conime_tsf.dll shell loads
# versioned copies of this DLL by name and can swap them without restarting
# host applications.
add_library(conime_tsf_impl SHARED
    src/candidate_window.cpp
    src/virtual_keyboard.cpp
    src/text_service.cpp
    src/impl_entry.cpp
)
target_include_directories(conime_tsf_impl PRIVATE src)
target_compile_definitions(conime_tsf_impl PRIVATE
    UNICODE _UNICODE NOMINMAX WIN32_LEAN_AND_MEAN
    WINVER=0x0A00 _WIN32_WINNT=0x0A00
)
target_compile_options(conime_tsf_impl PRIVATE /O2 /W4 /permissive- /utf-8)
target_link_libraries(conime_tsf_impl PRIVATE
    conime_engine conime_core
    ole32 advapi32 user32 gdi32 shell32
)
set_target_properties(conime_tsf_impl PROPERTIES
    OUTPUT_NAME "conime_tsf_impl"
    PREFIX ""
    SUFFIX ".dll"
)

# Stable TSF/COM shell that is registered with Windows. It owns the TSF sink
# registrations and forwards them to the hot-reloadable implementation DLL.
add_library(conime_tsf SHARED
    src/shell_service.cpp
    src/register.cpp
    src/dllmain.cpp
)
target_include_directories(conime_tsf PRIVATE src)
target_compile_definitions(conime_tsf PRIVATE
    UNICODE _UNICODE NOMINMAX WIN32_LEAN_AND_MEAN
    WINVER=0x0A00 _WIN32_WINNT=0x0A00
)
target_compile_options(conime_tsf PRIVATE /O2 /W4 /permissive- /utf-8)
target_link_libraries(conime_tsf PRIVATE
    conime_config
    ole32 advapi32 user32 shell32
)
# DllGetClassObject and DllCanUnloadNow are predeclared by combaseapi.h.
if(MSVC)
    target_link_options(conime_tsf PRIVATE
        /EXPORT:DllGetClassObject
        /EXPORT:DllCanUnloadNow
    )
endif()
set_target_properties(conime_tsf PROPERTIES
    OUTPUT_NAME "conime_tsf"
    PREFIX ""
    SUFFIX ".dll"
)

add_executable(conime_settings WIN32
    src/settings_app.cpp
)
target_include_directories(conime_settings PRIVATE src)
target_compile_definitions(conime_settings PRIVATE
    UNICODE _UNICODE NOMINMAX WIN32_LEAN_AND_MEAN
    WINVER=0x0A00 _WIN32_WINNT=0x0A00
)
target_compile_options(conime_settings PRIVATE /O2 /W4 /permissive- /utf-8)
target_link_libraries(conime_settings PRIVATE conime_config comctl32 comdlg32 user32 gdi32 advapi32)
set_target_properties(conime_settings PROPERTIES
    OUTPUT_NAME "conime_settings"
    PREFIX ""
    SUFFIX ".exe"
)

add_executable(conime_tray WIN32
    src/tray_app.cpp
)
target_include_directories(conime_tray PRIVATE src)
target_compile_definitions(conime_tray PRIVATE
    UNICODE _UNICODE NOMINMAX WIN32_LEAN_AND_MEAN
    WINVER=0x0A00 _WIN32_WINNT=0x0A00
)
target_compile_options(conime_tray PRIVATE /O2 /W4 /permissive- /utf-8)
target_link_libraries(conime_tray PRIVATE conime_config shell32 user32 gdi32 advapi32)
set_target_properties(conime_tray PROPERTIES
    OUTPUT_NAME "conime_tray"
    PREFIX ""
    SUFFIX ".exe"
)

function(conime_copy_runtime_assets target)
    add_custom_command(TARGET ${target} POST_BUILD
        COMMAND "${CMAKE_COMMAND}" -E copy_if_different
            "${CONIME_ASSETS_DIR}/symbols.txt"
            "$<TARGET_FILE_DIR:${target}>/symbols.txt"
        COMMAND "${CMAKE_COMMAND}" -E copy_if_different
            "${CONIME_CORE_ASSET}"
            "$<TARGET_FILE_DIR:${target}>/conime_core.bin"
        COMMENT "Copying Conime runtime assets next to $<TARGET_FILE_NAME:${target}>"
        VERBATIM
    )
endfunction()

conime_copy_runtime_assets(conime_tsf)

enable_testing()
add_executable(engine_tests tests/engine_tests.cpp src/virtual_keyboard.cpp)
target_compile_definitions(engine_tests PRIVATE UNICODE _UNICODE NOMINMAX)
target_compile_options(engine_tests PRIVATE /O2 /W4 /permissive- /utf-8)
target_link_libraries(engine_tests PRIVATE conime_engine)
conime_copy_runtime_assets(engine_tests)
add_test(NAME engine_tests COMMAND engine_tests "${CONIME_BIN_DIR}")

add_executable(com_smoke tests/com_smoke.cpp)
target_include_directories(com_smoke PRIVATE src)
target_compile_definitions(com_smoke PRIVATE UNICODE _UNICODE NOMINMAX)
target_compile_options(com_smoke PRIVATE /O2 /W4 /permissive- /utf-8)
target_link_libraries(com_smoke PRIVATE ole32)
add_dependencies(com_smoke conime_tsf conime_tsf_impl)
add_test(NAME com_smoke COMMAND com_smoke "$<TARGET_FILE:conime_tsf>")
