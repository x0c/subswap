# 2026-11-30 — Default entry prints an API key stored as the account label

## Symptom

Bare `subswap` (and `subswap --json`) prints the raw key in the account column:

```text
claude
  *  2 sk-2f8c…c3a1  custom
```

`subswap status --json` shows the sanitized `display_label` for the same account, so only the
default entry, its `--json` payload and auto-swap notices leaked.

## Root cause

Two separate gaps:

1. **Storage**: an older `add-api claude` stored the user-supplied `--name` (or an early default)
   as `label` verbatim into `registry.toml`, so the key lived in a config file next to the account.
2. **Display**: only `status --json` resolved labels through the secret sanitizer
   (`safe_label` in `crates/cli/src/cmd/status.rs`). The default entry (`render::account_name`),
   `subswap --json` (`AccountQuotaJson.label`) and the `auto: swapped to <label>` notice read
   `account.label` directly.

## Fix

- `crates/core/src/label.rs` is the single authority:
  - `Account::display_label()` — secret-looking label → `extra.channel` → known channel name from
    `api_config.base_url` / `pi_api.base_url` (e.g. `api.deepseek.com` → `DeepSeek`) → endpoint host
    → account id → `API account`. The raw label is never returned when it looks like a key.
  - `repair_secret_labels()` — at `AppContext::build`, rewrites a stored label that equals a value in
    the `CredentialStore` (exact match, plus key-prefixed labels ≥ 20 chars) to the channel name, so
    `registry.toml` stops holding the secret. Idempotent; registry labels that merely look long are
    left alone.
- Every display surface now uses `display_label()`: default entry rendering, `subswap --json`,
  the auto-swap notice and `status --json`.
- `ClaudeProvider::add_api` / `codex::add_api` store the sanitized label, so a key typed into
  `--name` never lands in `registry.toml` again.

`CredentialStore::contains_value()` exists for the exact-match repair; the system-keyring backend
cannot enumerate entries and keeps the default `false`, where the display sanitizer still protects
the terminal.

## Verification

`crates/core/src/label.rs` unit tests, `render.rs` row test, and
`cli_surface.rs::default_entry_never_prints_api_key_labels` (isolated `SUBSWAP_HOME`, one Claude API
account added with `--name <key>`, bare `subswap` and `subswap --json` both asserted key-free).

## Related

- [status --json display_label contract](../CLI.md)
- [PROVIDER_KNOWLEDGE_BASE: Claude custom API accounts](../PROVIDER_KNOWLEDGE_BASE.md)
