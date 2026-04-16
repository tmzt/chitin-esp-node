#include "audio_capture.h"
#include "esp_log.h"

#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wdeprecated-enum-enum-conversion"
#include "bsp/esp-box-3.h"
#pragma GCC diagnostic pop

#include "esp_codec_dev.h"

static const char *TAG = "audio";
static esp_codec_dev_handle_t mic_dev = nullptr;

int audio_capture_init(void)
{
    // Initialize I2S bus (shared by speaker + mic)
    esp_err_t ret = bsp_audio_init(NULL); // NULL = default: mono, duplex, 16bit, 22050Hz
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

    ESP_LOGI(TAG, "Microphone ready (16kHz mono 16-bit)");
    return 0;
}

int audio_capture_read(int16_t *buf, int num_samples)
{
    if (!mic_dev) return -1;

    int bytes = num_samples * sizeof(int16_t);
    esp_err_t ret = esp_codec_dev_read(mic_dev, buf, bytes);
    if (ret != ESP_OK) {
        return -1;
    }
    return num_samples;
}
