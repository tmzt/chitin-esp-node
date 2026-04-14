idf_component_register(
    SRCS "main.cpp" "wifi_station.cpp" "display_ui.cpp"
    INCLUDE_DIRS "."
    REQUIRES esp_wifi esp_event nvs_flash lwip esp_lcd esp_timer chitin_core
)
