# 2026-12-15 — `subswap __daemon` disk write amplification (~8.5 GB/day)

## Symptom

On macOS, `subswap __daemon` accumulated **22.54 GB** of physical writes and **25.26 GB** of logical writes over 2 days 15 hours (~8.5 GB/day physical), while disk reads stayed low (~3.21 GB).

## Root cause

Live `proc_pid_rusage` (`rusage_info_v4`) sampling paired with data/cache directory inode tracking isolated two contributors:

1. **Primary (~95%–98% of writes) — `request_metrics.json` full-file rewrite on every event + unpruned stale buckets**:
   - `request_metrics::record` locked, loaded, serialized, and atomically replaced `request_metrics.json` on **every single telemetry event** (`collection_start`, `http_start`, `http_complete`, `native_rpc_start/complete`, `collection_success/failure`, `deferred`, `cache_hit`). One quota fetch triggered 4–6 full rewrites.
   - `bump_minutes` only truncated a scope when its own `minutes.len() > 60` and never pruned expired (`> 60m`) buckets across inactive scopes on write. Accounts idle for days or weeks kept 60 stale minute buckets each with all zero-valued fields serialized verbatim, bloating `request_metrics.json` to **667 KB** (88.4% expired data; 94.2% including zero fields).
   - At ~8–10 events/minute, rewriting 667 KB per event produced ~7.5–10 GB/day of new APFS temp-file extents. Reads stayed low because hot reads hit the OS page cache.
2. **Secondary (~1%–3% of writes, ~0.06–0.25 GB/day) — unconditional no-op rewrites of `credentials.json` and `registry.toml`**:
   - `FileStore::set` and `AccountRegistry::save` wrote temp files and renamed even when values/content were identical.
   - Passive live-sync helpers (`sync_active_metadata`, `sync_slots`, `sync_accounts`, `sync_console_accounts`, `align_existing_live_blocking`) called `AccountRegistry::set_active` every daemon cycle, unconditionally bumping `last_used_at` and forcing `registry.toml` rewrites even when the active account had not changed.

## Fix

- **`crates/core/src/request_metrics.rs`**:
  - Added process-wide in-memory delta buffering (`set_buffered_mode`, `flush`, `flush_if_due`), enabled in `subswapd` (flushing dirty deltas at most once per 60 seconds and on `SIGTERM`/`SIGINT`) and short-lived CLI commands (flushing once before exit / before `status --refresh` output). `with_sink` / `record_at` stay direct-write for isolated tests.
  - Pruned expired minute buckets (`minute < now_minute - 59`) across `minutes`, `providers`, and `accounts` on every write.
  - Serialized `request_metrics.json` through compact `Disk*` views that omit zero-valued fields, empty collections, and duplicate `totals.minutes` while keeping `schema_version = 1` (`#[serde(default)]` makes it forward- and backward-compatible) and keeping `snapshot()` / `status --json` output schema unchanged.
- **`crates/core/src/store.rs` & `crates/core/src/account_registry.rs`**:
  - Skipped file rewrites in `FileStore::set` (when the stored value already equals the new value), `FileStore::delete` (when the key is absent), and `AccountRegistry::save` (when serialized TOML matches on-disk bytes).
  - Added `AccountRegistry::align_active` for passive live-sync paths so already-active accounts skip `last_used_at` mutation and disk writes, keeping `set_active` for real activations/swaps.

## Verification

- Unit tests in `request_metrics`, `store`, and `account_registry` verify stale-bucket pruning, compact disk serialization with unchanged `snapshot()` schema, batched single-write merging, and inode-preserving no-op guards.
- Local release install + `subswap __daemon` restart verified live `request_metrics.json` shrinkage and `proc_pid_rusage` write rate drop.
