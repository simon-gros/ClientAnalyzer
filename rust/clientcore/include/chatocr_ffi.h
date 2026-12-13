/* chatocr - RS3 chat OCR, deduplication and thieving events (Rust, C ABI).
 * Keep in sync with rust/clientcore/src/legacy.rs. */
#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ChatOcr ChatOcr;

/* Running state after a poll. Negative ages mean "never seen". */
typedef struct ChatOcrState {
    uint32_t new_lines;
    uint32_t stuns;
    uint32_t level_ups;
    uint64_t pickpockets;
    uint64_t coins;
    double stun_remaining;         /* seconds */
    double seconds_since_activity; /* last pickpocket/coins/camouflage line */
    double seconds_since_alert;    /* last "target becomes aware" line */
    double ocr_ms;
} ChatOcrState;

/* engine: "ppocr-medium" (default if NULL), "ppocr-small", "ppocr-tiny", "winocr".
 * device: "gpu" (DirectML with CPU fallback; default if NULL) or "cpu".
 * Returns NULL on failure with a reason in err. */
ChatOcr* chatocr_open(const char* engine, const char* device, char* err, size_t err_len);
void chatocr_close(ChatOcr* h);

/* bgra: top-down B,G,R,A rows of `stride` bytes. now: caller's monotonic
 * clock in seconds. New lines are written '\n'-separated to `lines`.
 * Returns 0 on success, -1 on error (reason in err). */
int32_t chatocr_process(ChatOcr* h, const uint8_t* bgra, uint32_t width, uint32_t height, size_t stride,
                        double now, ChatOcrState* out, char* lines, size_t lines_len, char* err, size_t err_len);

#ifdef __cplusplus
}
#endif
