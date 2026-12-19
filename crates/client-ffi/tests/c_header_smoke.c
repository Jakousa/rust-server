#include "../include/shardspan_client.h"

int main(void) {
    ShardspanClient *client = shardspan_client_new();
    uint8_t buf[128];
    size_t out_len = 0;
    ShardspanVec3 pos = {0.0f, 0.0f, 0.0f};

    ShardspanClientStatus encode_status = shardspan_client_encode_movement(
        1ULL,
        1.0f,
        2.0f,
        3.0f,
        0.5f,
        1U,
        buf,
        sizeof(buf),
        &out_len
    );
    (void)encode_status;

    size_t count = shardspan_client_entity_count(client);
    (void)count;

    ShardspanClientStatus pos_status = shardspan_client_get_entity_position(client, 1ULL, &pos);
    (void)pos_status;

    ShardspanClientStatus pkt_status = shardspan_client_process_packet(client, buf, out_len);
    (void)pkt_status;

    shardspan_client_free(client);
    return 0;
}
