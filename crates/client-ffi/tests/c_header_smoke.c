#include "../include/mmo_client.h"

int main(void) {
    MmoClient *client = mmo_client_new();
    uint8_t buf[128];
    size_t out_len = 0;
    MmoVec3 pos = {0.0f, 0.0f, 0.0f};

    MmoClientStatus encode_status = mmo_client_encode_movement(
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

    size_t count = mmo_client_entity_count(client);
    (void)count;

    MmoClientStatus pos_status = mmo_client_get_entity_position(client, 1ULL, &pos);
    (void)pos_status;

    MmoClientStatus pkt_status = mmo_client_process_packet(client, buf, out_len);
    (void)pkt_status;

    mmo_client_free(client);
    return 0;
}
