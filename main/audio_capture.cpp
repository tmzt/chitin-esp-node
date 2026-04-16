#include "audio_capture.h"
#include "esp_log.h"
#include "driver/gpio.h"

#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wdeprecated-enum-enum-conversion"
#include "bsp/esp-box-3.h"
#pragma GCC diagnostic pop

#include "esp_codec_dev.h"
#include "iot_button.h"

static const char *TAG = "audio";
static esp_codec_dev_handle_t mic_dev = nullptr;
static volatile int talk_state = 0;   // 1 = red circle held
static volatile int muted = 0;        // 1 = mic disabled

// Talk button (red circle, capacitive)
static void talk_press_cb(void *arg, void *data)
{
    talk_state = 1;
}

static void talk_release_cb(void *arg, void *data)
{
    talk_state = 0;
}

// Mute button (physical, toggle)
static void mute_press_cb(void *arg, void *data)
{
    muted = !muted;
    ESP_LOGI(TAG, "Mic %s", muted ? "MUTED" : "unmuted");
}

int audio_capture_init(void)
{
    // Initialize I2S bus
    esp_err_t ret = bsp_audio_init(NULL);
    if (ret != ESP_OK) {
        ESP_LOGE(TAG, "bsp_audio_init failed: %d", ret);
        return -1;
    }

    // Initialize microphone codec
    mic_dev = bsp_audio_codec_microphone_init();
    if (!mic_dev) {
        ESP_LOGE(TAG, "microphone init failed");
        return -1;
    }

    // Open mic at 16kHz mono 16-bit
    esp_codec_dev_sample_info_t fs = {};
    fs.sample_rate = 16000;
    fs.channel = 1;
    fs.bits_per_sample = 16;
    ret = esp_codec_dev_open(mic_dev, &fs);
    if (ret != ESP_OK) {
        ESP_LOGE(TAG, "mic open failed: %d", ret);
        return -1;
    }

    // Initialize buttons (BSP_BUTTON_MAIN = capacitive red circle below screen)
    // Requires bsp_display_start() to have been called first.
    button_handle_t btns[BSP_BUTTON_NUM];
    int btn_cnt = 0;
    ret = bsp_iot_button_create(btns, &btn_cnt, BSP_BUTTON_NUM);
    if (ret == ESP_OK) {
        if (btn_cnt > BSP_BUTTON_MAIN) {
            iot_button_register_cb(btns[BSP_BUTTON_MAIN], BUTTON_PRESS_DOWN, NULL, talk_press_cb, NULL);
            iot_button_register_cb(btns[BSP_BUTTON_MAIN], BUTTON_PRESS_UP, NULL, talk_release_cb, NULL);
            ESP_LOGI(TAG, "Talk button (capacitive) registered");
        }
        if (btn_cnt > BSP_BUTTON_MUTE) {
            iot_button_register_cb(btns[BSP_BUTTON_MUTE], BUTTON_PRESS_DOWN, NULL, mute_press_cb, NULL);
            ESP_LOGI(TAG, "Mute toggle button registered");
        }
    } else {
        ESP_LOGW(TAG, "Button init: ret=%d cnt=%d", ret, btn_cnt);
    }

    ESP_LOGI(TAG, "Microphone + button ready");
    return 0;
}

int audio_capture_read(int16_t *buf, int num_samples)
{
    if (!mic_dev) return -1;
    int bytes = num_samples * sizeof(int16_t);
    esp_err_t ret = esp_codec_dev_read(mic_dev, buf, bytes);
    if (ret != ESP_OK) return -1;
    return num_samples;
}

int audio_button_pressed(void)
{
    return talk_state && !muted;
}

int audio_is_muted(void)
{
    return muted;
}
