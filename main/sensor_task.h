#pragma once

#ifdef __cplusplus
extern "C" {
#endif

// Start the background sensor polling task. No-op on builds without a
// battery / SENSOR accessory. Safe to call once from app_main / ui_init
// after the display has been initialized.
void sensor_task_start(void);

#ifdef __cplusplus
} // extern "C"
#endif
