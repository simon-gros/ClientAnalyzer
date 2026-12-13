cmake_minimum_required(VERSION 3.25)
project(ClientAnalyzer LANGUAGES CXX)

# Latest C++ the toolchain offers. cxx_std_23 maps to /std:c++latest on
# MSVC; /Zc:__cplusplus makes the macro report the real standard.
set(CMAKE_CXX_STANDARD 23)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
if(MSVC)
    add_compile_options(/W4 /permissive- /utf-8 /Zc:__cplusplus)
endif()

# --- capture library ------------------------------------------------------
add_library(capture STATIC
    src/capture/Region.h src/capture/Region.cpp
    src/capture/Frame.h src/capture/Frame.cpp
    src/capture/Backend.h src/capture/ReplayBackend.cpp)
target_include_directories(capture PUBLIC src)
target_compile_features(capture PUBLIC cxx_std_23)
if(WIN32)
    # Windows.Graphics.Capture through C++/WinRT from the Windows SDK.
    target_sources(capture PRIVATE
        src/capture/Window.h src/capture/Window.cpp src/capture/WinBackends.cpp)
    target_compile_definitions(capture PUBLIC NOMINMAX WIN32_LEAN_AND_MEAN)
    if(MSVC)
        target_compile_options(capture PRIVATE /bigobj)
    endif()
    target_link_libraries(capture PUBLIC windowsapp d3d11 dxgi dwmapi)
endif()

# --- pixel readers (no OCR) -------------------------------------------------
add_library(readers STATIC
    src/readers/Pixels.h src/readers/Pixels.cpp
    src/readers/Readers.h src/readers/Readers.cpp)
target_link_libraries(readers PUBLIC capture)

add_executable(ClientCapture tools/ClientCapture.cpp)
target_link_libraries(ClientCapture PRIVATE capture readers)

# --- analyzer --------------------------------------------------------------
add_executable(ClientAnalyzer src/main.cpp src/Scanner.h src/Actions.h include/Types.h src/include/common.h)
target_compile_features(ClientAnalyzer PRIVATE cxx_std_23)
target_include_directories(ClientAnalyzer PRIVATE include src/include)

include(CTest)
if(BUILD_TESTING)
    add_executable(ScannerTests tests/ScannerTests.cpp)
    target_compile_features(ScannerTests PRIVATE cxx_std_23)
    target_include_directories(ScannerTests PRIVATE src)
    add_test(NAME snapshot_fields COMMAND ScannerTests)
    add_test(NAME sample_scan COMMAND ClientAnalyzer)
    set_tests_properties(sample_scan PROPERTIES PASS_REGULAR_EXPRESSION "Player @ 0.*Player @ 3.*Inventory @ 10.*click 120,80")

    add_executable(CaptureTests tests/CaptureTests.cpp)
    target_link_libraries(CaptureTests PRIVATE capture)
    add_test(NAME capture_core COMMAND CaptureTests)

    add_executable(ReaderTests tests/ReaderTests.cpp)
    target_link_libraries(ReaderTests PRIVATE readers)
    add_test(NAME pixel_readers COMMAND ReaderTests)
endif()
