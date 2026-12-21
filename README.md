<p align="center">
  <a href="README.md"><img src="https://img.shields.io/badge/English-%E2%9C%93-blue" alt="English"></a>
  <a href="README.zh-CN.md"><img src="https://img.shields.io/badge/%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-gray" alt="简体中文"></a>
  <a href="README.ja.md"><img src="https://img.shields.io/badge/%E6%97%A5%E6%9C%AC%E8%AA%9E-gray" alt="日本語"></a>
  <a href="README.ko.md"><img src="https://img.shields.io/badge/%ED%95%9C%EA%B5%AD%EC%96%B4-gray" alt="한국어"></a>
</p>

<p align="center"><img src="docs/images/app-icon.png" width="128" height="128" alt="subswap icon"></p>

<h1 align="center">subswap</h1>

<p align="center"><strong>Check remaining quota and switch AI coding accounts.</strong></p>

<p align="center">Manage saved logins for Claude Code, Codex, Kimi Code, Cursor, OpenCode, Command Code, and Antigravity. See which account has quota left, then switch with one command.</p>

<p align="center">
  <a href="https://github.com/x0c/subswap/actions/workflows/ci.yml"><img src="https://github.com/x0c/subswap/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/x0c/subswap/actions/workflows/release.yml"><img src="https://github.com/x0c/subswap/actions/workflows/release.yml/badge.svg" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MITNC--1.0-red.svg" alt="License"></a>
</p>

<!-- no-claude-badge:start -->
<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/Anthropic_Claude-Prohibited-dc2626.svg" alt="Anthropic Claude: Prohibited" /></a>
</p>
<!-- no-claude-badge:end -->

<p align="center">
  <img src="docs/images/demo-swap.gif" width="920" alt="Sample terminal demo: list accounts, then subswap swap to another Codex login without logging out">
</p>
<p align="center"><em>Demo with example accounts.</em></p>

## Install

On **macOS or Linux with Homebrew**:

Linux prebuilt packages require glibc 2.28 or newer (Ubuntu 20.04+, Debian 10+, RHEL 8+).

```bash
brew install x0c/tap/subswap
subswap --help
```

<details>
<summary>Windows / prebuilt downloads / from source</summary>

**Windows**

```powershell
irm https://raw.githubusercontent.com/x0c/subswap/main/install.ps1 | iex
subswap --help
```

The installer downloads the latest Windows release, verifies its SHA-256 checksum, and adds `subswap.exe` to your user `PATH`. You can also download the zip and checksum from the [latest release](https://github.com/x0c/subswap/releases/latest).

**Prebuilt downloads**

The [latest release](https://github.com/x0c/subswap/releases/latest) includes macOS (Apple silicon / Intel), Linux (ARM64 / x64), and Windows (x64) packages. Verify the accompanying SHA-256 file before installing.

**From source** (current stable Rust, for development)

```bash
git clone https://github.com/x0c/subswap
cd subswap
cargo install --locked --path crates/cli
subswap --help
```

Prefer Homebrew or a release asset for normal use.

</details>

## First use

Install and sign in to a supported native client first. Automatic switching is enabled by default; start in manual mode to choose each account yourself:

```bash
subswap autoswap off
subswap                # save local logins and show accounts + quota
```

Save each account before switching between them. For Claude Code and Codex, subswap can start the native sign-in flow:

```bash
subswap login codex    # sign in to another Codex account; use claude for Claude Code
subswap swap 2         # replace 2 with a number shown in your account list
```

For Kimi Code, Cursor, Command Code, and Antigravity (macOS), sign in to the other account in the native client, then run `subswap login kimi`, `subswap login cursor`, `subswap login commandcode`, or `subswap login antigravity` to save it. `subswap login opencode` imports official Console accounts and starts the official sign-in flow if needed; `subswap login opencode-api-key` imports Go API keys into a separate list.

After a Codex swap, restart an already-running Codex CLI session, or reload the IDE window and open a new session. Existing processes can retain the previous account. A Cursor desktop swap closes and reopens the app if it was running.

<details>
<summary>More commands</summary>

```bash
subswap swap alice@example.com
subswap swap claude/alice@example.com

subswap add-api         # choose Claude Code or Codex interactively
subswap add-api codex   # add a Codex Responses API key channel
subswap autoswap on     # enable automatic switching
subswap autoswap off    # return to manual mode
subswap doctor         # inspect local paths and client setup

subswap run codex bob@example.com -- --version
subswap shell claude/alice@example.com
eval "$(subswap env codex/bob@example.com)"
```

</details>

## What you can do

- **Switch saved accounts** — choose an account with `subswap swap <number>` instead of signing in again.
- **Check quota and reset times** — see remaining usage across supported clients, including Codex reset counts and expiration times when the service provides them.
- **Use custom API channels** — choose Claude Code or Codex in the interactive `subswap add-api` wizard. Codex uses the official credential helper for Responses endpoints, keeping API keys out of `config.toml`; custom channels are manual-only.
- **Run another account in parallel** — use `run`, `shell`, or `env` for clients that support isolation, keeping the global active login unchanged.
- **Enable automatic switching** — let subswap select another saved account when the configured quota conditions are met.

## Supported clients

| Client / account type | Import and switch | Quota | Auto-swap | Isolated run | Notes |
|---|---:|---:|---:|---:|---|
| Claude Code (OAuth) | Yes | Yes | Yes | Yes | Custom API endpoints are manual-only. |
| Codex (ChatGPT login) | Yes | Yes | Yes | Yes | Restart existing Codex sessions after a global swap. |
| Claude Code / Codex custom API key | Yes | No | No | Yes | Codex uses Responses API and the official auth helper. |
| Kimi Code | Yes | Yes | Yes | Yes | Sign in with the native client, then import. |
| Cursor desktop / CLI | Yes | Yes | Yes | No | Desktop switching restarts the app. |
| OpenCode Console | Yes | Yes | Yes | No | Automatic switching stays within official Console accounts. |
| OpenCode Go API key | Yes | Yes | No | V1 only | V2 key selection uses the official client. |
| Command Code | Yes | Yes | Yes | Yes | Sign in with the native client, then import. |
| Antigravity (`agy`) | macOS | Yes | macOS | No | Sign in with `agy` on macOS, then import; restart running `agy` sessions after a swap. |

The CLI is tested in CI on macOS, Linux, and Windows. Install the native clients you want to use. Using the same account in multiple sessions can require signing in again if the sessions refresh its credentials at the same time; use different saved accounts for parallel work where possible.

## Automatic switching

`subswap autoswap off` disables automatic switching for both the default command and the background daemon. `subswap autoswap on` enables it. Manual choices have a configurable grace period before automatic switching resumes.

Automatic decisions preserve the current account while its quota is loading, failed, or stale. Normally, a quota threshold triggers selection of a usable account. If the current account is exhausted and no other account has remaining quota, `subswap` falls back to whichever account resets soonest. See [configuration](docs/CONFIG.md) for thresholds and timing.

The background daemon is Unix-only. Linux starts it automatically when `subswap` runs; macOS requires `SUBSWAP_AUTO_DAEMON=1`; Windows uses the foreground CLI. `SUBSWAP_NO_DAEMON=1` prevents auto-starting a daemon. It stops neither a running daemon nor automatic decisions in the foreground command.

<details>
<summary>Environment check (`subswap doctor`)</summary>

<p align="center">
  <img src="docs/images/demo-doctor.gif" width="920" alt="Animated terminal demo: subswap doctor checks config paths and provider credentials">
</p>

</details>

## Pi integration

The optional [`integrations/pi`](integrations/pi/README.md) extension maps each supported Subswap provider pool (currently `codex` and `volcengine`) to one Pi provider (`subswap-codex`, `subswap-volcengine`). Accounts in the same pool fail over inside a single request while preserving the model, thinking level, conversation and task. It reads request-scoped access tokens or API keys through `subswap auth` (near-expiry renewal via `subswap auth --renew`, limited to that one account); refresh tokens never enter Pi. The extension has no prompts, commands, notifications or extension-authored error output.

## Credentials

**100% local execution · zero telemetry · no hosted credential broker.** Network calls happen only when you run native sign-in or refresh account quota.

Saved credentials are plaintext files in subswap's per-user application-data directory, separate from account metadata. On macOS and Linux, private credential and snapshot files use `0600` permissions; Windows relies on the current user's application-data permissions. `subswap doctor` shows the resolved paths. Native clients also keep their own active credentials. Custom Claude API mode writes its API key in Claude Code's settings; switching back to OAuth restores the managed settings from before API mode.

Manage only accounts you own or are authorized to use.

## FAQ

### How do I switch between multiple Claude Code, Codex, or Cursor accounts without logging out?

Run `subswap` to import your active login, save another account with `subswap login claude` or `subswap login codex` (or sign in via the native client and run `subswap login <client>`), then run `subswap swap <number>` — or use `subswap run`, `subswap shell`, or `subswap env` for parallel isolated sessions.

### Does subswap upload my tokens or route traffic through a cloud proxy?

No. Saved credentials stay as local files on your machine (`0600` permissions on macOS/Linux). `subswap` never proxies model traffic or uploads tokens to a third-party service.

### Does a manual swap depend on quota APIs?

The account change does not depend on a quota lookup. After a successful swap, subswap prints a quota table, which may query the network when cached data is too old. A quota-query failure does not undo the completed account change. With no target, `subswap swap` only lists saved accounts and does not query quota.

### Does this change my ChatGPT browser login?

It manages the ChatGPT-backed login used by Codex. Your ChatGPT browser session is separate.

### Can I use Cursor with `run`, `shell`, or `env`?

Cursor supports import, switching, and quota status through its desktop or CLI credentials. It does not support these isolated-run commands.

## Contributing and security

Read [CONTRIBUTING.md](CONTRIBUTING.md) for the supported contribution paths and local checks. Do not open a public issue with credentials, refresh tokens, login files, real email addresses, or billing screenshots. See [SECURITY.md](SECURITY.md) for private vulnerability reporting.

If you find subswap useful, [star the repo](https://github.com/x0c/subswap) so you can find it again later.

## 🧩 Related Tools in the AI Coding Suite

If you run multiple AI coding agents daily, check out the rest of the local-first toolkit:

| Repository | Description |
| :--- | :--- |
| **[corral](https://github.com/corral-dev/corral)** | Run Claude Code, Codex, OpenCode, Cursor & Pi side-by-side in a terminal session manager, then continue from iPhone or Mac. |
| **[agentsync](https://github.com/x0c/agentsync)** | Sync `AGENTS.md`, `CLAUDE.md`, skills, and MCP configs across coding agents from one local source of truth. |
| **[repomem](https://github.com/x0c/repomem)** | Navigable project memory toolkit (`repomem-xray`, `repomem-sync`, `repomem-compact`) so coding agents don't rediscover your repo every session. |
| **[seshkit](https://github.com/x0c/seshkit)** | Parse and export local Claude Code, Codex CLI, and Cursor session transcript files from disk. |

## License

MITNC-1.0 — see [LICENSE](LICENSE).
