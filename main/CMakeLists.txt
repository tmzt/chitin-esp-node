idf_component_register(
    SRCS "wifi_station.cpp" "display_ui.cpp" "audio_capture.cpp"
         "sensor_state.cpp" "sensor_task.cpp"
    INCLUDE_DIRS "."
    REQUIRES esp_wifi esp_event nvs_flash lwip esp_lcd esp_timer esp_driver_i2s
             esp_adc chitin_core
)

# Per-board compile defines derived from the $BOARD env var set by the
# Makefile. Produces two defines for display_ui.cpp etc. to switch on:
#   CHITIN_BOARD_<UPPER_UNDERSCORED>=1   — e.g. CHITIN_BOARD_ESP32S3_BOX3
#   CHITIN_BOARD_NAME="<board>"          — e.g. "esp32s3-box3"
set(CHITIN_BOARD "$ENV{BOARD}")
if(CHITIN_BOARD)
    string(TOUPPER "${CHITIN_BOARD}" _CB_UPPER)
    string(REPLACE "-" "_" _CB_UPPER "${_CB_UPPER}")
    target_compile_definitions(${COMPONENT_LIB} PUBLIC
        "CHITIN_BOARD_${_CB_UPPER}=1"
        "CHITIN_BOARD_NAME=\"${CHITIN_BOARD}\""
    )
    message(STATUS "chitin board: ${CHITIN_BOARD} → CHITIN_BOARD_${_CB_UPPER}")
endif()
