# The C++ client of Timesaver. Use it with
#
#     add_subdirectory(path/to/timesaver/cpp timesaver)
#     target_link_libraries(my_program PRIVATE timesaver::client)
#
# and configure with -DTIMESAVER_ENABLE=ON to record. Off (the default), the macros compile to
# nothing and the library is empty.
cmake_minimum_required(VERSION 3.16)
project(timesaver_client LANGUAGES CXX)

option(TIMESAVER_ENABLE "Record with Timesaver (defines ENABLE_TIMESAVER)" OFF)
option(TIMESAVER_BUILD_EXAMPLE "Build the example program" OFF)

find_package(Threads REQUIRED)

add_library(timesaver_client STATIC trace_client.cpp)
add_library(timesaver::client ALIAS timesaver_client)
target_include_directories(timesaver_client PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})
target_compile_features(timesaver_client PUBLIC cxx_std_17)
target_link_libraries(timesaver_client PUBLIC Threads::Threads)
if(TIMESAVER_ENABLE)
    target_compile_definitions(timesaver_client PUBLIC ENABLE_TIMESAVER)
    if(WIN32)
        target_link_libraries(timesaver_client PUBLIC ws2_32)
    endif()
endif()

if(TIMESAVER_BUILD_EXAMPLE)
    add_executable(timesaver_example example.cpp)
    target_link_libraries(timesaver_example PRIVATE timesaver::client)
endif()
