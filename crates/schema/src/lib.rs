//! Generated Protocol and Schema definitions

#![forbid(unsafe_code)]

#[cfg(feature = "grpc")]
#[allow(clippy::result_large_err, clippy::double_must_use)]
pub mod cluster {
    tonic::include_proto!("mmo.cluster");
}

pub mod bitpack;
pub mod client;
pub mod quantize;

pub use client::{
    ClientCodecError, ClientPacket, Opcode, HEADER_SIZE, MAX_PACKET_PAYLOAD_SIZE, PACKET_MAGIC,
    PROTOCOL_VERSION,
};

#[cfg(all(test, feature = "grpc"))]
mod tests {
    use super::cluster::*;

    #[test]
    fn test_cluster_director_messages() {
        let req = RegisterNodeRequest {
            node_id: 1,
            listen_addr: "127.0.0.1:50051".to_string(),
            bounds: Some(BoundingBox {
                min: Some(Vector3 {
                    x: -100.0,
                    y: -100.0,
                    z: -100.0,
                }),
                max: Some(Vector3 {
                    x: 100.0,
                    y: 100.0,
                    z: 100.0,
                }),
            }),
        };
        assert_eq!(req.node_id, 1);
        assert_eq!(req.listen_addr, "127.0.0.1:50051");

        let resp = RegisterNodeResponse {
            success: true,
            message: "Node registered".to_string(),
            assigned_node_id: 1,
            topology_epoch: 1,
        };
        assert!(resp.success);
        assert_eq!(resp.topology_epoch, 1);

        let hb = HeartbeatRequest {
            node_id: 1,
            tick_rate: 20.0,
            entity_count: 150,
            cpu_percent: 12.5,
            memory_bytes: 1024 * 1024 * 64,
            timestamp: 1700000000,
            tick_duration_ms: 12.5,
            entity_centroid: Some(Vector3 {
                x: 10.0,
                y: 0.0,
                z: -5.0,
            }),
        };
        assert_eq!(hb.entity_count, 150);
        assert_eq!(hb.tick_duration_ms, 12.5);

        let split = SplitReportRequest {
            node_id: 1,
            original_bounds: Some(BoundingBox {
                min: Some(Vector3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                }),
                max: Some(Vector3 {
                    x: 100.0,
                    y: 100.0,
                    z: 100.0,
                }),
            }),
            child_bounds: vec![BoundingBox {
                min: Some(Vector3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                }),
                max: Some(Vector3 {
                    x: 50.0,
                    y: 50.0,
                    z: 50.0,
                }),
            }],
            total_entities: 300,
        };
        assert_eq!(split.total_entities, 300);
        assert_eq!(split.child_bounds.len(), 1);
    }

    #[test]
    fn test_cluster_node_messages() {
        let cmd = RemoteCommandRequest {
            guid: 42,
            action_id: 1,
            payload: vec![1, 2, 3],
            source_node_id: 1,
            target_node_id: 2,
        };
        assert_eq!(cmd.guid, 42);
        assert_eq!(cmd.action_id, 1);

        let ghost_sync = GhostSyncRequest {
            source_node_id: 1,
            ghosts: vec![GhostEntity {
                guid: 100,
                position: Some(Vector3 {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                }),
                velocity: Some(Vector3 {
                    x: 0.1,
                    y: 0.0,
                    z: 0.0,
                }),
                yaw: 1.0,
                pitch: 0.0,
                component_data: vec![],
                last_tick: 50,
            }],
            tick: 50,
        };
        assert_eq!(ghost_sync.ghosts.len(), 1);
    }

    #[test]
    fn test_cluster_migration_and_gateway_messages() {
        let req = MigrateEntityRequest {
            guid: 12345,
            source_node_id: 1,
            target_node_id: 2,
            position: Some(Vector3 {
                x: 10.0,
                y: 20.0,
                z: 30.0,
            }),
            velocity: Some(Vector3 {
                x: 0.5,
                y: 0.0,
                z: 0.0,
            }),
            yaw: 1.57,
            pitch: 0.0,
            last_sequence: 42,
            session_id: 999,
            components: vec![SerializedComponent {
                component_id: 1,
                data: vec![1, 2, 3, 4],
            }],
            topology_epoch: 2,
            last_migration_tick: 100,
        };
        assert_eq!(req.guid, 12345);
        assert_eq!(req.components.len(), 1);
        assert_eq!(req.last_migration_tick, 100);

        let resp = MigrateEntityResponse {
            success: true,
            error_code: 0,
            error_message: String::new(),
            acknowledged_guid: 12345,
        };
        assert!(resp.success);
        assert_eq!(resp.acknowledged_guid, 12345);

        let route_req = RouteUpdateRequest {
            guid: 12345,
            session_id: 999,
            node_address: "127.0.0.1:50052".to_string(),
        };
        assert_eq!(route_req.node_address, "127.0.0.1:50052");

        let route_resp = RouteUpdateResponse {
            success: true,
            error_message: String::new(),
        };
        assert!(route_resp.success);

        let batch_req = BatchMigrateEntityRequest {
            source_node_id: 1,
            target_node_id: 2,
            topology_epoch: 2,
            entities: vec![req],
        };
        assert_eq!(batch_req.entities.len(), 1);

        let batch_resp = BatchMigrateEntityResponse {
            success: true,
            migrated_count: 1,
            error_message: String::new(),
        };
        assert!(batch_resp.success);
        assert_eq!(batch_resp.migrated_count, 1);

        let batch_route_req = BatchRouteUpdateRequest {
            updates: vec![route_req],
        };
        assert_eq!(batch_route_req.updates.len(), 1);

        let batch_route_resp = BatchRouteUpdateResponse {
            success: true,
            updated_count: 1,
            error_message: String::new(),
        };
        assert!(batch_route_resp.success);
        assert_eq!(batch_route_resp.updated_count, 1);

        let assignment = PartitionAssignment {
            bounds: Some(BoundingBox {
                min: Some(Vector3 {
                    x: -100.0,
                    y: -100.0,
                    z: -100.0,
                }),
                max: Some(Vector3 {
                    x: 100.0,
                    y: 100.0,
                    z: 100.0,
                }),
            }),
            node_id: 1,
            node_address: "mmo-node-0.mmo-node:50052".to_string(),
        };

        let hb_resp = HeartbeatResponse {
            acknowledged: true,
            should_split: false,
            topology_epoch: 2,
            partitions: vec![assignment.clone()],
        };
        assert_eq!(hb_resp.partitions.len(), 1);

        let split_resp = SplitReportResponse {
            acknowledged: true,
            assigned_node_ids: vec![1, 2],
            topology_epoch: 2,
            assigned_node_addresses: vec![
                "mmo-node-0.mmo-node:50052".to_string(),
                "mmo-node-1.mmo-node:50052".to_string(),
            ],
            partitions: vec![assignment.clone()],
        };
        assert_eq!(split_resp.assigned_node_addresses.len(), 2);

        let gw_hb_resp = GatewayHeartbeatResponse {
            acknowledged: true,
            should_drain: false,
            topology_epoch: 2,
            partitions: vec![assignment],
        };
        assert_eq!(gw_hb_resp.topology_epoch, 2);
        assert_eq!(gw_hb_resp.partitions.len(), 1);
    }
}
