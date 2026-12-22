/* Synthetic label for the local_text_provider test. No game files required. */
#define VODKA_ENABLE_TEXT
#include "vodka_mod_api.h"

VODKA_EXPORT bool WINAPI vodka_text_v1(void *context, vodka_offer_text_v1 emit) {
    static const uint8_t original[] = "Workshop";
    static const uint8_t replacement[] = "Example garage";
    return emit(context, 0x1234ABCDu,
                original, sizeof original - 1,
                replacement, sizeof replacement - 1);
}
