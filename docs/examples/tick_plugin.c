/* Windows x64 C17 or C++17. Listen for two updates, then unsubscribe. */
#define VODKA_ENABLE_HOST
#include "vodka_mod_api.h"
#include <string.h>

static bool compatible(const void *table, size_t minimum) {
    uint32_t prefix[2];
    if (!table) return false;
    memcpy(prefix, table, sizeof prefix);
    return prefix[0] >= minimum && prefix[1] == VODKA_ABI_VERSION;
}

static void report(const VodkaHostV1 *host, const char *message) {
    host->log_utf8(host->context, VODKA_LOG_INFO, (const uint8_t *)message, strlen(message));
}

/* Written only during READY, before the update thread starts. */
static const VodkaGameEventsV1 *events;
static uint64_t tick_token;

static void WINAPI on_tick(void *user, const VodkaGameEventV1 *event) {
    const VodkaHostV1 *host = (const VodkaHostV1 *)user;
    if (!event || event->size < sizeof *event || event->kind != VODKA_TICK) return;
    if (event->sequence == 1) report(host, "tick sample 1");
    if (event->sequence == 2) {
        report(host, "tick sample 2");
        events->unsubscribe(host->context, tick_token);
    }
}

static void WINAPI on_ready(void *user, uint32_t event) {
    const VodkaHostV1 *host = (const VodkaHostV1 *)user;
    static const uint8_t name[] = "game_events";
    const void *table = NULL;
    if (event != VODKA_READY) return;
    if (host->query(host->context, name, sizeof name - 1, VODKA_ABI_VERSION,
                    sizeof(VodkaGameEventsV1), &table) == VODKA_OK &&
        compatible(table, sizeof(VodkaGameEventsV1))) {
        events = (const VodkaGameEventsV1 *)table;
        if ((events->capabilities & VODKA_TICK) &&
            events->subscribe(host->context, VODKA_TICK, on_tick, user, &tick_token) == VODKA_OK)
            return;
    }
    report(host, "tick sample unavailable");
}

VODKA_EXPORT bool WINAPI vodka_plugin_init_v1(const VodkaHostV1 *host) {
    static const uint8_t name[] = "lifecycle";
    const void *table = NULL;
    uint64_t token;
    if (!compatible(host, sizeof *host)) return false;
    if (host->query(host->context, name, sizeof name - 1, VODKA_ABI_VERSION,
                    sizeof(VodkaLifecycleV1), &table) == VODKA_OK &&
        compatible(table, sizeof(VodkaLifecycleV1))) {
        const VodkaLifecycleV1 *lifecycle = (const VodkaLifecycleV1 *)table;
        if (lifecycle->subscribe(host->context, VODKA_READY, on_ready, (void *)host, &token) == VODKA_OK)
            return true;
    }
    report(host, "tick sample unavailable");
    return true;
}
