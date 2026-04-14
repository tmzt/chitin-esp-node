#pragma once

#ifdef __cplusplus
extern "C" {
#endif

/**
 * Initialize WiFi in STA mode, connect to the configured AP,
 * and block until an IP address is obtained.
 */
void wifi_station_init(void);

#ifdef __cplusplus
}
#endif
