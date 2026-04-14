#pragma once

// WiFi credentials (override via sdkconfig / menuconfig)
#ifndef WIFI_SSID
#define WIFI_SSID "chitin-net"
#endif

#ifndef WIFI_PASSWORD
#define WIFI_PASSWORD "changeme"
#endif

// Concentrator connection
#ifndef CONCENTRATOR_IP
#define CONCENTRATOR_IP "192.168.1.100"
#endif

#ifndef CONCENTRATOR_PORT
#define CONCENTRATOR_PORT 5555
#endif

// Ping interval in milliseconds
#ifndef PING_INTERVAL_MS
#define PING_INTERVAL_MS 10000
#endif

// Ping timeout in milliseconds
#ifndef PING_TIMEOUT_MS
#define PING_TIMEOUT_MS 5000
#endif
