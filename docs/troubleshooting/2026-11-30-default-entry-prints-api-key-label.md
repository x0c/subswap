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
    → account id → `API account`. The raw label is never returned when it looks like a key, and a
    secret-looking id is not returned either. Secret detection covers `sk-`/`oc_sk_`/GitHub/Slack/AWS
    and Volcengine AK prefixes, long base64 (`+ / =`), `KEY=value` pastes and
    `Authorization: Bearer <token>`; canonical UUID ids and already-masked labels (`sk-…1234`) stay.
  - `repair_secret_labels()` — on ordinary context initialization, rewrites a stored label that either equals a
    value in the `CredentialStore` (exact match) or carries a key prefix with ≥ 20 chars, so
    `registry.toml` stops holding the secret. Read-only `auth` skips this repair. Two accounts on one
    channel keep unique names: the first gets the channel name, later ones fall back to their id.
    Idempotent — a run that changes nothing does not write.
- Every display surface now uses `display_label()`: default entry rendering, `subswap --json`,
  the auto-swap notice, `status --json`, and the name written into `~/.codex/config.toml`.
- `ClaudeProvider::add_api` / `codex::add_api` store the sanitized, provider-unique label, so a key
  typed into `--name` never lands in `registry.toml` again; a secret-looking `--id` is rejected
  (account ids are printed as identity and are never rewritten).

Labels remain the account *display* name: `swap`/`rm` still resolve stored labels, so a repaired
label changes which textual reference resolves — `swap N` and `swap provider/id` are unaffected.

`CredentialStore::contains_value()` exists for the exact-match repair; the system-keyring backend
cannot enumerate entries and keeps the default `false`, where the display sanitizer still protects
the terminal.

## Verification

`crates/core/src/label.rs` unit tests (detection shapes, secret id fallback, repair idempotency and
per-provider dedupe), `render.rs` row test, `default.rs` auto-swap text tests, and isolated CLI runs:
`cli_surface.rs::add_api_never_stores_or_prints_a_key_as_label` (one Claude API account added with
`--name <key>`; bare `subswap`, its `--json` payload and `registry.toml` all asserted key-free) and
`add_api_rejects_a_key_used_as_the_account_id`.

Known limit: `registry.toml` still has no cross-process file lock (`AccountRegistry::save` is
tmp+rename only), so the repair shares the pre-existing lost-update window of `upsert`; it writes
once, when a secret label is actually repaired. `CredentialStore::contains_value()` is a `FileStore`
exact match; keyring backends cannot enumerate and keep the default `false`, where the display
sanitizer still protects output.

## Related

- [status --json display_label contract](../CLI.md)
- [PROVIDER_KNOWLEDGE_BASE: Claude custom API accounts](../PROVIDER_KNOWLEDGE_BASE.md)
