# The CMake build of one example. Its CMakeLists.txt includes this file before project():
#
#   cmake -B build_tc334 -DTRICORE_GCC=/path/to/bin/tricore-elf-
#   cmake --build build_tc334
#
# The board comes from the name of the build folder, build_tc334 or build_tc375. Another folder needs
# -DBOARD=TC334 or -DBOARD=TC375. NAME_TC334.elf is written next to CMakeLists.txt, with its A2L and DBC
# file, as make does.
#
# Sources and flags come from examples/Makefile, which is asked when CMake configures. It also builds
# the iLLD library, which all examples for a board share. So GNU make is needed with every generator.
#
# Requirements: None
# Plans: 36@plans/20270101_181748_examples-per-board-build.md
# Plans: 33@plans/20270101_182630_examples-sorted-by-board.md

set(EXAMPLES_DIR ${CMAKE_CURRENT_LIST_DIR}/..)
cmake_path(NORMAL_PATH EXAMPLES_DIR)

set(TOOLCHAIN gcc CACHE STRING "Selects mk/toolchain-NAME.mk and cmake/toolchain-NAME.cmake")
if(NOT CMAKE_TOOLCHAIN_FILE)
    set(CMAKE_TOOLCHAIN_FILE ${CMAKE_CURRENT_LIST_DIR}/toolchain-${TOOLCHAIN}.cmake)
endif()

if(NOT BOARD AND CMAKE_BINARY_DIR MATCHES "/build_tc(334|375)$")
    set(BOARD TC${CMAKE_MATCH_1})
endif()
set(BOARD "${BOARD}" CACHE STRING "Board: TC334 or TC375")
if(NOT BOARD MATCHES "^TC(334|375)$")
    message(FATAL_ERROR "No board. Use the build folder build_tc334 or build_tc375, or set -DBOARD=TC334 or -DBOARD=TC375")
endif()

# The folder of a kit has examples for this kit alone.
if(CMAKE_SOURCE_DIR MATCHES "/KIT_A2G_(TC[0-9]+)_LITE/" AND NOT BOARD STREQUAL CMAKE_MATCH_1)
    message(FATAL_ERROR "This example is only for the ${CMAKE_MATCH_1}")
endif()

# Adds the program of the folder, which has the name of the project.
function(add_example)
    find_program(GNU_MAKE NAMES gmake make REQUIRED)
    find_program(PYTHON NAMES python3 python REQUIRED)
    mark_as_advanced(GNU_MAKE PYTHON)
    set(goal ${PROJECT_NAME})
    if(NOT BOARD STREQUAL TC375)
        string(APPEND goal _${BOARD})
    endif()

    # Without the variables of a make that runs CMake: its jobs and goals are not meant for this one.
    set(make ${CMAKE_COMMAND} -E env --unset=MAKEFLAGS --unset=MAKELEVEL --unset=MFLAGS
        ${GNU_MAKE} --no-print-directory -C ${EXAMPLES_DIR} TRICORE_GCC=${TRICORE_GCC} TOOLCHAIN=${TOOLCHAIN})
    set(description ${CMAKE_CURRENT_BINARY_DIR}/example-sources.cmake)
    execute_process(COMMAND ${make} -s describe-${goal} OUTPUT_FILE ${description} COMMAND_ERROR_IS_FATAL ANY)
    include(${description})
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${EXAMPLE_MAKEFILES})

    cmake_host_system_information(RESULT jobs QUERY NUMBER_OF_LOGICAL_CORES)
    add_custom_target(illd COMMAND ${make} -j${jobs} ${EXAMPLE_ILLD_GOAL}
        BYPRODUCTS ${EXAMPLE_ILLD} COMMENT "iLLD library" VERBATIM)

    if(EXAMPLE_GENERATED)
        add_custom_command(OUTPUT ${EXAMPLE_GENERATED} COMMAND ${make} ${EXAMPLE_GENERATED_GOALS}
            DEPENDS ${EXAMPLE_OIL} COMMENT "C files from ${EXAMPLE_OIL}" VERBATIM)
    endif()

    # One string, because CMake would remove the second -idirafter of the flags.
    add_executable(${goal} ${EXAMPLE_SOURCES})
    add_dependencies(${goal} illd)
    target_include_directories(${goal} BEFORE PRIVATE ${CMAKE_CURRENT_BINARY_DIR})
    target_compile_options(${goal} PRIVATE "SHELL:${EXAMPLE_FLAGS}")
    target_link_options(${goal} PRIVATE "SHELL:${EXAMPLE_LINK_FLAGS}" "SHELL:-T ${EXAMPLE_LINKER_SCRIPT}"
        -Wl,-Map=${CMAKE_CURRENT_BINARY_DIR}/${EXAMPLE_OUTPUT}.map)
    target_link_libraries(${goal} PRIVATE -Wl,--whole-archive ${EXAMPLE_ILLD} -Wl,--no-whole-archive
        ${EXAMPLE_LINK_LIBRARIES})
    set_target_properties(${goal} PROPERTIES OUTPUT_NAME ${EXAMPLE_OUTPUT} SUFFIX .elf
        RUNTIME_OUTPUT_DIRECTORY ${CMAKE_CURRENT_SOURCE_DIR}
        LINK_DEPENDS "${EXAMPLE_LINKER_SCRIPT};${EXAMPLE_ILLD}")

    set(stem ${CMAKE_CURRENT_SOURCE_DIR}/${EXAMPLE_OUTPUT})
    if(EXAMPLE_DBC)
        cmake_path(GET EXAMPLE_DBC STEM name)
        set(header ${CMAKE_CURRENT_BINARY_DIR}/${name}_dbc.h)
        set(tool ${EXAMPLES_DIR}tools/dbc_header.py)
        add_custom_command(OUTPUT ${header} ${stem}.dbc
            COMMAND ${PYTHON} ${tool} ${EXAMPLE_DBC} > ${header}
            COMMAND ${CMAKE_COMMAND} -E copy ${EXAMPLE_DBC} ${stem}.dbc
            DEPENDS ${EXAMPLE_DBC} ${tool} VERBATIM)
        target_sources(${goal} PRIVATE ${header})
    endif()
    if(EXAMPLE_A2L)
        set(tool ${EXAMPLES_DIR}tools/a2l_addresses.py)
        add_custom_command(OUTPUT ${stem}.a2l
            COMMAND ${CMAKE_NM} -S $<TARGET_FILE:${goal}> > ${CMAKE_CURRENT_BINARY_DIR}/symbols.txt
            COMMAND ${PYTHON} ${tool} ${EXAMPLE_A2L} < ${CMAKE_CURRENT_BINARY_DIR}/symbols.txt > ${stem}.a2l
            DEPENDS ${goal} ${EXAMPLE_A2L} ${EXAMPLE_AML} ${tool} VERBATIM)
        add_custom_target(a2l ALL DEPENDS ${stem}.a2l)
    endif()
endfunction()
