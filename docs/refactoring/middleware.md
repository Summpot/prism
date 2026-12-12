# Middleware and optimization

[Change guide](../refactoring.md)

## Wasm configuration and execution

- `middleware/schema` reads the component schema. `middleware_settings` builds effective values and persists changes before publishing updates. Select a built-in for desktop edits and a named target for remote edits. Custom overrides can be saved remotely even when schema lookup returns 404. Check with `cargo test --locked --test contracts -- middleware::`.
- `middleware/live` owns configuration, registration and subscriber snapshots. Persistence and delivery share a writer per runtime key. Never wait on a guest with the registry locked. Strict config references, local files and runtime keys have different accepted names. Select `live_config::` in contracts and `persistence_and_publication_follow_the_same_named_writer` in library tests.
- `middleware/engine.rs` budgets one instance and one memory per Wasm store. The 50 ms ticker now holds a weak engine reference between ticks. Previously the final engine stayed alive after its owner dropped. `cargo test --locked --lib -- epoch_ticker a_live_session_still cloned_and_default_hosts` checks release, actual interrupts, fuel reset and the memory limit. The original fallback for engine initialization failure remains unchanged.
- `middleware/compression.rs` preserves all six compression import names. Encoding requires space. Decoding may grow linear memory within the established limits. Zero capacity has different meanings in these two cases. Select `compression_hosts_preserve host_deflate_compress host_lz4_compress` in the library tests.
- `middleware/input` owns guest scratch boundaries. Poll always replaces the complete input. `session_settings` retains the optional setter signatures. Discovery checks output ranges before copying. Use the library filters `input_areas_keep typed_setters_keep discovery_distinguishes discovery_bounds both_egress_paths_consume`.

## Negotiated settings and streams

- `config/optimizer.rs` owns defaults and the strict file representation. `tunnel/optimizer/settings.rs` resolves per-direction values. `tunnel/protocol::clamp_window_log` enforces the wire bounds. A file with an omitted window inherits the global value, while a constructed default sets both directions explicitly. Use `cargo test --locked --test contracts -- optimizer::` for file, wire and schema checks.
- `RegisteredService::optimizer_enabled` decides which services opt in. `OptimizerConfig::for_stream` takes service tuning first. A client may override the dictionary and set a common window that affects downlink. A local comparison against the previous calculation matched for 1,440 inputs. Run `cargo test --locked --lib -- service_optimization_preserves stream_uses_service_tuning`.
- `tunnel/optimizer/writer.rs` owns framing, partial writes and byte counts. AsyncWrite accounts for each poll separately. The explicit frame API measures the whole drain. `cargo test --locked --lib -- both_writer_paths_ test_writer_records_link_drain test_lane_compressors lane_contexts_inherit` exercises these boundaries. A separate local old/new comparison matched 192 mixed streams byte for byte across window, level, threshold, control and dictionary changes.
- `tunnel/optimizer/reader` owns partial frames. Public readers retain up to 64 session controls and forward every control to an optional sender. The bridge consumes events directly in order. A blocked initial poll now yields to the inbound reader. The original loopback case timed out after five seconds. Run `cargo test --locked --test contracts -- optimizer_stream:: stream_trains_once` to exercise both public and bridge paths.
- Sampling ends at dictionary installation. The same three-connection contract covers initial training, cache reuse and explicit overrides. In three paired runs of 320 × 8 KiB per stream, the original retained 255 more 8 KiB allocations after the first chunk. The new configured stream retained no extras and training released the first sample too. These are allocation deltas in a synthetic Rust test.

## Counters and adaptive flush

- `telemetry/optimizer/buckets` owns rotation and expiry for both windows. Publish fresh counters before recording. A four-writer run across 4,096 buckets lost samples in ten of ten runs before the change and none in ten after it. `recent_traffic` shares the same measurements between adaptive flush and full status. Only full snapshots read lifetime histograms. Select `concurrent_first_writes in_flight_record_stays adaptive_flush_uses_recent zero_duration_frames` in library tests.
