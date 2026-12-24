/* Windows x64 C17 or C++17. Listen for two updates, then unsubscribe. */
#define VICKI_ENABLE_HOST
#include "vicki_mod_api.h"
#include <string.h>

static bool compatible(const void *table, size_t minimum) {
    uint32_t prefix[2];
    if (!table) return false;
    memcpy(prefix, table, sizeof prefix);
    return prefix[0] >= minimum && prefix[1] == VICKI_ABI_VERSION;
}

static void report(const VickiHostV1 *host, const char *message) {
    host->log_utf8(host->context, VICKI_LOG_INFO, (const uint8_t *)message, strlen(message));
}

/* Written only during READY, before the update thread starts. */
static const VickiGameEventsV1 *events;
static uint64_t tick_token;

static void WINAPI on_tick(void *user, const VickiGameEventV1 *event) {
    const VickiHostV1 *host = (const VickiHostV1 *)user;
    if (!event || event->size < sizeof *event || event->kind != VICKI_TICK) return;
    if (event->sequence == 1) report(host, "tick sample 1");
    if (event->sequence == 2) {
        report(host, "tick sample 2");
        events->unsubscribe(host->context, tick_token);
    }
}

static void WINAPI on_ready(void *user, uint32_t event) {
    const VickiHostV1 *host = (const VickiHostV1 *)user;
    static const uint8_t name[] = "game_events";
    const void *table = NULL;
    if (event != VICKI_READY) return;
    if (host->query(host->context, name, sizeof name - 1, VICKI_ABI_VERSION,
                    sizeof(VickiGameEventsV1), &table) == VICKI_OK &&
        compatible(table, sizeof(VickiGameEventsV1))) {
        events = (const VickiGameEventsV1 *)table;
        if ((events->capabilities & VICKI_TICK) &&
            events->subscribe(host->context, VICKI_TICK, on_tick, user, &tick_token) == VICKI_OK)
            return;
    }
    report(host, "tick sample unavailable");
}

VICKI_EXPORT bool WINAPI vicki_plugin_init_v1(const VickiHostV1 *host) {
    static const uint8_t name[] = "lifecycle";
    const void *table = NULL;
    uint64_t token;
    if (!compatible(host, sizeof *host)) return false;
    if (host->query(host->context, name, sizeof name - 1, VICKI_ABI_VERSION,
                    sizeof(VickiLifecycleV1), &table) == VICKI_OK &&
        compatible(table, sizeof(VickiLifecycleV1))) {
        const VickiLifecycleV1 *lifecycle = (const VickiLifecycleV1 *)table;
        if (lifecycle->subscribe(host->context, VICKI_READY, on_ready, (void *)host, &token) == VICKI_OK)
            return true;
    }
    report(host, "tick sample unavailable");
    return true;
}
