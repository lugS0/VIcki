/* Standalone plugin. The optional "enabled" boolean defaults to true. */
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

static void WINAPI on_event(void *user, uint32_t event) {
    const VodkaHostV1 *host = (const VodkaHostV1 *)user;
    if (event == VODKA_READY) report(host, "sample ready");
    if (event == VODKA_SHUTDOWN) report(host, "sample shutdown");
}

VODKA_EXPORT bool WINAPI vodka_plugin_init_v1(const VodkaHostV1 *host) {
    static const uint8_t settings_name[] = "settings";
    static const uint8_t lifecycle_name[] = "lifecycle";
    static const uint8_t key[] = "enabled";
    const void *table = NULL;
    if (!compatible(host, sizeof *host)) return false;
    if (host->query(host->context, settings_name, sizeof settings_name - 1,
                    VODKA_ABI_VERSION, sizeof(VodkaSettingsV1), &table) != VODKA_OK ||
        !compatible(table, sizeof(VodkaSettingsV1))) return false;
    const VodkaSettingsV1 *settings = (const VodkaSettingsV1 *)table;
    uint8_t json[5];
    size_t length = 0;
    int32_t status = settings->get(host->context, key, sizeof key - 1, json, sizeof json, &length);
    if (status == VODKA_OK && length == 5 && !memcmp(json, "false", 5)) {
        report(host, "sample disabled");
        return false;
    }
    if (status != VODKA_UNAVAILABLE &&
        (status != VODKA_OK || length != 4 || memcmp(json, "true", 4))) return false;

    table = NULL;
    if (host->query(host->context, lifecycle_name, sizeof lifecycle_name - 1,
                    VODKA_ABI_VERSION, sizeof(VodkaLifecycleV1), &table) != VODKA_OK ||
        !compatible(table, sizeof(VodkaLifecycleV1))) return false;
    const VodkaLifecycleV1 *lifecycle = (const VodkaLifecycleV1 *)table;
    uint64_t token;
    /* The host table remains live through the last event. */
    if (lifecycle->subscribe(host->context, VODKA_READY | VODKA_SHUTDOWN,
                             on_event, (void *)host, &token) != VODKA_OK) return false;
    report(host, "sample initialized");
    return true;
}
