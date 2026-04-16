idf_component_register(
    SRCS "wifi_station.cpp" "display_ui.cpp" "audio_capture.cpp"
    INCLUDE_DIRS "."
    REQUIRES esp_wifi esp_event nvs_flash lwip esp_lcd esp_timer esp_driver_i2s chitin_core
)
