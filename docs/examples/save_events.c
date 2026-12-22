/* Windows x64 C17 or C++17. Observe loads, commits and deletions without changing persistent state. */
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

static void WINAPI on_save_event(void *user, const VodkaGameEventV1 *event) {
    const VodkaHostV1 *host = (const VodkaHostV1 *)user;
    if (!event || event->size < sizeof *event) return;
    if (event->kind == VODKA_LOAD_OBSERVED && event->slot_state == VODKA_SLOT_UNKNOWN) {
        report(host, "load unknown");
        return;
    }

    if (event->kind == VODKA_SAVE_DELETED && event->slot_state == VODKA_SLOT_UNKNOWN) {
        report(host, "save history incomplete");
        return;
    }
    const char *prefix;
    if (event->kind == VODKA_LOAD_OBSERVED && event->slot_state == VODKA_SLOT_INFERRED)
        prefix = "inferred ";
    else if (event->kind == VODKA_SAVE_COMMITTED && event->slot_state == VODKA_SLOT_COMMITTED)
        prefix = "committed ";
    else if (event->kind == VODKA_SAVE_DELETED && event->slot_state == VODKA_SLOT_DELETED)
        prefix = "deleted ";
    else
        return;
    if (!event->scope || !event->generation) return;

    /* Eight bytes without a terminator. Copy only for this diagnostic. */
    char message[sizeof "committed SARC0000"];
    size_t length = strlen(prefix);
    memcpy(message, prefix, length);
    memcpy(message + length, event->slot, 8);
    message[length + 8] = 0;
    report(host, message);
}

static void WINAPI on_ready(void *user, uint32_t event) {
    const VodkaHostV1 *host = (const VodkaHostV1 *)user;
    static const uint8_t name[] = "game_events";
    const void *table = NULL;
    if (event != VODKA_READY) return;
    if (host->query(host->context, name, sizeof name - 1, VODKA_ABI_VERSION,
                    sizeof(VodkaGameEventsV1), &table) == VODKA_OK &&
        compatible(table, sizeof(VodkaGameEventsV1))) {
        const VodkaGameEventsV1 *events = (const VodkaGameEventsV1 *)table;
        const uint32_t mask = VODKA_LOAD_OBSERVED | VODKA_SAVE_COMMITTED | VODKA_SAVE_DELETED;
        uint64_t token;
        /* This sample subscribes for the process lifetime. */
        if ((events->capabilities & mask) == mask &&
            events->subscribe(host->context, mask, on_save_event, user, &token) == VODKA_OK)
            return;
    }
    report(host, "save events unavailable");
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
    report(host, "save events unavailable");
    return true;
}
