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

# --- chat OCR (Rust, rust/chatocr) -----------------------------------------
# A DLL with a C ABI (chatocr.h), built by Cargo in the crate's own target
# directory. Corrosion was tried first, but it nests Cargo output under the
# CMake build tree, which pushed a dependency's .rlib path past link.exe's
# 260-character limit in this checkout (LNK1104). Always the release
# profile: debug ONNX Runtime inference is unusably slow.
find_program(CARGO cargo REQUIRED HINTS "$ENV{USERPROFILE}/.cargo/bin")
set(CHATOCR_DIR ${CMAKE_CURRENT_SOURCE_DIR}/rust/chatocr)
set(CHATOCR_OUT ${CHATOCR_DIR}/target/release)
add_custom_target(chatocr_cargo
    COMMAND ${CARGO} build --release --lib --manifest-path ${CHATOCR_DIR}/Cargo.toml
    WORKING_DIRECTORY ${CHATOCR_DIR}
    BYPRODUCTS ${CHATOCR_OUT}/chatocr.dll ${CHATOCR_OUT}/chatocr.dll.lib
    USES_TERMINAL VERBATIM)
add_library(chatocr SHARED IMPORTED GLOBAL)
set_target_properties(chatocr PROPERTIES
    IMPORTED_LOCATION ${CHATOCR_OUT}/chatocr.dll
    IMPORTED_IMPLIB ${CHATOCR_OUT}/chatocr.dll.lib
    INTERFACE_INCLUDE_DIRECTORIES ${CHATOCR_DIR}/include)

add_library(chat STATIC src/chat/ChatOcr.h src/chat/ChatOcr.cpp)
target_include_directories(chat PUBLIC src)
target_link_libraries(chat PUBLIC readers chatocr)
add_dependencies(chat chatocr_cargo)

add_executable(ClientCapture tools/ClientCapture.cpp)
target_link_libraries(ClientCapture PRIVATE capture readers chat)
# Runtime DLLs next to the exe: chatocr.dll, plus DirectML.dll, which ONNX
# Runtime's build places beside it (as a link; copy follows it).
add_custom_command(TARGET ClientCapture POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_if_different ${CHATOCR_OUT}/chatocr.dll ${CHATOCR_OUT}/DirectML.dll
            $<TARGET_FILE_DIR:ClientCapture>
    VERBATIM)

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
