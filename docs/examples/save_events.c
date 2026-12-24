/* Windows x64 C17 or C++17. Observe loads, commits and deletions without changing persistent state. */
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

static void WINAPI on_save_event(void *user, const VickiGameEventV1 *event) {
    const VickiHostV1 *host = (const VickiHostV1 *)user;
    if (!event || event->size < sizeof *event) return;
    if (event->kind == VICKI_LOAD_OBSERVED && event->slot_state == VICKI_SLOT_UNKNOWN) {
        report(host, "load unknown");
        return;
    }

    if (event->kind == VICKI_SAVE_DELETED && event->slot_state == VICKI_SLOT_UNKNOWN) {
        report(host, "save history incomplete");
        return;
    }
    const char *prefix;
    if (event->kind == VICKI_LOAD_OBSERVED && event->slot_state == VICKI_SLOT_INFERRED)
        prefix = "inferred ";
    else if (event->kind == VICKI_SAVE_COMMITTED && event->slot_state == VICKI_SLOT_COMMITTED)
        prefix = "committed ";
    else if (event->kind == VICKI_SAVE_DELETED && event->slot_state == VICKI_SLOT_DELETED)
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
    const VickiHostV1 *host = (const VickiHostV1 *)user;
    static const uint8_t name[] = "game_events";
    const void *table = NULL;
    if (event != VICKI_READY) return;
    if (host->query(host->context, name, sizeof name - 1, VICKI_ABI_VERSION,
                    sizeof(VickiGameEventsV1), &table) == VICKI_OK &&
        compatible(table, sizeof(VickiGameEventsV1))) {
        const VickiGameEventsV1 *events = (const VickiGameEventsV1 *)table;
        const uint32_t mask = VICKI_LOAD_OBSERVED | VICKI_SAVE_COMMITTED | VICKI_SAVE_DELETED;
        uint64_t token;
        /* This sample subscribes for the process lifetime. */
        if ((events->capabilities & mask) == mask &&
            events->subscribe(host->context, mask, on_save_event, user, &token) == VICKI_OK)
            return;
    }
    report(host, "save events unavailable");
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
    report(host, "save events unavailable");
    return true;
}
