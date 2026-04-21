// Storage for sensor readings — lock-free, one writer (sensor_task) and
// many readers (UI, telemetry). std::atomic<uint32_t> and
// std::atomic<float> are both lock-free on Xtensa LX7 (32-bit).

#include "sensor_state.h"

#include <atomic>
#include <cmath>

// ── Backing storage ────────────────────────────────────────────────────
// Kept file-local; readers go through the C accessors below.

namespace {
    std::atomic<uint32_t> g_vbat_mv{0};
    std::atomic<float>    g_soc_pct{NAN};
    std::atomic<uint32_t> g_flags{0};
}

// ── Writer API (only called from sensor_task.cpp) ──────────────────────
// Not in the public header — internal linkage between .cpp files via
// extern "C" to avoid C++ mangling making this harder to call from C.

extern "C" void sensor_state_set_vbat(uint32_t mv)
{
    g_vbat_mv.store(mv, std::memory_order_relaxed);
}

extern "C" void sensor_state_set_soc(float pct)
{
    g_soc_pct.store(pct, std::memory_order_relaxed);
}

extern "C" void sensor_state_set_flags(uint32_t flags)
{
    g_flags.store(flags, std::memory_order_relaxed);
}

extern "C" void sensor_state_update_flags(uint32_t set, uint32_t clear)
{
    // Read-modify-write with a small CAS loop — only one writer, so in
    // practice this is a single load + store, but the loop is cheap.
    uint32_t cur = g_flags.load(std::memory_order_relaxed);
    while (!g_flags.compare_exchange_weak(
        cur, (cur | set) & ~clear,
        std::memory_order_relaxed)) {}
}

// ── Reader API (declared in sensor_state.h) ────────────────────────────

extern "C" uint32_t sensor_vbat_mv(void) { return g_vbat_mv.load(std::memory_order_relaxed); }
extern "C" float    sensor_soc_pct(void) { return g_soc_pct.load(std::memory_order_relaxed); }
extern "C" uint32_t sensor_flags(void)   { return g_flags.load(std::memory_order_relaxed); }
