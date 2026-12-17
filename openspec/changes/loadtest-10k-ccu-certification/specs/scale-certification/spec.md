## ADDED Requirements

### Requirement: Transport Driver Selection and Port Mapping
`mmo-loadtest` SHALL provide a `TransportDriver` enum supporting `Tcp`, `Quic`, `WebTransport`, and `WebSocket`, with case-insensitive `from_str_name` parsing and deterministic `default_port` resolution.

#### Scenario: Parsing supported transport driver names
- **WHEN** `TransportDriver::from_str_name` is called with `"tcp"`, `"QUIC"`, `"webtransport"`, or `"websocket"`
- **THEN** it returns `Some(TransportDriver::Tcp)`, `Some(TransportDriver::Quic)`, `Some(TransportDriver::WebTransport)`, or `Some(TransportDriver::WebSocket)` respectively
- **AND** unrecognized driver names return `None`

#### Scenario: Resolving default transport ports
- **WHEN** `default_port()` is called on each `TransportDriver` variant
- **THEN** `Tcp` returns `8080`, `WebSocket` returns `8081`, and `Quic` and `WebTransport` return `8443`

### Requirement: Canonical Scale Certification Workload Profiles
`mmo-loadtest` SHALL define a `WorkloadProfile` enum with `Hotspot`, `CrossNodeMigration`, and `CombatTrade` variants to classify scale certification scenarios.

#### Scenario: Selecting workload profiles
- **WHEN** a `ScaleCertificationConfig` is constructed with `Hotspot`, `CrossNodeMigration`, or `CombatTrade`
- **THEN** the profile is serializable and preserved across configuration validation

### Requirement: Scale Certification Configuration Bounds
`mmo-loadtest` SHALL define `ScaleCertificationConfig` with `target_ccu` constrained to `1_000..=10_000`, `tick_p99_budget_ms` (default `50.0` ms), `max_drop_rate` in `0.0..=1.0`, and `require_delta_compression` flag.

#### Scenario: Validating target CCU bounds
- **WHEN** `ScaleCertificationConfig::validate()` is called with `target_ccu` below `1_000` or above `10_000`
- **THEN** validation fails with a descriptive error
- **AND** a `target_ccu` within `1_000..=10_000` with valid budget and drop rate passes validation

### Requirement: Certification SLO Evaluation and Violation Reporting
`mmo-loadtest` SHALL provide `ScaleCertificationMetrics` and `evaluate_certification_slo(&ScaleCertificationConfig, &ScaleCertificationMetrics)` returning pass/fail status and detailed violation reasons for CCU shortfall, tick p99 budget breach, packet drop rate breach, and missing delta compression.

#### Scenario: Passing certification SLO
- **WHEN** `evaluate_certification_slo` is called with achieved CCU >= `target_ccu`, `tick_p99_ms <= tick_p99_budget_ms`, drop rate <= `max_drop_rate`, and `delta_compression_active == true`
- **THEN** it returns `passed = true` with an empty `violations` list

#### Scenario: Failing certification SLO with multiple breaches
- **WHEN** `evaluate_certification_slo` is called with achieved CCU below `target_ccu`, `tick_p99_ms` exceeding `50.0` ms, drop rate above `max_drop_rate`, or `delta_compression_active == false` when required
- **THEN** it returns `passed = false` and `violations` contains a specific reason for every breached threshold
