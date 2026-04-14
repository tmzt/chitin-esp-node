# Top-level ESP-IDF project CMakeLists.txt for chitin-esp-node
cmake_minimum_required(VERSION 3.16)

# Set extra component directories before including project.cmake
set(EXTRA_COMPONENT_DIRS "${CMAKE_CURRENT_SOURCE_DIR}/components")

include($ENV{IDF_PATH}/tools/cmake/project.cmake)

project(chitin-esp-node)
