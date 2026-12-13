/* Profile engine. One caller per handle; all strings UTF-8. */
#pragma once
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct CcEngine CcEngine;
CcEngine* cc_open(const char* profile, const char* options, char* err, size_t err_len);
void cc_close(CcEngine*);
/* Output and error return the full byte count excluding NUL, even if truncated. */
size_t cc_output(CcEngine*, char*, size_t);
size_t cc_error(CcEngine*, char*, size_t);
/* 0 on success; -1 on failure. Read output before the next operation. */
int32_t cc_info(CcEngine*);
int32_t cc_regions(CcEngine*, int32_t width, int32_t height);
/* Top-down BGRA; stride * height bytes accessible during this call. */
int32_t cc_set_frame(CcEngine*, const char* region, const uint8_t*, uint32_t width, uint32_t height, size_t stride);
int32_t cc_step(CcEngine*, double monotonic_seconds);
#ifdef __cplusplus
}
#endif
