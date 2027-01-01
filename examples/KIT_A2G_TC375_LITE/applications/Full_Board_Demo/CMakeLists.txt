# Builds Full_Board_Demo for one board: cmake -B build_tc334, then cmake --build build_tc334.
cmake_minimum_required(VERSION 3.20)
include(../../../cmake/example.cmake)
project(Full_Board_Demo C)
add_example()
