#include "audio_capture.h"
#include "esp_log.h"
#include "esp_heap_caps.h"
#include "driver/gpio.h"

#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wdeprecated-enum-enum-conversion"
#include "bsp/esp-box-3.h"
#pragma GCC diagnostic pop

#include "esp_codec_dev.h"
#include "iot_button.h"

#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#include <atomic>
#include <cstring>

static const char *TAG = "audio";
static esp_codec_dev_handle_t mic_dev = nullptr;
static volatile int talk_state = 0;   // capacitive red circle button, 1 = held
static volatile int muted = 0;        // mute toggle, 1 = mic disabled

// ── Recording state — written by capture task, read by UI/Rust ─────────
// One recording at a time. State transitions:
//   Idle → rec_active (start) → drain samples into buffer …
//        → rec_ready  (stop, buffer frozen for Rust)
//        → Idle (release)
//
// Started/stopped from the LVGL task (hold timer + button release), drained
// by the Rust node loop on its next tick.

#define REC_MAX_SAMPLES 80000  // 5 s @ 16 kHz
#define REC_CHUNK       320    // 20 ms @ 16 kHz

static std::atomic<bool> rec_active{false};
static std::atomic<bool> rec_ready{false};
static int16_t *rec_buf = nullptr;            // heap_caps_malloc in init
static volatile int rec_samples = 0;          // producer-written, reader-safe under ready flag

// ── Buttons ────────────────────────────────────────────────────────────

static void talk_press_cb(void *arg, void *data)   { talk_state = 1; }
static void talk_release_cb(void *arg, void *data) { talk_state = 0; }
static void mute_press_cb(void *arg, void *data)
{
    muted = !muted;
    ESP_LOGI(TAG, "Mic %s", muted ? "MUTED" : "unmuted");
}

// ── Background capture task ────────────────────────────────────────────
// Sleeps until rec_active flips true, then reads 20 ms chunks into the
// buffer. Stops when rec_active flips false (button released) and flips
// rec_ready so the next caller can drain.
static void capture_task(void *)
{
    int16_t chunk[REC_CHUNK];
    for (;;) {
        if (!rec_active.load(std::memory_order_acquire)) {
            vTaskDelay(pdMS_TO_TICKS(5));
            continue;
        }
        // Recording active — fill a chunk (blocks ~20 ms waiting for samples).
        int bytes = sizeof(chunk);
        esp_err_t ret = esp_codec_dev_read(mic_dev, chunk, bytes);
        if (ret != ESP_OK) {
            // Codec glitch — retry; leave recording active
            vTaskDelay(pdMS_TO_TICKS(5));
            continue;
        }

        if (rec_samples + REC_CHUNK <= REC_MAX_SAMPLES) {
            memcpy(&rec_buf[rec_samples], chunk, sizeof(chunk));
            rec_samples += REC_CHUNK;
        } // else: buffer full, drop samples until release

        // Re-check the flag after the blocking read. If the button was
        // released during the 20 ms window, finalize now.
        if (!rec_active.load(std::memory_order_acquire)) {
            if (rec_samples > 0) {
                rec_ready.store(true, std::memory_order_release);
                ESP_LOGI(TAG, "capture stop — %d samples (%.2fs)",
                         rec_samples, rec_samples / 16000.0);
            }
        }
    }
}

// ── C API (called from LVGL task + Rust node loop) ─────────────────────

void audio_record_start(void)
{
    if (rec_active.load(std::memory_order_acquire)) {
        ESP_LOGW(TAG, "record start while already active — ignored");
        return;
    }
    if (rec_ready.load(std::memory_order_acquire)) {
        ESP_LOGW(TAG, "record start while buffer pending — ignored");
        return;
    }
    if (muted) {
        ESP_LOGI(TAG, "record start while muted — ignored");
        return;
    }
    rec_samples = 0;
    rec_active.store(true, std::memory_order_release);
    ESP_LOGI(TAG, "capture start");
}

void audio_record_stop(void)
{
    if (!rec_active.load(std::memory_order_acquire)) return;
    rec_active.store(false, std::memory_order_release);
    // capture_task sees the flag, flips rec_ready on its next iteration.
}

const int16_t *audio_record_peek(int *samples_out)
{
    if (!samples_out) return nullptr;
    if (!rec_ready.load(std::memory_order_acquire)) {
        *samples_out = 0;
        return nullptr;
    }
    *samples_out = rec_samples;
    return rec_buf;
}

void audio_record_release(void)
{
    // Clear ready; buffer is reusable for the next start.
    rec_samples = 0;
    rec_ready.store(false, std::memory_order_release);
}

// ── Init / legacy API ──────────────────────────────────────────────────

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

    // Allocate the shared recording buffer from PSRAM (160 KB) —
    // internal DRAM is too tight on BOX-3 after LVGL + WiFi.
    rec_buf = (int16_t *)heap_caps_malloc(REC_MAX_SAMPLES * sizeof(int16_t),
                                          MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    if (!rec_buf) {
        // Fall back to internal RAM — may OOM but better than nothing.
        rec_buf = (int16_t *)heap_caps_malloc(REC_MAX_SAMPLES * sizeof(int16_t), MALLOC_CAP_8BIT);
    }
    if (!rec_buf) {
        ESP_LOGE(TAG, "rec_buf alloc failed (%d KB)", (REC_MAX_SAMPLES * 2) / 1024);
        return -1;
    }

    // Start the background capture task.
    xTaskCreate(capture_task, "audio_cap", 4096, nullptr, 10, nullptr);

    // Initialize buttons (BSP_BUTTON_MAIN = capacitive red circle below screen)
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

    ESP_LOGI(TAG, "Mic ready, capture task armed, %d KB rec buf", (REC_MAX_SAMPLES * 2) / 1024);
    return 0;
}

// Legacy synchronous read — still used for direct single-chunk reads
// (e.g. diagnostic paths). The background capture_task uses it internally.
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
