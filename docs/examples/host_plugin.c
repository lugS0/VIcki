/* Standalone plugin. The optional "enabled" boolean defaults to true. */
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

static void WINAPI on_event(void *user, uint32_t event) {
    const VickiHostV1 *host = (const VickiHostV1 *)user;
    if (event == VICKI_READY) report(host, "sample ready");
    if (event == VICKI_SHUTDOWN) report(host, "sample shutdown");
}

VICKI_EXPORT bool WINAPI vicki_plugin_init_v1(const VickiHostV1 *host) {
    static const uint8_t settings_name[] = "settings";
    static const uint8_t lifecycle_name[] = "lifecycle";
    static const uint8_t key[] = "enabled";
    const void *table = NULL;
    if (!compatible(host, sizeof *host)) return false;
    if (host->query(host->context, settings_name, sizeof settings_name - 1,
                    VICKI_ABI_VERSION, sizeof(VickiSettingsV1), &table) != VICKI_OK ||
        !compatible(table, sizeof(VickiSettingsV1))) return false;
    const VickiSettingsV1 *settings = (const VickiSettingsV1 *)table;
    uint8_t json[5];
    size_t length = 0;
    int32_t status = settings->get(host->context, key, sizeof key - 1, json, sizeof json, &length);
    if (status == VICKI_OK && length == 5 && !memcmp(json, "false", 5)) {
        report(host, "sample disabled");
        return false;
    }
    if (status != VICKI_UNAVAILABLE &&
        (status != VICKI_OK || length != 4 || memcmp(json, "true", 4))) return false;

    table = NULL;
    if (host->query(host->context, lifecycle_name, sizeof lifecycle_name - 1,
                    VICKI_ABI_VERSION, sizeof(VickiLifecycleV1), &table) != VICKI_OK ||
        !compatible(table, sizeof(VickiLifecycleV1))) return false;
    const VickiLifecycleV1 *lifecycle = (const VickiLifecycleV1 *)table;
    uint64_t token;
    /* The host table remains live through the last event. */
    if (lifecycle->subscribe(host->context, VICKI_READY | VICKI_SHUTDOWN,
                             on_event, (void *)host, &token) != VICKI_OK) return false;
    report(host, "sample initialized");
    return true;
}
