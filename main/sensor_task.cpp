// Background sensor polling task for the ESP32-S3-BOX-3 when plugged
// into the ESP32-S3-BOX-3-SENSOR accessory (18650 Li-Ion, 301k/100k
// divider on BAT_MEAS_ADC → GPIO10 / ADC1_CH9).
//
// The task runs once every SAMPLE_PERIOD_MS, averages N consecutive
// ADC reads, converts raw → mV via the curve-fitting calibration, then
// un-dividers to battery voltage and maps to a coarse SoC percent via a
// Li-Ion discharge table. Results are written atomically to
// sensor_state so UI / telemetry can read them without locking.
//
// Only compiled for BOX-3 builds — gated on CHITIN_BOARD_ESP32S3_BOX3.

#include "sensor_task.h"

#if defined(CHITIN_BOARD_ESP32S3_BOX3)

#include "sensor_state.h"

#include <cmath>
#include <cstdio>
#include "esp_log.h"
#include "esp_adc/adc_oneshot.h"
#include "esp_adc/adc_cali.h"
#include "esp_adc/adc_cali_scheme.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

extern "C" {
    void sensor_state_set_vbat(uint32_t mv);
    void sensor_state_set_soc(float pct);
    void sensor_state_set_flags(uint32_t flags);
    void sensor_state_update_flags(uint32_t set, uint32_t clear);
}

static const char *TAG = "sensor";

// ── SENSOR-01 schematic (SCH_ESP32-S3-BOX-3-SENSOR-01_V1.1_20230922) ──
// R15 = 301 kΩ top, R16 = 100 kΩ bottom → VBAT × (100/401) ≈ VBAT × 0.2494.
// Inverse: VBAT_mv = adc_mv * 401 / 100.
#define DIVIDER_NUM 401
#define DIVIDER_DEN 100

#define VBAT_ADC_CHANNEL   ADC_CHANNEL_9   // GPIO10 = ADC1_CH9 on ESP32-S3
#define VBAT_ADC_ATTEN     ADC_ATTEN_DB_12 // ~0-3.1V input range (fits 4.2V * 0.2494 = 1.047V easily)

#define SAMPLE_PERIOD_MS   2000
#define SAMPLES_PER_READ   16

// ── Li-Ion discharge curve (rough 1S lookup) ───────────────────────────
// Pairs of (VBAT_mv, pct). Interpolate linearly between entries.
struct SocPoint { uint16_t mv; uint8_t pct; };
static constexpr SocPoint kLiIonCurve[] = {
    {4200, 100},
    {4100,  90},
    {4000,  80},
    {3900,  70},
    {3800,  55},
    {3700,  40},
    {3600,  25},
    {3500,  12},
    {3400,   5},
    {3200,   1},
    {3000,   0},
};

static float soc_from_mv(uint32_t mv)
{
    if (mv == 0) return NAN;
    if (mv >= kLiIonCurve[0].mv) return 100.0f;
    const size_t N = sizeof(kLiIonCurve) / sizeof(kLiIonCurve[0]);
    if (mv <= kLiIonCurve[N - 1].mv) return 0.0f;
    for (size_t i = 0; i + 1 < N; i++) {
        uint16_t hi_mv = kLiIonCurve[i].mv;
        uint16_t lo_mv = kLiIonCurve[i + 1].mv;
        if (mv <= hi_mv && mv >= lo_mv) {
            float t = (float)(mv - lo_mv) / (float)(hi_mv - lo_mv);
            return kLiIonCurve[i + 1].pct + t * (kLiIonCurve[i].pct - kLiIonCurve[i + 1].pct);
        }
    }
    return NAN;
}

// ── ADC handles (owned by the task) ────────────────────────────────────
static adc_oneshot_unit_handle_t s_adc1 = nullptr;
static adc_cali_handle_t         s_cali = nullptr;

static bool adc_init()
{
    adc_oneshot_unit_init_cfg_t init_cfg = {};
    init_cfg.unit_id = ADC_UNIT_1;
    if (adc_oneshot_new_unit(&init_cfg, &s_adc1) != ESP_OK) return false;

    adc_oneshot_chan_cfg_t chan_cfg = {};
    chan_cfg.atten = VBAT_ADC_ATTEN;
    chan_cfg.bitwidth = ADC_BITWIDTH_DEFAULT;
    if (adc_oneshot_config_channel(s_adc1, VBAT_ADC_CHANNEL, &chan_cfg) != ESP_OK) return false;

    adc_cali_curve_fitting_config_t cali_cfg = {};
    cali_cfg.unit_id = ADC_UNIT_1;
    cali_cfg.chan = VBAT_ADC_CHANNEL;
    cali_cfg.atten = VBAT_ADC_ATTEN;
    cali_cfg.bitwidth = ADC_BITWIDTH_DEFAULT;
    if (adc_cali_create_scheme_curve_fitting(&cali_cfg, &s_cali) != ESP_OK) {
        ESP_LOGW(TAG, "ADC curve-fit cal unavailable — readings may be off");
        s_cali = nullptr;
    }
    return true;
}

// Average N samples, return calibrated mV at the ADC pin (pre-divider).
static uint32_t read_adc_mv()
{
    uint64_t sum_raw = 0;
    for (int i = 0; i < SAMPLES_PER_READ; i++) {
        int raw = 0;
        if (adc_oneshot_read(s_adc1, VBAT_ADC_CHANNEL, &raw) == ESP_OK) {
            sum_raw += (uint32_t)raw;
        }
    }
    int avg_raw = (int)(sum_raw / SAMPLES_PER_READ);
    int mv = 0;
    if (s_cali) {
        adc_cali_raw_to_voltage(s_cali, avg_raw, &mv);
    } else {
        // Fallback: assume 0-3100 mV over 0-4095 codes at 12 dB atten.
        mv = avg_raw * 3100 / 4095;
    }
    return (uint32_t)mv;
}

static void sensor_task(void *)
{
    if (!adc_init()) {
        ESP_LOGE(TAG, "adc init failed — task exiting");
        vTaskDelete(nullptr);
        return;
    }

    uint32_t last_vbat_mv = 0;
    int consecutive_rising = 0;

    for (;;) {
        uint32_t adc_mv  = read_adc_mv();
        uint32_t vbat_mv = adc_mv * DIVIDER_NUM / DIVIDER_DEN;

        // Plausible LiIon in range 2.5–4.3V; outside → probably no cell / bad read.
        bool present = (vbat_mv >= 2500 && vbat_mv <= 4300);

        float soc = present ? soc_from_mv(vbat_mv) : NAN;

        // Charging heuristic: VBAT rising across multiple samples.
        uint32_t set_flags = 0, clear_flags = 0;
        if (present) {
            set_flags |= SENSOR_FLAG_BATTERY_PRESENT;
            if (last_vbat_mv != 0 && (int32_t)vbat_mv - (int32_t)last_vbat_mv > 5) {
                consecutive_rising++;
                if (consecutive_rising >= 2) set_flags |= SENSOR_FLAG_CHARGING;
            } else if ((int32_t)last_vbat_mv - (int32_t)vbat_mv > 5) {
                consecutive_rising = 0;
                clear_flags |= SENSOR_FLAG_CHARGING;
            }
        } else {
            clear_flags |= SENSOR_FLAG_BATTERY_PRESENT | SENSOR_FLAG_CHARGING;
            consecutive_rising = 0;
        }
        last_vbat_mv = vbat_mv;

        sensor_state_set_vbat(vbat_mv);
        sensor_state_set_soc(soc);
        sensor_state_update_flags(set_flags, clear_flags);

        if (present) {
            ESP_LOGD(TAG, "VBAT %u mV (adc %u mV)  SoC %.1f%%  flags=0x%x",
                vbat_mv, adc_mv, (double)soc, (unsigned)sensor_flags());
        }

        vTaskDelay(pdMS_TO_TICKS(SAMPLE_PERIOD_MS));
    }
}

extern "C" void sensor_task_start(void)
{
    static bool started = false;
    if (started) return;
    started = true;
    xTaskCreate(sensor_task, "sensor", 4096, nullptr, 2, nullptr);
    ESP_LOGI(TAG, "sensor task started (VBAT on GPIO10 / ADC1_CH9)");
}

#else // !CHITIN_BOARD_ESP32S3_BOX3

// Other boards — no compatible sensor accessory wired in. Keep the ABI
// so C callers link regardless of CHITIN_BOARD_*.
extern "C" void sensor_task_start(void) {}

#endif
