cmake_minimum_required(VERSION 3.16)

project(speedpatch_probes LANGUAGES CXX)

set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

add_compile_definitions(UNICODE _UNICODE _CRT_SECURE_NO_WARNINGS)

# Host executable carries the window thread used for WH_GETMESSAGE injection and
# also exports the probe entry points so non-audio calls originate from an .exe.
add_executable(time_probe_host time_probe_host.cpp probe_module.cpp)
target_link_libraries(time_probe_host PRIVATE winmm)

# Test-only DLLs live solely in target/speedpatch-probes and are never packaged.
function(add_probe_module target file_stem)
    add_library(${target} SHARED probe_module.cpp)
    set_target_properties(${target} PROPERTIES
        OUTPUT_NAME "${file_stem}"
        PREFIX ""
        SUFFIX ".dll"
    )
    target_link_libraries(${target} PRIVATE winmm)
endfunction()

add_probe_module(probe_fmod fmod_test)
add_probe_module(probe_xaudio xaudio2_9)
add_probe_module(probe_audioses audioses)
add_probe_module(probe_bass BaSs)
add_probe_module(probe_control game_audio_engine)
