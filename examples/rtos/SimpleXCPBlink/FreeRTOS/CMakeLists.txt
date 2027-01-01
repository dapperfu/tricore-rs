# Builds SimpleXCPBlink with FreeRTOS for one board: cmake -B build_tc334, then cmake --build build_tc334.
cmake_minimum_required(VERSION 3.20)
include(../../../cmake/example.cmake)
project(SimpleXCPBlink_FreeRTOS C)
add_example()
