# CMake component wrapper for the chitin_core Rust static library.
#
# Rust provides app_main via esp-idf-sys binstart. The C++ side
# (display_ui, wifi_station) is a library called from Rust via FFI.

idf_component_register(
    INCLUDE_DIRS "include"
)

# Derive Rust cross-compile target from the IDF chip target.
if(CONFIG_IDF_TARGET_ESP32S3)
    set(RUST_TARGET "xtensa-esp32s3-espidf")
elseif(CONFIG_IDF_TARGET_ESP32)
    set(RUST_TARGET "xtensa-esp32-espidf")
else()
    message(FATAL_ERROR "chitin_core: no Rust target mapping for CONFIG_IDF_TARGET=${CONFIG_IDF_TARGET}")
endif()
set(RUST_BUILD_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
set(RUST_LIB_DIR "${RUST_BUILD_DIR}/target/${RUST_TARGET}/release")
set(RUST_LIB "${RUST_LIB_DIR}/libchitin_core.a")

# Build the Rust static library. Unset every ESP-IDF v6.0 env var that
# idf.sh activated in this shell — esp-idf-sys uses its own vendored v5.4
# in .embuild, and any leaked v6.0 var (notably IDF_PYTHON_ENV_PATH) makes
# the v5.4 python dep check inspect the wrong venv and fail.
#
# Always run cargo — cargo has its own incremental build and is fast when
# nothing changed. Using add_custom_target with BYPRODUCTS instead of the
# output-driven add_custom_command pattern: the latter only re-ran when
# the .a file was missing and silently skipped every Rust source change.
add_custom_target(chitin_core_rust ALL
    COMMAND ${CMAKE_COMMAND} -E env
            --unset=IDF_PATH --unset=ESP_IDF_VERSION --unset=VIRTUAL_ENV
            --unset=IDF_PYTHON_ENV_PATH --unset=IDF_TOOLS_PATH
            --unset=IDF_COMPONENT_LOCAL_STORAGE_URL --unset=ESP_ROM_ELF_DIR
            --unset=OPENOCD_SCRIPTS
            cargo +esp build --release --target ${RUST_TARGET} -Zbuild-std=std,panic_abort
    BYPRODUCTS ${RUST_LIB}
    WORKING_DIRECTORY ${RUST_BUILD_DIR}
    COMMENT "Building chitin_core Rust library"
    VERBATIM
)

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
