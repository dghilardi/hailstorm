# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.0] 2026-12-26

### Added
- `GET /hailstorm/info` tells the name and the version of the `hailstorm` program, and which signed programs it offers to the apps that connect. They are in the folder given with `--downloads`.
- Build your own version of the program with the `hailstorm::cli` module, to add functions to the scripts.
- Add the `hailstorm` program, with the `cli` feature: an agent and its controller in one process, with the HTTP API that the desktop app calls.

### Fixed
- Show the script of the README in color on GitHub and crates.io, which do not know Rune.

## [0.6.1] 2026-12-26

### Added
- Ship settings and a sample script for the examples, so that `cargo run --example controller` and `cargo run --example agent` work as they are.
- The example controller starts the test when the agents are ready and prints bots and latency; the example agents can call HTTP services.

### Changed
- Move the documentation to https://hailstorm-rs.github.io and shorten the README.

### Removed
- Drop the old website from the package, which is now a quarter of its size.

### Fixed
- The example controller divides the bots between the agents, instead of running the whole load on each of them.
- Read CSV storage files with numbers in them, instead of dropping those rows. Every value reaches the script as it is written.

## [0.6.0] 2026-12-01

### Compatibility

- Public gRPC types now use tonic 0.14 and prost 0.14. Downstream programs using these types need to update together.

### Changed
- Upgrade `tonic` 0.12 -> 0.14 (migrating to `tonic-prost` / `tonic-prost-build` 0.14), `prost` & `prost-types` 0.13 -> 0.14, `rand` 0.9 -> 0.10, and `ringbuf` 0.5.2 -> 0.6.

## [0.5.3] 2026-10-12

### Fixed
- Preserve running bot sessions when starting an already loaded simulation or reconciling delayed and duplicate heartbeats.

## [0.5.2] 2026-10-11

### Added
- Add `SimulationStatus::outcome()` and an embedded controller to drive an agent in the same process without gRPC.

## [0.5.1] 2026-10-11

### Security
- Upgrade ringbuf to 0.5.2 to address RUSTSEC-2026-0293.

## [0.5.0] 2026-10-11

### Added
- Add `StopSimulation` and `GetSimulationStatus` controller messages; loading returns the simulation identifier and alignment requires agents to report it.
- Agents load simulations atomically and report the loaded simulation identifier and any load error to the controller.

### Changed
- **Breaking:** `LoadSimulation` and `StartSimulation` return `Result`, rejecting invalid definitions and starts without a loaded simulation; agents that failed to load the current simulation are no longer reloaded in a loop.
- Reject scripts whose bots fail to register or use a zero action interval; bots without periodic actions are valid and only run their hooks.

## [0.4.0] 2026-10-11

### Added
- Configure bot action and stop timeouts and the Rune instruction budget through `SimulationParams`.

### Changed
- **Breaking:** report histogram sums in milliseconds and add the `Command::UpdateAgents`, `ActionExecutionError::Cancelled` and `ActionExecutionError::Timeout` variants.

### Fixed
- Preserve structured actor payloads after the Rune migration and reject unsupported values instead of silently replacing them with unit.
- Finalize cancelled action observations without leaving pending timers or duplicating completed measurements.
- Cancel active bot operations on stop and bound actions, callbacks, and shutdown hooks.
- Distribute bot counts using deterministic agent membership, including replacements that leave the agent count unchanged.
- Preserve command delivery across gRPC reconnections and apply backpressure instead of dropping queued commands.
- Aggregate completed action metrics independently, correct histogram units and boundaries, and flush final measurements.
- Restore asynchronous action measurements after the Rune 0.14 migration, preserving callback results and errors.
- Restore Rune script type paths and constructors while retaining the 0.3 module-level aliases.

## [0.3.0] 2026-03-29
### Changed (dependencies)
- Upgrade rune 0.12 -> 0.14, rune-modules 0.12 -> 0.14 (major API migration)
- Upgrade tonic 0.8 -> 0.12, prost 0.11 -> 0.13, prost-types 0.11 -> 0.13, tonic-build 0.8 -> 0.12
- Upgrade rand 0.8 -> 0.9, ringbuf 0.2 -> 0.4, dashmap 5 -> 6, thiserror 1 -> 2
- Upgrade clap 3 -> 4, config 0.13 -> 0.15, env_logger 0.9 -> 0.11

### Changed
- `AgentBuilder::launch_grpc()` now returns `Result<(), tonic::transport::Error>` instead of panicking
- `ControllerApp::launch()` now returns `Result<(), tonic::transport::Error>` instead of panicking
- `BotModelFactory::new_bot()` now returns `Option<ScriptedBot>` instead of panicking on script errors
- Remove unused `SimulationState::Stopping` variant and `SimulationStats::simulation_id` field
- Fix potential overflow in exponential backoff calculation using `saturating_pow`
- Remove unused `FunSignature` fields (`hash`, `args`) from bot registry

### Added
- Comprehensive rustdoc documentation for all public items (structs, enums, traits, fields)
- Crate-level documentation with architecture overview and quick-start example
- Module-level documentation for all top-level modules
- Tests for `SequentialIdGenerator` (5 tests covering sequential generation, reuse, shrink, compact)
- Tests for `SimulationState::is_aligned` (12 tests covering all state combinations)
- Tests for `BotDef` and `SimulationDef` builders
- Tests for `SimulationActor::normalize_count` (3 tests including edge cases)
- Controller actor integration test
- Extended varint tests (roundtrip, edge cases, overflow, encoding compactness)
- Improved README with badges, architecture diagram, feature list, and library usage examples

### Fixed
- Typo "batter" -> "better" in builder test comment
- Typo "At leas" -> "at least" in varint error message

## [0.2.0] 2024-12-21
### Added
- Add enter-state hooks
- Add controller actor
- Expose grpc server module

## [0.1.2] 2022-05-28
