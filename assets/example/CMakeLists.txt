cmake_minimum_required(VERSION 3.20)
project(remote_build_smoke LANGUAGES CXX)

add_executable(mac_hello_cpp main.cpp)
target_compile_features(mac_hello_cpp PRIVATE cxx_std_20)
set_target_properties(mac_hello_cpp PROPERTIES CXX_EXTENSIONS OFF)
