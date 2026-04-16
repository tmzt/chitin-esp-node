#pragma once

// WiFi credentials (override via sdkconfig / menuconfig)
#ifndef WIFI_SSID
#define WIFI_SSID "BetterFNWork"
#endif

#ifndef WIFI_PASSWORD
#define WIFI_PASSWORD "fuckthisshit"
#endif

// DNS server
#ifndef DNS_SERVER
#define DNS_SERVER "8.8.8.8"
#endif

// Concentrator connection
#ifndef CONCENTRATOR_IP
#define CONCENTRATOR_IP "backend.chitin.sh"
#endif

#ifndef CONCENTRATOR_PORT
#define CONCENTRATOR_PORT 51820
#endif

// Ping interval in milliseconds
#ifndef PING_INTERVAL_MS
#define PING_INTERVAL_MS 10000
#endif

// Ping timeout in milliseconds
#ifndef PING_TIMEOUT_MS
#define PING_TIMEOUT_MS 5000
#endif
