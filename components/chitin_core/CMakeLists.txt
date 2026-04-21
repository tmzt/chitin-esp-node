# CMake component wrapper for the chitin_core Rust static library.
#
# Rust provides app_main via esp-idf-sys binstart. The C++ side
# (display_ui, wifi_station) is a library called from Rust via FFI.

idf_component_register(
    INCLUDE_DIRS "include"
)

set(RUST_TARGET "xtensa-esp32s3-espidf")
set(RUST_BUILD_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
set(RUST_LIB_DIR "${RUST_BUILD_DIR}/target/${RUST_TARGET}/release")
set(RUST_LIB "${RUST_LIB_DIR}/libchitin_core.a")

# Build the Rust static library (unset IDF env to avoid embuild conflicts)
add_custom_command(
    OUTPUT ${RUST_LIB}
    COMMAND ${CMAKE_COMMAND} -E env --unset=IDF_PATH --unset=ESP_IDF_VERSION --unset=VIRTUAL_ENV
            cargo +esp build --release --target ${RUST_TARGET} -Zbuild-std=std,panic_abort
    WORKING_DIRECTORY ${RUST_BUILD_DIR}
    COMMENT "Building chitin_core Rust library"
    VERBATIM
)

add_custom_target(chitin_core_rust ALL DEPENDS ${RUST_LIB})

# Link the Rust static library into this ESP-IDF component.
# Use --whole-archive to ensure binstart's app_main is included,
# and wrap with --start-group/--end-group so circular refs between
# Rust and C++ (Rust calls C++ display, C++ calls nothing in Rust) resolve.
add_dependencies(${COMPONENT_LIB} chitin_core_rust)

# Link Rust lib with --whole-archive (app_main lives here).
# Rust→C++ cross-references need --start-group to resolve circular deps.
target_link_libraries(${COMPONENT_LIB} INTERFACE
    -Wl,--start-group
    -Wl,--whole-archive ${RUST_LIB} -Wl,--no-whole-archive
    $<TARGET_FILE:__idf_main>
    -Wl,--end-group
)
