#ifndef MMO_CLIENT_H
#define MMO_CLIENT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** Opaque client state handle tracking replicated entity positions. */
typedef struct MmoClient MmoClient;

/** 3D position vector with C-compatible layout. */
typedef struct MmoVec3 {
    float x;
    float y;
    float z;
} MmoVec3;

/** Status codes returned by mmo-client-ffi C-ABI functions. */
typedef enum MmoClientStatus {
    MMO_CLIENT_OK = 0,
    MMO_CLIENT_ERR_NULL_POINTER = 1,
    MMO_CLIENT_ERR_INVALID_PACKET = 2,
    MMO_CLIENT_ERR_BUFFER_TOO_SMALL = 3,
    MMO_CLIENT_ERR_ENTITY_NOT_FOUND = 4
} MmoClientStatus;

/** Allocates and returns a new opaque MmoClient handle. */
MmoClient *mmo_client_new(void);

/** Frees an MmoClient handle previously returned by mmo_client_new. Safe on NULL. */
void mmo_client_free(MmoClient *client);

/** Decodes a single 0x4D4D framed ClientPacket and updates client state. */
MmoClientStatus mmo_client_process_packet(
    MmoClient *client,
    const uint8_t *data,
    size_t len
);

/** Encodes a ClientPacket::Movement frame into out_buf and writes its length to *out_len. */
MmoClientStatus mmo_client_encode_movement(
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
size_t mmo_client_entity_count(const MmoClient *client);

/** Copies the tracked position for entity_id into *out_pos. */
MmoClientStatus mmo_client_get_entity_position(
    const MmoClient *client,
    uint64_t entity_id,
    MmoVec3 *out_pos
);

#ifdef __cplusplus
}
#endif

#endif /* MMO_CLIENT_H */
