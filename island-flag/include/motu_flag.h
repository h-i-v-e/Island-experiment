#ifndef MOTU_FLAG_H
#define MOTU_FLAG_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define MOTU_FLAG_API_VERSION 1u
#define MOTU_FLAG_REQUEST_LIMIT (16u * 1024u * 1024u)
#define MOTU_FLAG_PAYLOAD_LIMIT (16u * 1024u * 1024u)

enum MotuFlagStatus {
    MOTU_FLAG_OK = 0,
    MOTU_FLAG_INVALID = 1,
    MOTU_FLAG_BAD_OUTPUT = 2,
    MOTU_FLAG_INTERNAL = 3
};

/* Buffers are length-delimited. They have no trailing NUL. */
typedef struct MotuFlagBytes {
    const uint8_t *data;
    size_t len;
} MotuFlagBytes;

/* Check this against MOTU_FLAG_API_VERSION before issuing commands. */
uint32_t GetMotuFlagApiVersion(void);

/*
 * request is a UTF-8 JSON command, e.g. {"op":"generate","request":{"seed":5}}.
 * payload is optional input artwork or design JSON. Pass {NULL, 0} if unused.
 * For {"op":"svg"} or {"op":"png"}, pass the generated design as payload.
 *
 * The caller keeps both inputs valid and unchanged until this call returns.
 * Supply separate writable storage for out, with no outstanding allocation.
 * On success, out holds UTF-8 JSON, SVG or binary PNG depending on the command.
 * On failure, out holds UTF-8 JSON with an "error" message, except when out
 * itself is null or misaligned (MOTU_FLAG_BAD_OUTPUT, nothing written).
 * Independent calls may run concurrently. No inputs are retained.
 */
int32_t RunMotuFlag(MotuFlagBytes request, MotuFlagBytes payload, MotuFlagBytes *out);

/*
 * Release every result, even errors, through the library that allocated it.
 * Do not modify or duplicate an owning descriptor. Release it before unloading
 * the library. Null and already cleared descriptors are safe to pass.
 */
void FreeMotuFlagBytes(MotuFlagBytes *out);

#ifdef __cplusplus
}
#endif
#endif
