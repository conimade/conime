cmake_minimum_required(VERSION 3.22.1)
project(conime_core LANGUAGES CXX)

add_library(conime_core SHARED
    core.cpp
    jni.cpp)

target_compile_features(conime_core PRIVATE cxx_std_17)
target_compile_options(conime_core PRIVATE
    -O3
    -fvisibility=hidden
    -fvisibility-inlines-hidden
    -Wall
    -Wextra)

set_target_properties(conime_core PROPERTIES
    CXX_EXTENSIONS OFF)
