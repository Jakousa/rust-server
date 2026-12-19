//! Headless CLI binary for deterministic time-travel replay of recorded tick logs.
//!
//! Loads a JSONL tick log produced by [`shardspan_node::FileTickSink`] (or dumped from
//! [`shardspan_node::RollingRingRecorder`]), replays every tick in a headless
//! [`shardspan_node::TickSimulation`], and exits non-zero if any tick diverges from its
//! recorded canonical `state_hash`.

use std::path::PathBuf;
use std::process::ExitCode;

use shardspan_core::BoundingBox3D;
use shardspan_node::{FileTickSink, ReplayEngine, TickSimulation};

#[derive(Debug, PartialEq)]
struct CliArgs {
    log_path: PathBuf,
    node_id: u16,
    bounds: BoundingBox3D,
    verbose: bool,
}

fn default_bounds() -> BoundingBox3D {
    BoundingBox3D::new((-1000.0, -1000.0, -1000.0), (1000.0, 1000.0, 1000.0))
}

fn parse_bounds(spec: &str) -> Result<BoundingBox3D, String> {
    let parts: Vec<f32> = spec
        .split(',')
        .map(|s| {
            s.trim()
                .parse::<f32>()
                .map_err(|e| format!("invalid bound float '{s}': {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;

    if parts.len() != 6 {
        return Err(format!(
            "expected 6 comma-separated floats (min_x,min_y,min_z,max_x,max_y,max_z), got {}",
            parts.len()
        ));
    }

    Ok(BoundingBox3D::new(
        (parts[0], parts[1], parts[2]),
        (parts[3], parts[4], parts[5]),
    ))
}

fn parse_args<I>(args: I) -> Result<Option<CliArgs>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter();
    let _bin = iter.next();

    let mut log_path: Option<PathBuf> = None;
    let mut node_id: u16 = 1;
    let mut bounds = default_bounds();
    let mut verbose = false;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "-v" | "--verbose" => verbose = true,
            "--node-id" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--node-id requires a u16 argument".to_string())?;
                node_id = val
                    .parse::<u16>()
                    .map_err(|e| format!("invalid --node-id '{val}': {e}"))?;
            }
            "--bounds" => {
                let val = iter.next().ok_or_else(|| {
                    "--bounds requires min_x,min_y,min_z,max_x,max_y,max_z".to_string()
                })?;
                bounds = parse_bounds(&val)?;
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag: {flag}"));
            }
            path => {
                if log_path.is_some() {
                    return Err(format!("unexpected positional argument: {path}"));
                }
                log_path = Some(PathBuf::from(path));
            }
        }
    }

    let log_path = log_path.ok_or_else(|| "missing required <tick-log.jsonl> path".to_string())?;
    Ok(Some(CliArgs {
        log_path,
        node_id,
        bounds,
        verbose,
    }))
}

fn print_usage() {
    eprintln!(
        "Usage: shardspan-replay <tick-log.jsonl> [--node-id <u16>] [--bounds <min_x,min_y,min_z,max_x,max_y,max_z>] [--verbose]"
    );
}

fn run(cli: &CliArgs) -> Result<String, String> {
    let records = FileTickSink::read_records(&cli.log_path).map_err(|e| e.to_string())?;
    if records.is_empty() {
        return Err(format!(
            "tick log '{}' contains 0 records",
            cli.log_path.display()
        ));
    }

    let sim = TickSimulation::new(cli.node_id, cli.bounds);
    let mut engine = ReplayEngine::new(sim);

    if let Some(first) = records.first() {
        if first.tick > 1 {
            engine.sim_mut().tick_counter = first.tick - 1;
        }
    }

    let mut final_hash = 0u64;
    for record in &records {
        let res = engine.replay_tick(record).map_err(|e| e.to_string())?;
        final_hash = res.state_hash;
        if cli.verbose {
            println!(
                "tick={} inputs={} boundary_events={} state_hash=0x{:016x} OK",
                res.tick,
                record.client_inputs.len(),
                record.boundary_events.len(),
                res.state_hash
            );
        }
    }

    let first_tick = records.first().map_or(0, |r| r.tick);
    let last_tick = records.last().map_or(0, |r| r.tick);
    Ok(format!(
        "REPLAY OK: replayed {} ticks ({}..={}), final_state_hash=0x{:016x}",
        records.len(),
        first_tick,
        last_tick,
        final_hash
    ))
}

fn main() -> ExitCode {
    match parse_args(std::env::args()) {
        Ok(None) => {
            print_usage();
            ExitCode::SUCCESS
        }
        Ok(Some(cli)) => match run(&cli) {
            Ok(summary) => {
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("REPLAY FAILED: {err}");
                ExitCode::from(1)
            }
        },
        Err(err) => {
            eprintln!("error: {err}");
            print_usage();
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shardspan_core::{EntityType, Guid};
    use shardspan_node::sim::QueuedClientInput;
    use shardspan_node::BoundaryEvent;
    use shardspan_schema::client::{ClientPacket, MovementPacket, Vec3};

    #[test]
    fn cli_parses_flags_and_positional_path() {
        let parsed = parse_args([
            "shardspan-replay".to_string(),
            "incident.jsonl".to_string(),
            "--node-id".to_string(),
            "7".to_string(),
            "--bounds".to_string(),
            "-50,-50,-50,50,50,50".to_string(),
            "--verbose".to_string(),
        ])
        .expect("valid args")
        .expect("not help");

        assert_eq!(parsed.log_path, PathBuf::from("incident.jsonl"));
        assert_eq!(parsed.node_id, 7);
        assert!(parsed.verbose);
        assert_eq!(parsed.bounds.min, (-50.0, -50.0, -50.0));
        assert_eq!(parsed.bounds.max, (50.0, 50.0, 50.0));
    }

    #[test]
    fn cli_run_verifies_valid_log_and_rejects_tampered_log() {
        let temp = tempfile::NamedTempFile::new().expect("temp file");
        let path = temp.path().to_path_buf();

        let mut sim = TickSimulation::new(1, default_bounds());
        let sink = FileTickSink::create(&path).expect("create sink");
        sim.set_tick_recorder(Some(Box::new(sink)));

        let guid = Guid::new(EntityType::Player, 1, 55);
        for seq in 1..=2 {
            sim.queue_client_input(QueuedClientInput {
                session_id: 1,
                entity_guid: guid.raw(),
                session_epoch: 1,
                packet: ClientPacket::Movement(MovementPacket {
                    entity_id: guid.raw(),
                    position: Vec3 {
                        x: seq as f32 * 0.5,
                        y: 0.0,
                        z: 2.0,
                    },
                    velocity: Vec3 {
                        x: 1.0,
                        y: 0.0,
                        z: 0.0,
                    },
                    yaw: 0.0,
                    pitch: 0.0,
                    timestamp: u64::from(seq) * 50,
                    sequence: seq,
                }),
            })
            .expect("enqueue move");
            sim.step(TickSimulation::TICK_DT_SEC);
        }
        drop(sim);

        let cli = CliArgs {
            log_path: path.clone(),
            node_id: 1,
            bounds: default_bounds(),
            verbose: false,
        };
        let summary = run(&cli).expect("valid log must replay cleanly");
        assert!(summary.contains("REPLAY OK: replayed 2 ticks (1..=2)"));

        // Tamper with recorded state hash and confirm non-zero failure.
        let mut records = FileTickSink::read_records(&path).expect("read back");
        records[1]
            .boundary_events
            .push(BoundaryEvent::EntityDespawned { guid: guid.raw() });
        let mut tampered_sink = FileTickSink::create(&path).expect("overwrite sink");
        for r in &records {
            tampered_sink.write_record(r).expect("write tampered");
        }
        tampered_sink.flush().expect("flush");

        let err = run(&cli).expect_err("tampered log must fail");
        assert!(err.contains("state hash divergence at tick 2"));
    }
}
