# CMake component wrapper for the chitin_core Rust static library.
#
# This component:
# 1. Invokes `cargo build` targeting xtensa-esp32s3-espidf
# 2. Links the resulting .a into the ESP-IDF build
# 3. Exposes the cbindgen-generated C header to other components

idf_component_register(
    INCLUDE_DIRS "include"
)

set(RUST_TARGET "xtensa-esp32s3-espidf")
set(RUST_BUILD_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
set(RUST_LIB_DIR "${RUST_BUILD_DIR}/target/${RUST_TARGET}/release")
set(RUST_LIB "${RUST_LIB_DIR}/libchitin_core.a")

# Build the Rust static library
add_custom_command(
    OUTPUT ${RUST_LIB}
    COMMAND ${CMAKE_COMMAND} -E env --unset=IDF_PATH --unset=ESP_IDF_VERSION --unset=VIRTUAL_ENV
            cargo +esp build --release --target ${RUST_TARGET} -Zbuild-std=std,panic_abort
    WORKING_DIRECTORY ${RUST_BUILD_DIR}
    COMMENT "Building chitin_core Rust library"
    VERBATIM
)

add_custom_target(chitin_core_rust ALL DEPENDS ${RUST_LIB})

# Link the Rust static library into this ESP-IDF component
add_dependencies(${COMPONENT_LIB} chitin_core_rust)
target_link_libraries(${COMPONENT_LIB} INTERFACE ${RUST_LIB})

# Generate the C header via cbindgen
add_custom_command(
    OUTPUT "${CMAKE_CURRENT_SOURCE_DIR}/include/chitin_core.h"
    COMMAND cbindgen --config cbindgen.toml --crate chitin_core --output include/chitin_core.h
    WORKING_DIRECTORY ${RUST_BUILD_DIR}
    DEPENDS
        "${CMAKE_CURRENT_SOURCE_DIR}/src/lib.rs"
        "${CMAKE_CURRENT_SOURCE_DIR}/src/ffi.rs"
    COMMENT "Generating chitin_core.h via cbindgen"
    VERBATIM
)

add_custom_target(chitin_core_header ALL
    DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/include/chitin_core.h"
)
add_dependencies(${COMPONENT_LIB} chitin_core_header)
