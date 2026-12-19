//! Minimal standalone `GameplayPlugin` example for `shardspan`.
//!
//! Demonstrates how to extend the genre-agnostic MMO substrate without
//! modifying core crates (`shardspan-core`, `shardspan-node`, `shardspan-schema`):
//! - Allocate a unique `module_id` (`HELLO_MODULE_ID = 0x00B0`)
//! - Define a serializable ECS component (`GreetingComponent`) and register its codec
//! - Implement `ModularPacketHandler` (`HelloPacketHandler`) to process client requests
//! - Wire everything into `TickSimulation` via `GameplayPlugin` (`HelloMmoPlugin`)

use shardspan_core::{
    EntityStore, GameplayPlugin, Guid, ModularPacketHandler, PacketHandlerError, PluginContext,
};
use serde::{Deserialize, Serialize};

/// Unique 16-bit module identifier for the `hello-mmo` plugin.
///
/// Checked against existing workspace allocations (`0x0002` Village,
/// `0x0003` Asteroid Mining, `0x00A0` Voxel Terrain).
pub const HELLO_MODULE_ID: u16 = 0x00B0;

/// Sub-opcode for sending a greeting to the simulation node.
pub const SUB_OPCODE_GREET: u16 = 0x0001;

/// Packed `action_id` (`(module_id << 16) | sub_opcode`) used by `InteractionPacket`.
pub const HELLO_GREET_ACTION_ID: u32 = ((HELLO_MODULE_ID as u32) << 16) | (SUB_OPCODE_GREET as u32);

/// Custom ECS component attached to entities that have greeted the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GreetingComponent {
    pub greeting_count: u32,
    pub last_message: String,
}

/// JSON request payload for [`SUB_OPCODE_GREET`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreetRequest {
    pub message: String,
}

/// JSON response payload returned in `InteractionResultPacket::payload`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreetResponse {
    pub greeting_count: u32,
    pub reply: String,
}

/// Handles modular packets addressed to [`HELLO_MODULE_ID`].
pub struct HelloPacketHandler;

impl ModularPacketHandler for HelloPacketHandler {
    fn handle(
        &self,
        entity_guid: Guid,
        sub_opcode: u16,
        payload: &[u8],
        entities: &mut EntityStore,
    ) -> Result<Option<Vec<u8>>, PacketHandlerError> {
        match sub_opcode {
            SUB_OPCODE_GREET => {
                let req: GreetRequest = serde_json::from_slice(payload).map_err(|err| {
                    PacketHandlerError::MalformedPayload {
                        module_id: HELLO_MODULE_ID,
                        message: err.to_string(),
                    }
                })?;

                let entity = entities
                    .get_mut_by_guid(entity_guid)
                    .ok_or(PacketHandlerError::EntityNotFound(entity_guid))?;

                let updated_count =
                    if let Some(comp) = entity.get_component_mut::<GreetingComponent>() {
                        comp.greeting_count += 1;
                        comp.last_message = req.message.clone();
                        comp.greeting_count
                    } else {
                        entity.add_component(GreetingComponent {
                            greeting_count: 1,
                            last_message: req.message.clone(),
                        });
                        1
                    };

                let response = GreetResponse {
                    greeting_count: updated_count,
                    reply: format!("Hello, {}!", req.message),
                };
                let encoded = serde_json::to_vec(&response)
                    .map_err(|err| PacketHandlerError::Custom(err.to_string()))?;

                Ok(Some(encoded))
            }
            unknown => Err(PacketHandlerError::MalformedPayload {
                module_id: HELLO_MODULE_ID,
                message: format!("Unknown sub-opcode 0x{unknown:04X}"),
            }),
        }
    }
}

/// Minimal [`GameplayPlugin`] registering [`GreetingComponent`] and [`HelloPacketHandler`].
pub struct HelloMmoPlugin;

impl GameplayPlugin for HelloMmoPlugin {
    fn id(&self) -> &'static str {
        "hello-mmo"
    }

    fn build(&self, ctx: &mut PluginContext) {
        ctx.codecs.register::<GreetingComponent>("hello_greeting");
        ctx.packets
            .register(HELLO_MODULE_ID, Box::new(HelloPacketHandler));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use shardspan_core::guid::EntityType;
    use shardspan_core::{BoundingBox3D, ComponentStore};
    use shardspan_node::sim::QueuedClientInput;
    use shardspan_node::TickSimulation;
    use shardspan_schema::client::{ClientPacket, InteractionPacket, InteractionType};

    #[test]
    fn plugin_registers_module_and_component_codec() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);
        sim.add_plugin(Box::new(HelloMmoPlugin));
        sim.init_plugins();

        assert!(sim.packets.has_module(HELLO_MODULE_ID));
        assert!(sim.codecs.has_codec("hello_greeting"));
        assert!(sim.codecs.has_type::<GreetingComponent>());

        let original = GreetingComponent {
            greeting_count: 3,
            last_message: "World".to_string(),
        };
        let mut store = ComponentStore::new();
        store.add_component(original.clone());
        let json = sim.codecs.serialize_all(&store);

        let mut restored = ComponentStore::new();
        let count = sim
            .codecs
            .deserialize_into(&json, &mut restored)
            .expect("GreetingComponent codec should deserialize");
        assert_eq!(count, 1);
        assert_eq!(
            restored.get_component::<GreetingComponent>(),
            Some(&original)
        );
    }

    #[test]
    fn tick_simulation_dispatches_hello_packet_and_updates_component() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);
        sim.add_plugin(Box::new(HelloMmoPlugin));
        sim.init_plugins();

        let player_guid = Guid::new(EntityType::Player, 1, 42);
        sim.hydrate_player_session(player_guid, 1001, 1, None, 80.0);

        let payload = serde_json::to_vec(&GreetRequest {
            message: "MMO".to_string(),
        })
        .expect("serialize GreetRequest");

        sim.queue_client_input(QueuedClientInput {
            session_id: 1001,
            entity_guid: player_guid.raw(),
            session_epoch: 1,
            packet: ClientPacket::Interaction(InteractionPacket {
                source_guid: player_guid.raw(),
                target_guid: 0,
                interaction_type: InteractionType::Custom(SUB_OPCODE_GREET as u8),
                action_id: HELLO_GREET_ACTION_ID,
                payload: Bytes::from(payload),
            }),
        })
        .expect("enqueue client input");
        sim.drain_client_inputs();

        let jobs = sim.drain_broadcast_jobs();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].session_id, 1001);
        assert_eq!(jobs[0].packets.len(), 1);

        match &jobs[0].packets[0] {
            ClientPacket::InteractionResult(res) => {
                assert!(res.success);
                assert_eq!(res.action_id, HELLO_GREET_ACTION_ID);
                let resp: GreetResponse =
                    serde_json::from_slice(&res.payload).expect("decode GreetResponse");
                assert_eq!(resp.greeting_count, 1);
                assert_eq!(resp.reply, "Hello, MMO!");
            }
            other => panic!("expected InteractionResult, got {other:?}"),
        }

        let entity = sim
            .entity_store
            .get_by_guid(player_guid)
            .expect("player entity exists");
        let comp = entity
            .get_component::<GreetingComponent>()
            .expect("GreetingComponent attached");
        assert_eq!(comp.greeting_count, 1);
        assert_eq!(comp.last_message, "MMO");
    }

    #[test]
    fn handler_rejects_unknown_sub_opcode_and_missing_entity() {
        let handler = HelloPacketHandler;
        let mut entities = EntityStore::new();
        let missing_guid = Guid::new(EntityType::Player, 1, 999);

        let payload = serde_json::to_vec(&GreetRequest {
            message: "Nobody".to_string(),
        })
        .unwrap();

        let err = handler
            .handle(missing_guid, SUB_OPCODE_GREET, &payload, &mut entities)
            .unwrap_err();
        assert_eq!(err, PacketHandlerError::EntityNotFound(missing_guid));

        let err = handler
            .handle(missing_guid, 0xFFFF, &[], &mut entities)
            .unwrap_err();
        assert!(matches!(
            err,
            PacketHandlerError::MalformedPayload {
                module_id: HELLO_MODULE_ID,
                ..
            }
        ));
    }
}
