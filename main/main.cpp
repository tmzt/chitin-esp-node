#include <cstdio>
#include "esp_log.h"
#include "nvs_flash.h"

#include "node_config.h"
#include "wifi_station.h"
#include "display_ui.h"
#include "chitin_core.h"

static const char *TAG = "chitin-node";

extern "C" void app_main(void)
{
    ESP_LOGI(TAG, "chitin-esp-node starting");

    // Initialize NVS — required for WiFi
    esp_err_t ret = nvs_flash_init();
    if (ret == ESP_ERR_NVS_NO_FREE_PAGES || ret == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        ESP_ERROR_CHECK(nvs_flash_erase());
        ret = nvs_flash_init();
    }
    ESP_ERROR_CHECK(ret);

    // Initialize BSP display and LVGL UI
    ui_init();
    ui_set_wifi_status("Disconnecting");

    // Initialize WiFi and wait for IP
    wifi_station_init();
    ui_set_wifi_status("Connected");

    ESP_LOGI(TAG, "WiFi connected, starting Rust node");

    // Set up FFI callbacks for Rust → C++ UI updates
    UiCallbacks cb = {};
    cb.set_wifi_status = ui_set_wifi_status;
    cb.set_connection_status = ui_set_connection_status;
    cb.update_rtt = ui_update_rtt;
    cb.log = ui_log;

    // Set up node config
    NodeConfig cfg = {};
    cfg.ip = CONCENTRATOR_IP;
    cfg.port = CONCENTRATOR_PORT;
    cfg.ping_interval_ms = PING_INTERVAL_MS;

    // Hand control to Rust — this never returns
    chitin_node_run(&cfg, &cb);
}
