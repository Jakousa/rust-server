//! MMO Bot Load Test CLI Runner.

use clap::Parser;
use shardspan_loadtest::scenario::ScenarioRunner;
use shardspan_loadtest::swarm::{SwarmConfig, SwarmManager};
use shardspan_loadtest::trajectory::{BehaviorProfile, WorldBounds};
use shardspan_schema::client::Vec3;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(
    name = "shardspan-loadtest",
    about = "Headless Bot Swarm Load Tester for Distributed MMO Engine"
)]
struct Cli {
    /// Path to a declarative scenario manifest JSON file to execute
    #[arg(long)]
    scenario: Option<PathBuf>,

    /// Gateway network address to target
    #[arg(long, env = "GATEWAY_ADDR", default_value = "127.0.0.1:8080")]
    gateway_addr: String,

    /// Number of concurrent virtual bot clients to simulate
    #[arg(short, long, env = "BOT_COUNT", default_value = "100")]
    bots: usize,

    /// Total test duration in seconds
    #[arg(short, long, env = "DURATION_SECS", default_value = "10")]
    duration_secs: u64,

    /// Movement update rate per second (Hz)
    #[arg(long, default_value = "20")]
    tick_rate: u64,

    /// Stagger delay between connection attempts in milliseconds
    #[arg(long, default_value = "5")]
    stagger_ms: u64,

    /// Maximum movement speed (m/s)
    #[arg(long, default_value = "15.0")]
    max_speed: f32,

    /// Bot behavior profile: random, hotspot, or combat
    #[arg(long, env = "BOT_BEHAVIOR", default_value = "random")]
    behavior: String,

    /// Hotspot epicenter X coordinate
    #[arg(long, default_value = "0.0")]
    hotspot_x: f32,

    /// Hotspot epicenter Y coordinate
    #[arg(long, default_value = "0.0")]
    hotspot_y: f32,

    /// Hotspot epicenter Z coordinate
    #[arg(long, default_value = "0.0")]
    hotspot_z: f32,

    /// Hotspot radius in meters
    #[arg(long, default_value = "50.0")]
    hotspot_radius: f32,

    /// Optional explicit authentication token sent by loadtest bots
    #[arg(long, env = "AUTH_TOKEN")]
    auth_token: Option<String>,

    /// Optional HS256 secret used to sign per-bot JWTs when auth-token is not set
    #[arg(long, env = "JWT_SECRET")]
    auth_secret: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();

    let cli = Cli::parse();

    if let Some(ref scenario_path) = cli.scenario {
        println!("============================================================");
        println!("        MMO Engine Declarative Scenario Runner             ");
        println!("============================================================");
        println!("Scenario File : {:?}", scenario_path);
        println!("------------------------------------------------------------");

        match ScenarioRunner::run_from_file(scenario_path).await {
            Ok(report) => {
                println!("\n============================================================");
                println!("                 SCENARIO EXECUTION PASSED                  ");
                println!("============================================================");
                println!("Scenario Name    : {}", report.scenario_name);
                println!("Steps Executed   : {}", report.steps_executed);
                println!("Duration         : {} ms", report.total_duration_ms);
                println!("p50 RTT          : {:.2} ms", report.p50_rtt_ms);
                println!("p99 RTT          : {:.2} ms", report.p99_rtt_ms);
                println!("============================================================");
                return Ok(());
            }
            Err(err) => {
                eprintln!("\n============================================================");
                eprintln!("                 SCENARIO EXECUTION FAILED                  ");
                eprintln!("============================================================");
                eprintln!("Error: {}", err);
                eprintln!("============================================================");
                std::process::exit(1);
            }
        }
    }

    let profile: BehaviorProfile = cli.behavior.parse().unwrap_or(BehaviorProfile::RandomWalk);

    println!("============================================================");
    println!("        MMO Engine Swarm Load Tester Initialized           ");
    println!("============================================================");
    println!("Target Gateway    : {}", cli.gateway_addr);
    println!("Bot Count         : {}", cli.bots);
    println!("Duration          : {} seconds", cli.duration_secs);
    println!("Tick Rate         : {} Hz", cli.tick_rate);
    println!("Max Bot Speed     : {} m/s", cli.max_speed);
    println!("Behavior Profile  : {:?}", profile);
    if profile == BehaviorProfile::HotspotClustering {
        println!(
            "Hotspot Epicenter : ({}, {}, {}) [radius: {}m]",
            cli.hotspot_x, cli.hotspot_y, cli.hotspot_z, cli.hotspot_radius
        );
    }
    println!("------------------------------------------------------------");

    let config = SwarmConfig {
        gateway_addr: cli.gateway_addr,
        bot_count: cli.bots,
        duration: Duration::from_secs(cli.duration_secs),
        tick_rate_hz: cli.tick_rate,
        ping_interval: Duration::from_millis(1000),
        stagger_delay: Duration::from_millis(cli.stagger_ms),
        bounds: WorldBounds::default_arena(),
        max_bot_speed: cli.max_speed,
        profile,
        hotspot_center: Vec3::new(cli.hotspot_x, cli.hotspot_y, cli.hotspot_z),
        hotspot_radius: cli.hotspot_radius,
        auth_token: cli.auth_token,
        auth_secret: cli.auth_secret,
        ..Default::default()
    };

    let manager = SwarmManager::new(config);
    let snapshot = manager.run().await;

    println!("\n============================================================");
    println!("                   LOAD TEST SUMMARY                        ");
    println!("============================================================");
    println!("Duration           : {:.2} s", snapshot.duration_secs);
    println!(
        "Auth Sessions      : {} ({:.1} sessions/s)",
        snapshot.authenticated_sessions, snapshot.auth_throughput_sps
    );
    println!(
        "Packets Sent       : {} ({:.1} pkts/s)",
        snapshot.total_packets_sent, snapshot.send_rate_pps
    );
    println!(
        "Packets Received   : {} ({:.1} pkts/s)",
        snapshot.total_packets_received, snapshot.recv_rate_pps
    );
    println!(
        "Bytes Received     : {} bytes ({:.2} kbps)",
        snapshot.total_bytes_received, snapshot.recv_bandwidth_kbps
    );
    println!("Entity Deltas Recv : {}", snapshot.entity_deltas_received);
    println!("Route Handovers    : {}", snapshot.route_handovers_observed);
    println!("Snapback Rejections: {}", snapshot.snapbacks);
    println!("Connection Errors  : {}", snapshot.connection_errors);
    println!("Auth Failures      : {}", snapshot.auth_failures);
    println!("------------------------------------------------------------");
    println!("Latency (RTT):");
    println!("  Min              : {:.2} ms", snapshot.min_rtt_ms);
    println!("  p50 (Median)     : {:.2} ms", snapshot.p50_rtt_ms);
    println!("  p95              : {:.2} ms", snapshot.p95_rtt_ms);
    println!("  p99              : {:.2} ms", snapshot.p99_rtt_ms);
    println!("  Max              : {:.2} ms", snapshot.max_rtt_ms);
    println!("============================================================");

    Ok(())
}
