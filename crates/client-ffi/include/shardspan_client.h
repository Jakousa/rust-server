#ifndef SHARDSPAN_CLIENT_H
#define SHARDSPAN_CLIENT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** Opaque client state handle tracking replicated entity positions. */
typedef struct ShardspanClient ShardspanClient;

/** 3D position vector with C-compatible layout. */
typedef struct ShardspanVec3 {
    float x;
    float y;
    float z;
} ShardspanVec3;

/** Status codes returned by shardspan-client-ffi C-ABI functions. */
typedef enum ShardspanClientStatus {
    SHARDSPAN_CLIENT_OK = 0,
    SHARDSPAN_CLIENT_ERR_NULL_POINTER = 1,
    SHARDSPAN_CLIENT_ERR_INVALID_PACKET = 2,
    SHARDSPAN_CLIENT_ERR_BUFFER_TOO_SMALL = 3,
    SHARDSPAN_CLIENT_ERR_ENTITY_NOT_FOUND = 4
} ShardspanClientStatus;

/** Allocates and returns a new opaque ShardspanClient handle. */
ShardspanClient *shardspan_client_new(void);

/** Frees a ShardspanClient handle previously returned by shardspan_client_new. Safe on NULL. */
void shardspan_client_free(ShardspanClient *client);

/** Decodes a single 0x4D4D framed ClientPacket and updates client state. */
ShardspanClientStatus shardspan_client_process_packet(
    ShardspanClient *client,
    const uint8_t *data,
    size_t len
);

/** Encodes a ClientPacket::Movement frame into out_buf and writes its length to *out_len. */
ShardspanClientStatus shardspan_client_encode_movement(
    uint64_t entity_id,
    float x,
    float y,
    float z,
    float yaw,
    uint32_t sequence,
    uint8_t *out_buf,
    size_t out_cap,
    size_t *out_len
);

/** Returns the number of tracked entities, or 0 if client is NULL. */
size_t shardspan_client_entity_count(const ShardspanClient *client);

/** Copies the tracked position for entity_id into *out_pos. */
ShardspanClientStatus shardspan_client_get_entity_position(
    const ShardspanClient *client,
    uint64_t entity_id,
    ShardspanVec3 *out_pos
);

#ifdef __cplusplus
}
#endif

#endif /* SHARDSPAN_CLIENT_H */
