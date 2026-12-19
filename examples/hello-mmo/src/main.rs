use hello_mmo::HelloMmoPlugin;
use shardspan_core::BoundingBox3D;
use shardspan_node::{run_node_daemon_with_sim, TickSimulation};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let node_id: u16 = std::env::var("NODE_ID")
        .unwrap_or_else(|_| "1".to_string())
        .parse()?;

    let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
    let mut sim = TickSimulation::new(node_id, bounds);
    sim.add_plugin(Box::new(HelloMmoPlugin));
    sim.init_plugins();

    println!(
        "[Hello MMO Node {node_id}] HelloMmoPlugin registered (module_id=0x{:04X}); starting daemon...",
        hello_mmo::HELLO_MODULE_ID
    );

    run_node_daemon_with_sim(node_id, bounds, sim).await
}
