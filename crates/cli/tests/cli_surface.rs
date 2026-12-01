use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::{fs, path::Path};

use base64::Engine;

fn subswap() -> Command {
    Command::new(env!("CARGO_BIN_EXE_subswap"))
}

/// 在运行时拼一个明确无效的假 JWT；仓库里不出现任何完整 token 字面量。
fn synthetic_jwt(claims: serde_json::Value, signature: &str) -> String {
    let encode = |value: &serde_json::Value| {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string())
    };
    let header = serde_json::json!({"alg": "none", "typ": "JWT"});
    format!("{}.{}.{}", encode(&header), encode(&claims), signature)
}

/// 明确不可达的 localhost：未显式注入 mock 的 setup 查询必须快速失败，绝不能打生产端点。
const OFFLINE_COMMANDCODE_BASE: &str = "http://127.0.0.1:1";

fn isolated_subswap(tmp: &tempfile::TempDir) -> Command {
    let mut command = subswap();
    command
        .env("HOME", tmp.path().join("home"))
        .env("XDG_CONFIG_HOME", tmp.path().join("config"))
        .env("XDG_DATA_HOME", tmp.path().join("data"))
        .env("XDG_STATE_HOME", tmp.path().join("state"))
        .env("XDG_CACHE_HOME", tmp.path().join("cache"))
        // Windows 的系统目录解析不接受 XDG 覆盖；统一根目录确保三端都不触碰真实用户状态，
        // 且每个 TempDir 天然隔离并行测试。
        .env("SUBSWAP_HOME", tmp.path().join("subswap"))
        .env("CLAUDE_CONFIG_DIR", tmp.path().join("claude"))
        .env("CODEX_HOME", tmp.path().join("codex"))
        // 隔离测试专用一次性目录，绝不碰真实 `~/.kimi-code`。
        .env("KIMI_CODE_HOME", tmp.path().join("kimi"))
        // 隔离测试专用一次性目录，绝不碰真实 `~/.local/share/opencode/auth.json`。
        .env("SUBSWAP_OPENCODE_HOME", tmp.path().join("opencode"))
        // 隔离测试专用一次性目录，绝不碰真实 `~/.commandcode/auth.json`。
        .env("SUBSWAP_COMMANDCODE_HOME", tmp.path().join("commandcode"))
        // 默认指向不可达 localhost：setup 阶段未注入 mock 时也不能拿合成 key 打生产端点。
        .env("SUBSWAP_COMMANDCODE_BASE", OFFLINE_COMMANDCODE_BASE)
        // 隔离测试专用一次性目录，绝不碰真实 `~/.gemini/antigravity-cli`。
        .env("SUBSWAP_ANTIGRAVITY_HOME", tmp.path().join("antigravity"))
        // 默认指向不可达 localhost：未注入 mock 的 antigravity 额度查询必须快速失败。
        .env("SUBSWAP_ANTIGRAVITY_BASE", OFFLINE_COMMANDCODE_BASE)
        // Cursor 的平台默认路径不受 HOME/SUBSWAP_HOME 统一覆盖，必须显式指向临时目录。
        .env(
            "SUBSWAP_CURSOR_STATE_DB_PATH",
            tmp.path().join("cursor").join("state.vscdb"),
        )
        // macOS：把 Claude Code / Cursor 命令行钥匙串读写重定向到一次性 keychain，绝不碰用户真实登录钥匙串
        // （否则集成测试会弹授权框并污染本机凭证）。Antigravity 同理（service gemini / account antigravity）。
        .env("SUBSWAP_CLAUDE_KEYCHAIN_PATH", test_keychain_path(tmp))
        .env("SUBSWAP_CURSOR_KEYCHAIN_PATH", test_keychain_path(tmp))
        .env("SUBSWAP_ANTIGRAVITY_KEYCHAIN_PATH", test_keychain_path(tmp))
        // Pi 抽屉隔离：绝不碰真实 `~/.pi/agent`。
        .env("SUBSWAP_PI_HOME", tmp.path().join("pi"))
        // 每个测试独占 metrics 文件，避免外部 `SUBSWAP_REQUEST_METRICS_PATH`
        // 把 provider 单测遥测混进当前任务或真实用户统计。
        .env(
            "SUBSWAP_REQUEST_METRICS_PATH",
            tmp.path().join("request_metrics.json"),
        )
        .env("SUBSWAP_NO_DAEMON", "1");
    command
}

/// 一次性测试钥匙串文件路径（随 tmp 目录一起销毁）。
fn test_keychain_path(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    tmp.path().join("test.keychain-db")
}

/// macOS：创建供测试使用的一次性 keychain。非 macOS 为 no-op（凭证走 FileStore）。
fn setup_test_keychain(tmp: &tempfile::TempDir) {
    if cfg!(target_os = "macos") {
        let path = test_keychain_path(tmp);
        let create = Command::new("/usr/bin/security")
            .args(["create-keychain", "-p", ""])
            .arg(&path)
            .status()
            .unwrap();
        assert!(create.success(), "create isolated test keychain");
        let unlock = Command::new("/usr/bin/security")
            .args(["unlock-keychain", "-p", ""])
            .arg(&path)
            .status()
            .unwrap();
        assert!(unlock.success(), "unlock isolated test keychain");
        // 防止休眠期间临时 keychain 自动加锁，测试绝不能触碰用户的登录 keychain。
        let settings = Command::new("/usr/bin/security")
            .args(["set-keychain-settings", "-u", "-t", "3600"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(settings.success(), "configure isolated test keychain");
    }
}

/// macOS：删除测试 keychain。文件本身随 tmp 销毁，这里只是保险清理。
fn teardown_test_keychain(tmp: &tempfile::TempDir) {
    if cfg!(target_os = "macos") {
        let path = test_keychain_path(tmp);
        let _ = Command::new("/usr/bin/security")
            .arg("delete-keychain")
            .arg(&path)
            .status();
    }
}

#[cfg(target_os = "macos")]
fn write_test_keychain_credentials(tmp: &tempfile::TempDir, credentials: &str) {
    let status = Command::new("/usr/bin/security")
        .args([
            "add-generic-password",
            "-U",
            "-s",
            "Claude Code-credentials",
            "-a",
            std::env::var("USER").unwrap().as_str(),
            "-w",
            credentials,
        ])
        .arg(test_keychain_path(tmp))
        .status()
        .unwrap();
    assert!(status.success());
}

#[cfg(target_os = "macos")]
fn read_test_keychain_credentials(tmp: &tempfile::TempDir) -> String {
    let output = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            "Claude Code-credentials",
            "-a",
            std::env::var("USER").unwrap().as_str(),
            "-w",
        ])
        .arg(test_keychain_path(tmp))
        .output()
        .unwrap();
    assert_success(output).trim().to_owned()
}

fn assert_success(output: std::process::Output) -> String {
    assert!(
        output.status.success(),
        "command failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn write_fast_quota_timeout(tmp: &tempfile::TempDir) {
    write(
        &app_config_dir(tmp).join("config.toml"),
        // 这些测试故意用 1ms 超时让 setup 阶段的真实查询失败；同时把最小刷新间隔设为 0，
        // 避免这次「故意失败」的采集预约/退避把后续 mocked 查询挡在 90s 产品下限之外。
        "[quota]\nfetch_timeout_ms = 1\nfetch_retries = 0\nmin_refresh_interval_ms = 0\n",
    );
}

/// 全程使用本地 mock 的 commandcode 用例：超时给足，但仍禁用最小刷新间隔，
/// 让 setup 的登录/切号后状态面与最终默认入口都查询同一份 mock 响应。
fn write_local_mock_quota_config(tmp: &tempfile::TempDir) {
    write(
        &app_config_dir(tmp).join("config.toml"),
        "[quota]\nfetch_timeout_ms = 2000\nfetch_retries = 0\nmin_refresh_interval_ms = 0\n[auto_swap]\nmanual_hold_ms = 0\n",
    );
}

fn first_action_line(stdout: &str) -> &str {
    stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
}

fn app_root(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    tmp.path().join("subswap")
}

fn app_config_dir(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    app_root(tmp).join("config")
}

fn app_data_dir(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    app_root(tmp).join("data")
}

#[test]
fn help_shows_only_current_commands() {
    let output = subswap().arg("--help").output().unwrap();
    assert!(output.status.success());

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Usage: subswap"));
    assert!(stdout.contains("login"));
    assert!(stdout.contains("add-api"));
    assert!(stdout.contains("swap"));
    assert!(stdout.contains("rm"));
    assert!(stdout.contains("doctor"));

    for removed in [
        "  add ",
        "  list ",
        "  quota ",
        "  refresh ",
        "  auto ",
        "  daemon ",
    ] {
        assert!(
            !stdout.contains(removed),
            "help should not expose removed command {removed:?}:\n{stdout}"
        );
    }
}

#[test]
fn add_api_help_exposes_client_and_model_options() {
    let output = subswap().args(["add-api", "--help"]).output().unwrap();
    assert!(output.status.success());

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("[PROVIDER]"),
        "missing optional client in:\n{stdout}"
    );
    for flag in ["--opus-model", "--sonnet-model", "--haiku-model", "--model"] {
        assert!(stdout.contains(flag), "missing {flag} in:\n{stdout}");
    }
    assert!(
        !stdout.contains("--subagent-model"),
        "add-api help must not expose --subagent-model:\n{stdout}"
    );
}

#[test]
fn add_api_accepts_legacy_model_as_the_only_model_flag() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);
    let claude = tmp.path().join("claude");

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .args([
                "add-api",
                "claude",
                "--preset",
                "custom",
                "--id",
                "legacy",
                "--name",
                "Legacy",
                "--endpoint",
                "https://example.com",
                "--api-key",
                "secret",
                "--auth",
                "bearer",
                "--model",
                "legacy-main",
                "--yes",
            ])
            .output()
            .unwrap(),
    );
    assert!(stdout.contains("added → claude/legacy"), "{stdout}");

    assert_success(
        isolated_subswap(&tmp)
            .args(["swap", "legacy"])
            .output()
            .unwrap(),
    );
    let active: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(claude.join("settings.json")).unwrap()).unwrap();
    assert_eq!(active["env"]["ANTHROPIC_MODEL"], "legacy-main");
    assert_eq!(active["env"]["ANTHROPIC_DEFAULT_OPUS_MODEL"], "legacy-main");
    assert_eq!(
        active["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"],
        "legacy-main"
    );
    assert_eq!(
        active["env"]["ANTHROPIC_DEFAULT_HAIKU_MODEL"],
        "legacy-main"
    );
    assert_eq!(active["env"]["CLAUDE_CODE_SUBAGENT_MODEL"], "legacy-main");

    teardown_test_keychain(&tmp);
}

#[test]
fn add_api_never_stores_or_prints_a_key_as_label() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);
    // 合成密钥：仅本测试用，不匹配任何真实渠道凭据。
    let key = "sk-dummy-key-0001";

    let add_stdout = assert_success(
        isolated_subswap(&tmp)
            .args([
                "add-api",
                "claude",
                "--preset",
                "custom",
                "--id",
                "deepseek",
                "--name",
                key,
                "--endpoint",
                "https://api.deepseek.com/anthropic",
                "--api-key",
                key,
                "--auth",
                "bearer",
                "--model",
                "deepseek-chat",
                "--yes",
            ])
            .output()
            .unwrap(),
    );
    assert!(
        !add_stdout.contains(key),
        "add-api printed the key: {add_stdout}"
    );

    // 名字被贴成密钥时，registry 只保存渠道名，绝不落密钥原文。
    let registry = fs::read_to_string(app_config_dir(&tmp).join("registry.toml")).unwrap();
    assert!(
        !registry.contains(key),
        "registry stored the key: {registry}"
    );
    assert!(registry.contains("label = \"DeepSeek\""), "{registry}");

    let default_stdout = assert_success(isolated_subswap(&tmp).output().unwrap());
    assert!(default_stdout.contains("DeepSeek"), "{default_stdout}");
    assert!(
        !default_stdout.contains(key),
        "default entry printed the key: {default_stdout}"
    );

    let json_stdout = assert_success(isolated_subswap(&tmp).args(["--json"]).output().unwrap());
    assert!(
        !json_stdout.contains(key),
        "default entry --json printed the key: {json_stdout}"
    );
    let payload: serde_json::Value = serde_json::from_str(&json_stdout).unwrap();
    let api_label = payload
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["provider"] == "claude" && row["id"] == "deepseek")
        .expect("claude API account missing from --json");
    assert_eq!(api_label["label"], "DeepSeek");

    teardown_test_keychain(&tmp);
}

#[test]
fn add_api_rejects_a_key_used_as_the_account_id() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);
    // 不给 `--id`：旧版会拿 `slugify(name)` 当 id，把密钥写进 registry / `--json` / swap 回执。
    let key = "sk-dummy-key-0001";
    let output = isolated_subswap(&tmp)
        .args([
            "add-api",
            "claude",
            "--preset",
            "custom",
            "--name",
            key,
            "--endpoint",
            "https://api.deepseek.com/anthropic",
            "--api-key",
            key,
            "--auth",
            "bearer",
            "--model",
            "deepseek-chat",
            "--yes",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("pass a human-readable --name"),
        "expected the id guard to fire: {stderr}"
    );
    assert!(!stderr.contains(key), "error text echoed the key: {stderr}");
    assert!(
        !app_config_dir(&tmp).join("registry.toml").exists()
            || !fs::read_to_string(app_config_dir(&tmp).join("registry.toml"))
                .unwrap()
                .contains(key),
        "registry stored the key"
    );

    teardown_test_keychain(&tmp);
}

#[test]
fn default_entry_repairs_a_key_label_already_in_registry() {
    // 模拟历史版本落盘的脏数据（label = 密钥）：默认入口必须只显示渠道名，并把 registry 修回来。
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);
    let key = "sk-dummy-key-0002";
    write(
        &app_config_dir(&tmp).join("registry.toml"),
        &format!(
            r#"[[accounts]]
provider = "claude"
id = "deepseek"
label = "{key}"
active = true
created_at = "2026-10-17T09:48:13Z"
priority = 100

[accounts.extra]
billing = "metered"
kind = "api"
manual_only = true

[accounts.extra.api_config]
auth_field = "ANTHROPIC_AUTH_TOKEN"
base_url = "https://api.deepseek.com/anthropic"
model = "deepseek-chat"
"#
        ),
    );
    write(
        &app_data_dir(&tmp).join("credentials.json"),
        &serde_json::json!({ "claude:deepseek:api_key": key }).to_string(),
    );

    let stdout = assert_success(isolated_subswap(&tmp).output().unwrap());
    assert!(stdout.contains("DeepSeek"), "{stdout}");
    assert!(
        !stdout.contains(key),
        "default entry printed the key: {stdout}"
    );

    let registry = fs::read_to_string(app_config_dir(&tmp).join("registry.toml")).unwrap();
    assert!(
        !registry.contains(key),
        "registry must stop holding the key: {registry}"
    );
    assert!(registry.contains("label = \"DeepSeek\""), "{registry}");

    teardown_test_keychain(&tmp);
}

#[test]
fn add_api_requires_an_explicit_client_without_a_terminal() {
    let tmp = tempfile::tempdir().unwrap();
    let output = isolated_subswap(&tmp)
        .args(["add-api", "--yes"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("provider is required without an interactive terminal"),
        "{stderr}"
    );
}

#[test]
fn codex_api_channel_swaps_projects_raw_key_restores_oauth_and_removes_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    write_fast_quota_timeout(&tmp);
    let codex = tmp.path().join("codex");
    fs::create_dir_all(&codex).unwrap();
    let original_config = concat!(
        "model = \"gpt-original\"\n",
        "model_provider = \"openai\"\n\n",
        "[model_providers.other]\n",
        "name = \"Keep me\"\n",
        "base_url = \"https://other.example/v1\"\n\n",
        "[features]\n",
        "foo = true\n"
    );
    write(&codex.join("config.toml"), original_config);
    let live = concat!(
        "{\"account_key\":\"oauth@example.com\",\"email\":\"oauth@example.com\",",
        "\"tokens\":{\"access_token\":\"oauth-access\",\"refresh_token\":\"oauth-refresh\"}}"
    );
    write(&codex.join("auth.json"), live);
    write(
        &app_config_dir(&tmp).join("registry.toml"),
        r#"[[accounts]]
provider = "codex"
id = "oauth@example.com"
label = "oauth@example.com"
active = true
created_at = "2026-06-09T00:00:00Z"
priority = 100

[accounts.extra]
"#,
    );
    write(
        &app_data_dir(&tmp).join("credentials.json"),
        &serde_json::json!({"codex:oauth@example.com:auth_json": live}).to_string(),
    );

    let added = assert_success(
        isolated_subswap(&tmp)
            .args([
                "--json",
                "add-api",
                "codex",
                "--id",
                "gateway",
                "--name",
                "oauth@example.com",
                "--endpoint",
                "https://gateway.example/v1/",
                "--api-key",
                "gateway-secret",
                "--model",
                "gpt-custom",
                "--yes",
            ])
            .output()
            .unwrap(),
    );
    let receipt: serde_json::Value = serde_json::from_str(&added).unwrap();
    assert_eq!(receipt["provider"], "codex");
    assert_eq!(receipt["id"], "gateway");
    assert_eq!(receipt["active"], false);

    let raw = assert_success(
        isolated_subswap(&tmp)
            .args(["auth", "codex/gateway", "--raw"])
            .output()
            .unwrap(),
    );
    assert_eq!(raw.trim(), "gateway-secret");

    assert_success(
        isolated_subswap(&tmp)
            .args(["--json", "swap", "gateway"])
            .output()
            .unwrap(),
    );
    let custom = fs::read_to_string(codex.join("config.toml")).unwrap();
    assert!(custom.contains("model = \"gpt-custom\""), "{custom}");
    assert!(custom.contains("model_provider = \"subswap\""), "{custom}");
    assert!(custom.contains("base_url = \"https://gateway.example/v1\""));
    assert!(custom.contains("wire_api = \"responses\""));
    assert!(custom.contains("refresh_interval_ms = 0"));
    assert!(custom.contains("[features]"));
    assert!(!custom.contains("gateway-secret"));
    assert!(codex.join(".subswap-api.json").is_file());
    // 同名 OAuth live 不能成为该自定义渠道的 secret 来源，capture 也不能覆盖 API Key。
    let raw_after_swap = assert_success(
        isolated_subswap(&tmp)
            .args(["auth", "codex/gateway", "--raw"])
            .output()
            .unwrap(),
    );
    assert_eq!(raw_after_swap.trim(), "gateway-secret");
    let isolated_env = assert_success(
        isolated_subswap(&tmp)
            .args(["env", "codex/gateway"])
            .output()
            .unwrap(),
    );
    assert!(!isolated_env.contains("gateway-secret"));

    assert_success(
        isolated_subswap(&tmp)
            .args(["--json", "swap", "1"])
            .output()
            .unwrap(),
    );
    let restored = fs::read_to_string(codex.join("config.toml")).unwrap();
    assert!(restored.contains("model = \"gpt-original\""), "{restored}");
    assert!(restored.contains("model_provider = \"openai\""));
    assert!(restored.contains("[model_providers.other]"));
    assert!(!restored.contains("[model_providers.subswap]"));
    assert!(!codex.join(".subswap-api.json").exists());

    assert_success(
        isolated_subswap(&tmp)
            .args(["--json", "swap", "gateway"])
            .output()
            .unwrap(),
    );
    assert_success(
        isolated_subswap(&tmp)
            .args(["--json", "rm", "gateway"])
            .output()
            .unwrap(),
    );
    let after_rm = fs::read_to_string(codex.join("config.toml")).unwrap();
    assert!(after_rm.contains("model = \"gpt-original\""), "{after_rm}");
    assert!(!after_rm.contains("[model_providers.subswap]"));
    assert!(!codex.join(".subswap-api.json").exists());
    let credentials = fs::read_to_string(app_data_dir(&tmp).join("credentials.json")).unwrap();
    assert!(!credentials.contains("gateway-secret"));
}

#[test]
fn bare_number_is_a_swap_shortcut() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);
    let claude = tmp.path().join("claude");
    fs::create_dir_all(&claude).unwrap();
    write(&claude.join("settings.json"), r#"{"env":{}}"#);
    for id in ["first", "second"] {
        assert_success(
            isolated_subswap(&tmp)
                .args([
                    "add-api",
                    "claude",
                    "--preset",
                    "custom",
                    "--id",
                    id,
                    "--name",
                    id,
                    "--endpoint",
                    "https://example.com",
                    "--api-key",
                    "secret",
                    "--auth",
                    "bearer",
                    "--model",
                    "m",
                    "--yes",
                ])
                .output()
                .unwrap(),
        );
    }
    // 裸数字与 `swap <N>` 同语义：按默认入口的全局编号切换。
    let stdout = assert_success(isolated_subswap(&tmp).args(["2"]).output().unwrap());
    assert!(stdout.contains("swap → claude/second"), "{stdout}");
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(claude.join(".subswap-api.json")).unwrap())
            .unwrap();
    assert_eq!(state["account_id"], "second");

    teardown_test_keychain(&tmp);
}

#[test]
fn default_with_empty_home_is_quiet_and_does_not_probe_real_accounts() {
    let tmp = tempfile::tempdir().unwrap();
    let output = isolated_subswap(&tmp).output().unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout.trim(),
        "No accounts. Sign in to a supported client, then run `subswap login <provider>`."
    );
    assert!(
        !stdout.contains("[degraded]"),
        "empty registry should stay quiet:\n{stdout}"
    );
}

#[test]
fn deepseek_api_can_be_added_manually_activated_and_switched_back_to_oauth() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);
    let claude = tmp.path().join("claude");
    let registry = app_config_dir(&tmp).join("registry.toml");
    let credentials = app_data_dir(&tmp).join("credentials.json");

    write(
        &registry,
        r#"[[accounts]]
provider = "claude"
id = "oauth@example.com"
label = "OAuth"
active = true
created_at = "2026-06-09T00:00:00Z"
priority = 100

[accounts.extra.oauth_account]
emailAddress = "oauth@example.com"
"#,
    );
    write(
        &credentials,
        r#"{"claude:oauth@example.com:credentials_json":"{\"claudeAiOauth\":{\"accessToken\":\"oauth-token\"}}"}"#,
    );
    write(
        &claude.join("settings.json"),
        r#"{"env":{"ANTHROPIC_MODEL":"old-model","KEEP":"yes"},"permissions":{"allow":["Read"]}}"#,
    );

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .args([
                "add-api",
                "claude",
                "--preset",
                "deepseek",
                "--api-key",
                "deepseek-secret",
                "--yes",
            ])
            .output()
            .unwrap(),
    );
    assert!(stdout.contains("added → claude/deepseek"), "{stdout}");

    // 模拟同一 Claude 账号仍有隔离会话在运行；手动切换仍必须可用。
    fs::create_dir_all(
        app_data_dir(&tmp)
            .join("envs")
            .join("claude")
            .join("deepseek")
            .join("0"),
    )
    .unwrap();
    assert_success(
        isolated_subswap(&tmp)
            .args(["swap", "deepseek"])
            .output()
            .unwrap(),
    );
    let active: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(claude.join("settings.json")).unwrap()).unwrap();
    assert_eq!(
        active["env"]["ANTHROPIC_BASE_URL"],
        "https://api.deepseek.com/anthropic"
    );
    assert_eq!(active["env"]["ANTHROPIC_AUTH_TOKEN"], "deepseek-secret");
    assert_eq!(active["env"]["KEEP"], "yes");
    assert!(claude.join(".subswap-api.json").exists());

    // active manual_only 也可直接删：退出 API 模式并清本地，不再要求先 swap。
    let remove_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["rm", "deepseek"])
            .output()
            .unwrap(),
    );
    assert!(
        remove_stdout.contains("removed claude/deepseek"),
        "{remove_stdout}"
    );
    let restored: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(claude.join("settings.json")).unwrap()).unwrap();
    assert_eq!(restored["env"]["ANTHROPIC_MODEL"], "old-model");
    assert_eq!(restored["env"]["KEEP"], "yes");
    assert!(restored["env"].get("ANTHROPIC_BASE_URL").is_none());
    assert!(restored["env"].get("ANTHROPIC_AUTH_TOKEN").is_none());
    assert_eq!(restored["permissions"]["allow"][0], "Read");
    assert!(!claude.join(".subswap-api.json").exists());
    let registry_after = fs::read_to_string(&registry).unwrap();
    assert!(
        !registry_after.contains("deepseek"),
        "API account should be gone from registry: {registry_after}"
    );

    teardown_test_keychain(&tmp);
}

#[test]
fn volcengine_login_activates_official_defaults_and_restores_oauth_env() {
    // 顶层 volcengine 已搬进 Pi 抽屉：login 写入 Pi `auth.json` slot + `settings.json` 默认选择，
    // 不再碰 Claude `settings.json`；registry 侧为 `pi` provider。
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);
    let claude = tmp.path().join("claude");
    let pi_home = tmp.path().join("pi");
    let registry = app_config_dir(&tmp).join("registry.toml");

    // Claude 侧旧字段应原样保留（Pi 切换不碰它）。
    fs::create_dir_all(&claude).unwrap();
    fs::write(
        claude.join("settings.json"),
        r#"{"env":{"ANTHROPIC_MODEL":"old-model","KEEP":"yes"}}"#,
    )
    .unwrap();

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["login", "volcengine", "--", "ark-secret"])
            .output()
            .unwrap(),
    );
    assert!(stdout.contains("login → pi/"), "{stdout}");
    let saved = fs::read_to_string(&registry).unwrap();
    assert!(saved.contains("manual_only = true"), "{saved}");
    assert!(saved.contains("billing = \"flat\""), "{saved}");
    assert!(saved.contains("provider = \"pi\""), "{saved}");
    assert!(!saved.contains("\nprovider = \"volcengine\""), "{saved}");

    let auth_raw = fs::read_to_string(pi_home.join("auth.json")).unwrap();
    let auth: serde_json::Value = serde_json::from_str(&auth_raw).unwrap();
    assert_eq!(auth["volcengine"]["key"], "ark-secret");
    let settings_raw = fs::read_to_string(pi_home.join("settings.json")).unwrap();
    let settings: serde_json::Value = serde_json::from_str(&settings_raw).unwrap();
    assert_eq!(settings["defaultProvider"], "volcengine");
    assert_eq!(settings["defaultModel"], "kimi-k3.1-pro");

    // Claude 侧不受影响。
    let untouched: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(claude.join("settings.json")).unwrap()).unwrap();
    assert_eq!(untouched["env"]["ANTHROPIC_MODEL"], "old-model");
    assert!(untouched["env"].get("ANTHROPIC_BASE_URL").is_none());

    // 别名 ark 同样可用；重复导入同一 Key 不应新增账号。
    let stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["login", "ark", "--", "ark-secret"])
            .output()
            .unwrap(),
    );
    assert!(stdout.contains("login → pi/"), "{stdout}");

    // 删除 Pi volcengine slot 账号应清除 live slot。
    let volcengine_id = saved
        .lines()
        .find_map(|line| {
            let line = line.trim();
            line.strip_prefix("id = \"")?
                .strip_suffix('"')
                .map(str::to_string)
        })
        .expect("pi volcengine id in registry");
    assert_success(
        isolated_subswap(&tmp)
            .args(["rm", &format!("pi/{volcengine_id}")])
            .output()
            .unwrap(),
    );
    let auth_after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(pi_home.join("auth.json")).unwrap()).unwrap();
    assert!(auth_after.get("volcengine").is_none());

    teardown_test_keychain(&tmp);
}

#[cfg(target_os = "macos")]
#[test]
fn swapping_to_active_claude_account_preserves_live_keychain_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);
    let claude = tmp.path().join("claude");
    let registry = app_config_dir(&tmp).join("registry.toml");
    let credentials = app_data_dir(&tmp).join("credentials.json");
    let stale = r#"{"claudeAiOauth":{"accessToken":"stale-access","refreshToken":"stale-refresh","expiresAt":4102444800000}}"#;
    let live = r#"{"claudeAiOauth":{"accessToken":"live-access","refreshToken":"live-refresh","expiresAt":4102444800000}}"#;

    write(
        &registry,
        r#"[[accounts]]
provider = "claude"
id = "active@example.com"
label = "Active"
active = true
created_at = "2026-06-12T00:00:00Z"
priority = 100

[accounts.extra.oauth_account]
emailAddress = "active@example.com"
"#,
    );
    write(
        &credentials,
        &serde_json::json!({
            "claude:active@example.com:credentials_json": stale
        })
        .to_string(),
    );
    write(
        &claude.join(".claude.json"),
        r#"{"oauthAccount":{"emailAddress":"active@example.com"}}"#,
    );
    write(&claude.join(".credentials.json"), stale);
    write_test_keychain_credentials(&tmp, live);

    assert_success(
        isolated_subswap(&tmp)
            .args(["swap", "active@example.com"])
            .output()
            .unwrap(),
    );

    assert_eq!(read_test_keychain_credentials(&tmp), live);
    let stored: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(credentials).unwrap()).unwrap();
    assert_eq!(
        stored["claude:active@example.com:credentials_json"],
        serde_json::Value::String(live.into())
    );
    assert_eq!(
        fs::read_to_string(claude.join(".credentials.json")).unwrap(),
        stale
    );

    teardown_test_keychain(&tmp);
}

/// active Claude 号凭据过期时不发 usage 请求，也不拉起官方客户端代查（其 usage 请求会轮换 refresh token）。
#[cfg(unix)]
#[test]
fn expired_active_claude_quota_never_starts_native_client() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    let claude = tmp.path().join("claude");
    let expired = r#"{"claudeAiOauth":{"accessToken":"expired-access","refreshToken":"live-refresh","expiresAt":1000}}"#;
    write(
        &app_config_dir(&tmp).join("registry.toml"),
        r#"[[accounts]]
provider = "claude"
id = "active@example.com"
label = "Active"
active = true
created_at = "2026-06-12T00:00:00Z"
priority = 100
"#,
    );
    write(
        &app_data_dir(&tmp).join("credentials.json"),
        &serde_json::json!({ "claude:active@example.com:credentials_json": expired }).to_string(),
    );
    write(
        &claude.join(".claude.json"),
        r#"{"oauthAccount":{"emailAddress":"active@example.com"}}"#,
    );
    write(&claude.join(".credentials.json"), expired);
    #[cfg(target_os = "macos")]
    write_test_keychain_credentials(&tmp, expired);

    let bin = tmp.path().join("bin");
    let marker = tmp.path().join("native-started");
    let fake = bin.join("claude");
    write(
        &fake,
        // 版本探测不算启动客户端；早于已核实锁协议的版本必须保持零刷新。
        &format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.296 (Claude Code)'; exit 0; fi\ntouch '{}'\necho 9.9.9\n",
            marker.display()
        ),
    );
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    let stdout = assert_success(isolated_subswap(&tmp).env("PATH", path).output().unwrap());

    assert!(
        stdout.contains("credentials expired; open native client"),
        "{stdout}"
    );
    assert!(!marker.exists(), "quota query must not start Claude Code");
    #[cfg(target_os = "macos")]
    assert_eq!(read_test_keychain_credentials(&tmp), expired);
    teardown_test_keychain(&tmp);
}

// --- `subswap run kimi` 隔离运行：注册表驱动 dispatch（Task 11） ---

#[test]
fn run_kimi_unknown_account_reports_not_found() {
    let tmp = tempfile::tempdir().unwrap();
    // 命令面已注册 "kimi" provider（normalize_provider 接受），但账号不存在时应报「账号不存在」，
    // 而不是「unknown provider」或 clap 层面的用法错误——证明 `run kimi` 已完整接入命令面。
    let output = isolated_subswap(&tmp)
        .args(["run", "kimi", "ghost@example.com"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("account not found"),
        "expected account-not-found error, got: {stderr}"
    );
}

#[test]
fn run_kimi_materializes_isolated_credentials_via_generic_dispatch() {
    let tmp = tempfile::tempdir().unwrap();
    let registry = app_config_dir(&tmp).join("registry.toml");
    let credentials = app_data_dir(&tmp).join("credentials.json");

    write(
        &registry,
        r#"[[accounts]]
provider = "kimi"
id = "kimi-user"
label = "Kimi User"
active = false
created_at = "2026-07-01T00:00:00Z"
priority = 100
"#,
    );
    // KimiRuntime 用默认 store_field "blob"；key 格式 "{provider}:{account}:{field}"。
    write(
        &credentials,
        r#"{"kimi:kimi-user:blob":"{\"user_id\":\"kimi-user\",\"access_token\":\"AT\"}"}"#,
    );

    // 测试的断言依赖原生命令不存在；显式置空 PATH，避免开发机恰好安装 kimi-code 时
    // 进入其交互流程而把测试挂住。
    let output = isolated_subswap(&tmp)
        .env("PATH", tmp.path().join("missing-bin"))
        .args(["run", "kimi", "kimi-user"])
        .output()
        .unwrap();

    // 本机大概率没有 `kimi` 原生 CLI，预期最终在 spawn 阶段失败；但这必须发生在
    // materialize 成功、且已经通过 IsolatedProvider 算出 KIMI_CODE_HOME/native_cli 之后，
    // 证明 run.rs 的注册表驱动 dispatch（materialize/env_vars/native_cli 均查 ctx.isolated）
    // 对 kimi 完整生效，而不是像重构前那样落进 "isolation not supported for provider kimi"。
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("isolated KIMI_CODE_HOME="),
        "materialize/env_vars should have resolved KIMI_CODE_HOME via IsolatedProvider; stdout: {stdout}, stderr: {stderr}"
    );
    assert!(
        !stderr.contains("isolation not supported for provider kimi"),
        "kimi must be dispatched through ctx.isolated, not fall through to the unsupported branch: {stderr}"
    );
    if !output.status.success() {
        assert!(
            format!("{stdout}\n{stderr}").contains("failed to start `kimi`"),
            "expected native_cli dispatch to attempt spawning `kimi`; stdout: {stdout}, stderr: {stderr}"
        );
    }
}

#[test]
fn rm_live_account_signs_out_natively_and_stays_gone() {
    // `rm` 删的是当前原生登录账号时，一并从原生客户端登出（删 live 文件），
    // 下次默认入口不再把它收回来。
    let tmp = tempfile::tempdir().unwrap();
    let registry = app_config_dir(&tmp).join("registry.toml");
    let credentials = app_data_dir(&tmp).join("credentials.json");
    // Kimi 官方客户端真正落盘的「当前登录」凭证，独立于 subswap 自己的可切换副本。
    let live_cred = tmp
        .path()
        .join("kimi")
        .join("credentials")
        .join("kimi-code.json");

    write(
        &registry,
        r#"[[accounts]]
provider = "kimi"
id = "kimi-user"
label = "Kimi User"
active = true
created_at = "2026-07-01T00:00:00Z"
priority = 100
"#,
    );
    write(
        &credentials,
        r#"{"kimi:kimi-user:blob":"{\"user_id\":\"kimi-user\",\"access_token\":\"AT\"}"}"#,
    );
    // 运行时构造 header.{"user_id":"kimi-user"}.sig，让 parse_metadata 能从 JWT 里解出 user_id。
    let live_blob = serde_json::json!({
        "access_token": synthetic_jwt(serde_json::json!({"user_id": "kimi-user"}), "sig")
    })
    .to_string();
    write(&live_cred, &live_blob);

    let rm_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["rm", "kimi-user"])
            .output()
            .unwrap(),
    );
    assert!(rm_stdout.contains("removed kimi/kimi-user"), "{rm_stdout}");
    assert!(
        rm_stdout.contains("also signed out"),
        "rm must say the native client was signed out too: {rm_stdout}"
    );
    assert!(
        !live_cred.exists(),
        "live credential file must be gone after native sign-out"
    );

    let after_rm = fs::read_to_string(&registry).unwrap();
    assert!(
        !after_rm.contains("kimi-user"),
        "account must actually be removed from the registry: {after_rm}"
    );

    write(
        &app_config_dir(&tmp).join("config.toml"),
        "[quota]\nfetch_timeout_ms = 1\nfetch_retries = 0\n",
    );
    let default_stdout = assert_success(isolated_subswap(&tmp).output().unwrap());
    assert!(
        !default_stdout.contains("kimi-user"),
        "signed-out account must not be re-imported on the next run: {default_stdout}"
    );
}

#[test]
fn rm_commandcode_live_key_removes_live_file() {
    // 删的是当前原生登录的 Command Code key 时，一并清掉 live 的 auth.json。
    let tmp = tempfile::tempdir().unwrap();
    write_fast_quota_timeout(&tmp);
    let id = login_commandcode_key(&tmp, "cc-test-rm-0001");

    let live = tmp.path().join("commandcode").join("auth.json");
    assert!(live.exists(), "login must materialize the live auth.json");

    let rm_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["rm", &format!("commandcode/{id}")])
            .output()
            .unwrap(),
    );
    assert!(
        rm_stdout.contains(&format!("removed commandcode/{id}")),
        "{rm_stdout}"
    );
    assert!(
        rm_stdout.contains("also signed out"),
        "rm must say the native client was signed out too: {rm_stdout}"
    );
    assert!(
        !live.exists(),
        "live auth.json must be gone after native sign-out"
    );
}

#[test]
fn rm_codex_live_account_removes_live_file() {
    // 手工搭 live + registry + credentials fixture（不用 `login codex`，它会驱动原生交互登录）；
    // 删 live 账号时必须删掉 live 文件，下次默认入口不再收回。
    let tmp = tempfile::tempdir().unwrap();
    write_fast_quota_timeout(&tmp);
    let live_raw =
        r#"{"account_key":"key-rm","email":"rm-codex@example.com","chatgpt_account_id":"ca-rm"}"#;
    // 主键规则见 codex_files.rs：account_key > email > alias > chatgpt_account_id，故 id 为 key-rm。
    let live = tmp.path().join("codex").join("auth.json");
    write(&live, live_raw);
    write(
        &app_config_dir(&tmp).join("registry.toml"),
        r#"[[accounts]]
provider = "codex"
id = "key-rm"
label = "rm-codex@example.com"
active = true
created_at = "2026-07-01T00:00:00Z"
priority = 100
"#,
    );
    // Codex 的 store_field 是 auth_json，key 格式 "{provider}:{account}:{field}"。
    write(
        &app_data_dir(&tmp).join("credentials.json"),
        &serde_json::json!({ "codex:key-rm:auth_json": live_raw }).to_string(),
    );

    let rm_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["rm", "codex/key-rm"])
            .output()
            .unwrap(),
    );
    assert!(rm_stdout.contains("removed codex/key-rm"), "{rm_stdout}");
    assert!(
        rm_stdout.contains("also signed out"),
        "rm must say the native client was signed out too: {rm_stdout}"
    );
    assert!(
        !live.exists(),
        "live auth.json must be gone after native sign-out"
    );

    let default_stdout = assert_success(isolated_subswap(&tmp).output().unwrap());
    assert!(
        !default_stdout.contains("key-rm") && !default_stdout.contains("rm-codex@example.com"),
        "signed-out account must not be re-imported on the next run: {default_stdout}"
    );
}

#[test]
fn rm_claude_live_oauth_signs_out() {
    // 删的是当前原生登录的 Claude OAuth 账号时，清掉 .credentials.json 并摘掉
    // .claude.json 里的 oauthAccount（projects 等其他字段保留），下次默认入口不再收回。
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);
    let claude = tmp.path().join("claude");
    let creds_raw = r#"{"claudeAiOauth":{"accessToken":"AT","refreshToken":"RT"}}"#;
    write(&claude.join(".credentials.json"), creds_raw);
    write(
        &claude.join(".claude.json"),
        r#"{"projects":[],"oauthAccount":{"emailAddress":"live-rm@example.com"}}"#,
    );
    write(
        &app_config_dir(&tmp).join("registry.toml"),
        r#"[[accounts]]
provider = "claude"
id = "live-rm@example.com"
label = "live-rm@example.com"
active = true
created_at = "2026-07-01T00:00:00Z"
priority = 100

[accounts.extra.oauth_account]
emailAddress = "live-rm@example.com"
"#,
    );
    write(
        &app_data_dir(&tmp).join("credentials.json"),
        &serde_json::json!({ "claude:live-rm@example.com:credentials_json": creds_raw })
            .to_string(),
    );

    let rm_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["rm", "live-rm@example.com"])
            .output()
            .unwrap(),
    );
    assert!(
        rm_stdout.contains("removed claude/live-rm@example.com"),
        "{rm_stdout}"
    );
    assert!(
        rm_stdout.contains("also signed out"),
        "rm must say the native client was signed out too: {rm_stdout}"
    );
    assert!(
        !claude.join(".credentials.json").exists(),
        ".credentials.json must be gone after native sign-out"
    );
    let global: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(claude.join(".claude.json")).unwrap()).unwrap();
    assert!(
        global.get("oauthAccount").is_none(),
        "oauthAccount must be removed from .claude.json: {global}"
    );
    assert!(
        global.get("projects").is_some(),
        "other .claude.json fields must be preserved: {global}"
    );

    let default_stdout = assert_success(isolated_subswap(&tmp).output().unwrap());
    assert!(
        !default_stdout.contains("live-rm@example.com"),
        "signed-out account must not be re-imported on the next run: {default_stdout}"
    );

    teardown_test_keychain(&tmp);
}

#[test]
fn rm_cursor_agent_live_clears_tokens() {
    // agent 文件后端：删 live 账号时清掉 auth.json 的令牌字段与 cli-config.json 的
    // authInfo，下次默认入口不再收回。isolated_subswap 默认强制走桌面版，
    // 这里必须去掉该覆盖并指向 agent 文件后端。
    let tmp = tempfile::tempdir().unwrap();
    write_fast_quota_timeout(&tmp);
    let auth_json = tmp.path().join("cursor-agent").join("auth.json");
    let cli_config = tmp.path().join("cursor-agent").join("cli-config.json");
    // 运行时构造 JWT payload {"sub":"auth0|user_x"}，与 authInfo 的 authId 一致才是同一账号。
    let auth_blob = serde_json::json!({
        "accessToken": synthetic_jwt(serde_json::json!({"sub": "auth0|user_x"}), "sig"),
        "refreshToken": "rr",
    })
    .to_string();
    write(&auth_json, &auth_blob);
    write(
        &cli_config,
        r#"{"authInfo":{"email":"x@example.com","authId":"auth0|user_x"}}"#,
    );

    let login_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["login", "cursor"])
            .env_remove("SUBSWAP_CURSOR_STATE_DB_PATH")
            .env("SUBSWAP_CURSOR_AGENT_AUTH_PATH", &auth_json)
            .env("SUBSWAP_CURSOR_AGENT_CONFIG_PATH", &cli_config)
            .output()
            .unwrap(),
    );
    let id = first_action_line(&login_stdout)
        .strip_prefix("login → cursor/")
        .unwrap_or_else(|| panic!("unexpected cursor login output: {login_stdout}"))
        .to_string();

    let rm_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["rm", &format!("cursor/{id}")])
            .env_remove("SUBSWAP_CURSOR_STATE_DB_PATH")
            .env("SUBSWAP_CURSOR_AGENT_AUTH_PATH", &auth_json)
            .env("SUBSWAP_CURSOR_AGENT_CONFIG_PATH", &cli_config)
            .output()
            .unwrap(),
    );
    assert!(
        rm_stdout.contains(&format!("removed cursor/{id}")),
        "{rm_stdout}"
    );
    assert!(
        rm_stdout.contains("also signed out"),
        "rm must say the native client was signed out too: {rm_stdout}"
    );
    let auth_after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&auth_json).unwrap()).unwrap();
    assert!(
        auth_after.get("accessToken").is_none(),
        "agent accessToken must be cleared on sign-out: {auth_after}"
    );
    let config_after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&cli_config).unwrap()).unwrap();
    assert!(
        config_after.get("authInfo").is_none(),
        "agent authInfo must be cleared on sign-out: {config_after}"
    );

    let default_stdout = assert_success(
        isolated_subswap(&tmp)
            .env_remove("SUBSWAP_CURSOR_STATE_DB_PATH")
            .env("SUBSWAP_CURSOR_AGENT_AUTH_PATH", &auth_json)
            .env("SUBSWAP_CURSOR_AGENT_CONFIG_PATH", &cli_config)
            .output()
            .unwrap(),
    );
    assert!(
        !default_stdout.contains(&id),
        "signed-out account must not be re-imported on the next run: {default_stdout}"
    );
}

#[test]
fn rm_and_swap_reprint_the_status_overview() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    write_fast_quota_timeout(&tmp);

    assert_success(
        isolated_subswap(&tmp)
            .args([
                "add-api",
                "claude",
                "--preset",
                "custom",
                "--id",
                "keep",
                "--name",
                "Keep",
                "--endpoint",
                "https://example.com/keep",
                "--api-key",
                "keep-secret",
                "--auth",
                "bearer",
                "--model",
                "keep-model",
                "--yes",
            ])
            .output()
            .unwrap(),
    );
    assert_success(
        isolated_subswap(&tmp)
            .args([
                "add-api",
                "claude",
                "--preset",
                "custom",
                "--id",
                "gone",
                "--name",
                "Gone",
                "--endpoint",
                "https://example.com/gone",
                "--api-key",
                "gone-secret",
                "--auth",
                "bearer",
                "--model",
                "gone-model",
                "--yes",
            ])
            .output()
            .unwrap(),
    );

    let rm_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["rm", "gone"])
            .output()
            .unwrap(),
    );
    assert!(rm_stdout.contains("removed claude/gone"), "{rm_stdout}");
    assert!(
        rm_stdout.contains("Keep"),
        "rm should reprint the remaining account overview: {rm_stdout}"
    );
    assert!(
        !rm_stdout.lines().any(|line| {
            let trimmed = line.trim();
            trimmed.contains("Gone") && !trimmed.starts_with("removed ")
        }),
        "deleted account must not remain in the overview: {rm_stdout}"
    );

    let swap_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["swap", "keep"])
            .output()
            .unwrap(),
    );
    assert!(swap_stdout.contains("swap → claude/keep"), "{swap_stdout}");
    assert!(
        swap_stdout.contains("Keep"),
        "swap should reprint the account overview: {swap_stdout}"
    );

    teardown_test_keychain(&tmp);
}

#[test]
fn login_opencode_imports_go_key_and_preserves_other_providers() {
    let tmp = tempfile::tempdir().unwrap();
    write_fast_quota_timeout(&tmp);
    let auth = tmp.path().join("opencode").join("auth.json");
    write(
        &auth,
        r#"{"openai":{"type":"api","key":"sk-keep"},"opencode-go":{"type":"api","key":"sk-test-key-1234"}}"#,
    );

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["login", "opencode-api-key"])
            .output()
            .unwrap(),
    );
    assert!(
        stdout.contains("login → opencode-api-key/go-"),
        "expected imported OpenCode Go account, got: {stdout}"
    );

    let live: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(live["openai"]["key"], "sk-keep");
    assert_eq!(live["opencode-go"]["key"], "sk-test-key-1234");
}

/// 官方 Console 与 Go key 独立：fixture `opencode.db` 里有一个 active Console
/// 凭证时，`login opencode` 应导入 Console 账号，且不把 token
/// 写进 subswap credential store。
#[test]
fn login_opencode_prefers_console_login_without_storing_secret() {
    let tmp = tempfile::tempdir().unwrap();
    write_fast_quota_timeout(&tmp);
    let home = tmp.path().join("opencode");
    fs::create_dir_all(&home).unwrap();
    let db = home.join("opencode.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE credential (
            id TEXT PRIMARY KEY, integration_id TEXT, label TEXT NOT NULL,
            value TEXT NOT NULL, connector_id TEXT, method_id TEXT, active INTEGER,
            time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL
        );",
    )
    .unwrap();
    let value = serde_json::json!({
        "type": "oauth",
        "methodID": "device",
        "access": "tok_console_fake",
        "refresh": "refresh_fake",
        "expires": 9999999999999i64,
        "metadata": {
            "accountID": "user_test",
            "email": "console-test@example.com",
            "orgID": "wrk_test123",
            "orgName": "TestOrg",
            "server": "https://opencode.ai/console",
        },
    })
    .to_string();
    conn.execute(
        "INSERT INTO credential
         (id, integration_id, label, value, method_id, active, time_created, time_updated)
         VALUES ('cred_test', 'opencode', 'Default', ?1, 'device', 1, 1, 1)",
        rusqlite::params![value],
    )
    .unwrap();
    drop(conn);

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["login", "opencode"])
            .output()
            .unwrap(),
    );
    assert!(
        stdout.contains("login → opencode/console-user_test-wrk_test123"),
        "expected imported Console account, got: {stdout}"
    );

    // registry 记元数据 …
    let registry = fs::read_to_string(app_data_dir(&tmp).join("registry.toml"))
        .or_else(|_| fs::read_to_string(app_config_dir(&tmp).join("registry.toml")))
        .unwrap_or_default();
    assert!(
        registry.contains("console-user_test-wrk_test123"),
        "registry should track the Console account: {registry}"
    );
    // … 但 secret 绝不落 subswap store。
    let mut store_leaked = false;
    for entry in walk_files(&tmp.path().join("subswap")) {
        if entry.extension().and_then(|e| e.to_str()) == Some("toml")
            || entry
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .contains("credential")
        {
            if let Ok(text) = fs::read_to_string(&entry) {
                if text.contains("tok_console_fake") {
                    store_leaked = true;
                }
            }
        }
    }
    assert!(!store_leaked, "Console token must not be stored by subswap");
}

#[test]
fn v2_inactive_go_key_stays_visible_without_becoming_active() {
    let tmp = tempfile::tempdir().unwrap();
    let former_active_id = login_opencode_key(&tmp, "sk-test-inactive");
    let home = tmp.path().join("opencode");
    fs::create_dir_all(&home).unwrap();
    let db = rusqlite::Connection::open(home.join("opencode.db")).unwrap();
    db.execute_batch("CREATE TABLE credential (id TEXT, integration_id TEXT, value TEXT, active INTEGER); INSERT INTO credential VALUES ('go_cred', 'opencode-go', '{\"type\":\"key\",\"key\":\"sk-test-inactive\"}', 0);").unwrap();
    drop(db);
    let mut bodies = HashMap::new();
    bodies.insert(
        "sk-test-inactive".into(),
        (200, OPENCODE_HEALTHY_USAGE.into()),
    );
    let server = KeyedUsageServer::start(bodies);
    write(
        &app_config_dir(&tmp).join("config.toml"),
        "[quota]\nmin_refresh_interval_ms = 0\nfetch_retries = 0\n",
    );

    let json = assert_success(
        isolated_subswap(&tmp)
            .args(["--json"])
            .env("SUBSWAP_OPENCODE_GO_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    let rows: serde_json::Value = serde_json::from_str(&json).unwrap();
    let key = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["provider"] == "opencode-api-key" && row["id"] == former_active_id)
        .unwrap();
    assert_eq!(key["active"], false);
    assert_eq!(key["fetch_state"], "ready", "{key:?}");
    assert!(key["quotas"].as_array().is_some_and(|q| !q.is_empty()));

    let out = assert_success(
        isolated_subswap(&tmp)
            .args(["login", "opencode-api-key", "--json"])
            .env("SUBSWAP_OPENCODE_GO_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    assert!(
        out.contains("none active"),
        "inactive key should import without fake activation: {out}"
    );
}

fn walk_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk_files(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn run_opencode_unknown_account_reports_not_found() {
    let tmp = tempfile::tempdir().unwrap();
    let output = isolated_subswap(&tmp)
        .args(["run", "opencode", "ghost-go"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("account not found"),
        "expected account-not-found error, got: {stderr}"
    );
}

#[test]
fn v2_opencode_key_isolation_fails_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let id = login_opencode_key(&tmp, "sk-test-key-1234");
    let db = rusqlite::Connection::open(tmp.path().join("opencode/opencode.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE credential (id TEXT, integration_id TEXT, value TEXT, active INTEGER);",
    )
    .unwrap();
    drop(db);

    let env_out = isolated_subswap(&tmp).args(["env", &id]).output().unwrap();
    assert!(!env_out.status.success());
    assert!(
        String::from_utf8_lossy(&env_out.stderr)
            .contains("OpenCode V2 API key isolation is unavailable"),
        "{}",
        String::from_utf8_lossy(&env_out.stderr)
    );
    assert!(env_out.stdout.is_empty());

    let output = isolated_subswap(&tmp)
        .args(["run", "opencode-api-key", &id, "--", "--version"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("OpenCode V2 API key isolation is unavailable"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("run →"));
}

const OPENCODE_EXHAUSTED_KEY: &str = "sk-test-exhausted-0000";
const OPENCODE_HEALTHY_KEY: &str = "sk-test-healthy-9999";
const OPENCODE_DEAD_KEY: &str = "sk-test-deadkey-1111";
const OPENCODE_EXHAUSTED_USAGE: &str = r#"{"usage":{"rolling":{"status":"rate-limited","percent":100},"weekly":{"status":"ok","percent":3},"monthly":{"status":"ok","percent":1}}}"#;
const OPENCODE_HEALTHY_USAGE: &str = r#"{"usage":{"rolling":{"status":"ok","percent":4},"weekly":{"status":"ok","percent":3},"monthly":{"status":"ok","percent":1}}}"#;

fn login_opencode_key(tmp: &tempfile::TempDir, key: &str) -> String {
    write_fast_quota_timeout(tmp);
    let stdout = assert_success(
        isolated_subswap(tmp)
            .args(["login", "opencode-api-key", "--", key])
            .output()
            .unwrap(),
    );
    first_action_line(&stdout)
        .strip_prefix("login → opencode-api-key/")
        .unwrap_or_else(|| panic!("unexpected login output: {stdout}"))
        .to_string()
}

#[test]
fn default_entry_never_auto_swaps_opencode_api_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let auth = tmp.path().join("opencode").join("auth.json");
    write(&auth, r#"{"openai":{"type":"api","key":"sk-keep-other"}}"#);

    let exhausted_id = login_opencode_key(&tmp, OPENCODE_EXHAUSTED_KEY);
    let healthy_id = login_opencode_key(&tmp, OPENCODE_HEALTHY_KEY);
    assert_ne!(exhausted_id, healthy_id);

    assert_success(
        isolated_subswap(&tmp)
            .args(["swap", &format!("opencode-api-key/{exhausted_id}")])
            .output()
            .unwrap(),
    );

    let mut bodies = HashMap::new();
    bodies.insert(
        OPENCODE_EXHAUSTED_KEY.to_string(),
        (200_u16, OPENCODE_EXHAUSTED_USAGE.to_string()),
    );
    bodies.insert(
        OPENCODE_HEALTHY_KEY.to_string(),
        (200, OPENCODE_HEALTHY_USAGE.to_string()),
    );
    let server = KeyedUsageServer::start(bodies);

    write(
        &app_config_dir(&tmp).join("config.toml"),
        "[quota]\nmin_refresh_interval_ms = 0\nfetch_retries = 0\n[auto_swap]\nmanual_hold_ms = 0\n",
    );

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .env("SUBSWAP_OPENCODE_GO_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    assert!(
        !stdout.contains("auto: swapped to sk-…9999"),
        "Go keys must stay manual-only even when the active key is exhausted: {stdout}"
    );

    let live: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(live["openai"]["key"], "sk-keep-other");
    assert_eq!(live["opencode-go"]["key"], OPENCODE_EXHAUSTED_KEY);
}

#[test]
fn default_entry_does_not_auto_swap_opencode_to_401_key() {
    let tmp = tempfile::tempdir().unwrap();
    let auth = tmp.path().join("opencode").join("auth.json");

    let exhausted_id = login_opencode_key(&tmp, OPENCODE_EXHAUSTED_KEY);
    let _dead_id = login_opencode_key(&tmp, OPENCODE_DEAD_KEY);
    assert_success(
        isolated_subswap(&tmp)
            .args(["swap", &format!("opencode-api-key/{exhausted_id}")])
            .output()
            .unwrap(),
    );

    let mut bodies = HashMap::new();
    bodies.insert(
        OPENCODE_EXHAUSTED_KEY.to_string(),
        (200_u16, OPENCODE_EXHAUSTED_USAGE.to_string()),
    );
    bodies.insert(
        OPENCODE_DEAD_KEY.to_string(),
        (401, r#"{"error":"invalid_api_key"}"#.to_string()),
    );
    let server = KeyedUsageServer::start(bodies);

    write(
        &app_config_dir(&tmp).join("config.toml"),
        "[quota]\nmin_refresh_interval_ms = 0\nfetch_retries = 0\n[auto_swap]\nmanual_hold_ms = 0\n",
    );

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .env("SUBSWAP_OPENCODE_GO_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    assert!(
        !stdout.contains("auto: swapped"),
        "401 Go key must not become an auto-swap target: {stdout}"
    );

    let live: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(live["opencode-go"]["key"], OPENCODE_EXHAUSTED_KEY);
}

#[cfg(unix)]
#[test]
fn default_entry_auto_swaps_only_console_accounts() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("opencode");
    fs::create_dir_all(&home).unwrap();
    let db_path = home.join("opencode.db");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute_batch("CREATE TABLE credential (id TEXT PRIMARY KEY, integration_id TEXT, label TEXT, value TEXT, active INTEGER);").unwrap();
    for (id, integration, value, active) in [
        (
            "console_a",
            "opencode",
            serde_json::json!({"access":"tok_console_a","metadata":{"accountID":"user_a","orgID":"wrk_shared","email":"a@example.com","server":"https://opencode.ai/console"}}),
            1,
        ),
        (
            "console_b",
            "opencode",
            serde_json::json!({"access":"tok_console_b","metadata":{"accountID":"user_b","orgID":"wrk_shared","email":"b@example.com","server":"https://opencode.ai/console"}}),
            0,
        ),
        (
            "go_key",
            "opencode-go",
            serde_json::json!({"type":"api","key":"sk-test-go-key"}),
            1,
        ),
        (
            "go_key_b",
            "opencode-go",
            serde_json::json!({"type":"api","key":"sk-test-go-key-b"}),
            0,
        ),
    ] {
        conn.execute(
            "INSERT INTO credential VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![id, integration, id, value.to_string(), active],
        )
        .unwrap();
    }
    drop(conn);

    let bin = tmp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let fake = bin.join("opencode");
    fs::write(&fake, r#"#!/usr/bin/env python3
import os, sqlite3, sys
args = sys.argv[1:]
if args == ['--version']:
    print('opencode v2.0.16')
    sys.exit(0)
if len(args) == 4 and args[:2] == ['auth', 'switch']:
    db = os.path.join(os.environ['XDG_DATA_HOME'], 'opencode', 'opencode.db')
    with sqlite3.connect(db) as conn:
        conn.execute('UPDATE credential SET active = CASE WHEN id = ? THEN 1 ELSE 0 END WHERE integration_id = ?', (args[3], args[2]))
    sys.exit(0)
sys.exit(2)
"#).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();

    let exhausted =
        r#"{"access":{"meters":{"fiveHour":{"usedMicroCents":"100","limitMicroCents":"100"}}}}"#;
    let healthy =
        r#"{"access":{"meters":{"fiveHour":{"usedMicroCents":"3","limitMicroCents":"100"}}}}"#;
    let mut bodies = HashMap::new();
    bodies.insert("tok_console_a".to_string(), (200, exhausted.to_string()));
    bodies.insert("tok_console_b".to_string(), (200, healthy.to_string()));
    bodies.insert(
        "sk-test-go-key".to_string(),
        (200, OPENCODE_HEALTHY_USAGE.to_string()),
    );
    bodies.insert(
        "sk-test-go-key-b".to_string(),
        (200, OPENCODE_HEALTHY_USAGE.to_string()),
    );
    let server = KeyedUsageServer::start(bodies);
    write(&app_config_dir(&tmp).join("config.toml"), "[quota]\nmin_refresh_interval_ms = 0\nfetch_retries = 0\n[auto_swap]\nmanual_hold_ms = 0\n");
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let stdout = assert_success(
        isolated_subswap(&tmp)
            .env("PATH", &path)
            .env("SUBSWAP_OPENCODE_CONSOLE_BASE", server.base_url())
            .env("SUBSWAP_OPENCODE_GO_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    assert!(
        stdout.contains("auto: swapped to b@example.com"),
        "expected Console-only auto swap: {stdout}"
    );
    assert!(
        stdout.contains("opencode-api-key"),
        "Go key should have a separate section: {stdout}"
    );
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let selected_console: String = conn
        .query_row(
            "SELECT id FROM credential WHERE integration_id = 'opencode' AND active = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let selected_go: String = conn
        .query_row(
            "SELECT id FROM credential WHERE integration_id = 'opencode-go' AND active = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(selected_console, "console_b");
    assert_eq!(selected_go, "go_key");

    let json_text = assert_success(
        isolated_subswap(&tmp)
            .args(["--json"])
            .env("PATH", &path)
            .env("SUBSWAP_OPENCODE_CONSOLE_BASE", server.base_url())
            .env("SUBSWAP_OPENCODE_GO_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    let rows: serde_json::Value = serde_json::from_str(&json_text).unwrap();
    let key_b = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["provider"] == "opencode-api-key"
                && row["label"].as_str().unwrap_or_default().ends_with("ey-b")
        })
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_success(
        isolated_subswap(&tmp)
            .args(["swap", &format!("opencode-api-key/{key_b}"), "--json"])
            .env("PATH", path)
            .env("SUBSWAP_OPENCODE_CONSOLE_BASE", server.base_url())
            .env("SUBSWAP_OPENCODE_GO_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    let selected_go: String = conn
        .query_row(
            "SELECT id FROM credential WHERE integration_id = 'opencode-go' AND active = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        selected_go, "go_key_b",
        "V2 manual selection must change the official credential"
    );
}

#[cfg(unix)]
#[test]
fn rm_opencode_api_key_disconnects_official_credential_and_stays_gone() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    // 用户现场：registry 里有这把 Key，官方库里仍连着它（parked）。
    let id = login_opencode_key(&tmp, "sk-test-rm-key");
    let home = tmp.path().join("opencode");
    let db_path = home.join("opencode.db");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute_batch("CREATE TABLE credential (id TEXT PRIMARY KEY, integration_id TEXT, label TEXT, value TEXT, active INTEGER);").unwrap();
    conn.execute(
        "INSERT INTO credential VALUES ('go_cred_rm', 'opencode-go', 'API key', '{\"type\":\"api\",\"key\":\"sk-test-rm-key\"}', 0)",
        [],
    )
    .unwrap();
    drop(conn);

    let bin = tmp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let fake = bin.join("opencode");
    fs::write(&fake, r#"#!/usr/bin/env python3
import os, sqlite3, sys
args = sys.argv[1:]
if args == ['--version']:
    print('opencode v2.0.16')
    sys.exit(0)
if len(args) == 4 and args[:3] == ['auth', 'logout', 'opencode-go']:
    db = os.path.join(os.environ['XDG_DATA_HOME'], 'opencode', 'opencode.db')
    with sqlite3.connect(db) as conn:
        conn.execute('DELETE FROM credential WHERE integration_id = ? AND id = ?', (args[2], args[3]))
    sys.exit(0)
sys.exit(2)
"#).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());

    let rm_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["rm", &format!("opencode-api-key/{id}")])
            .env("PATH", &path)
            .output()
            .unwrap(),
    );
    assert!(
        rm_stdout.contains(&format!("removed opencode-api-key/{id}")),
        "{rm_stdout}"
    );
    assert!(
        rm_stdout.contains("also signed out"),
        "rm must say the official credential is gone too: {rm_stdout}"
    );

    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM credential WHERE integration_id = 'opencode-go'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 0, "official credential must be gone");

    // 下一次默认入口不得复活。
    let stdout = assert_success(isolated_subswap(&tmp).env("PATH", &path).output().unwrap());
    assert!(
        !stdout.contains(&id),
        "removed Go key must not be re-imported on the next run: {stdout}"
    );
}

#[test]
fn rm_v1_opencode_api_key_clears_live_slot_and_keeps_neighbors() {
    let tmp = tempfile::tempdir().unwrap();
    let auth = tmp.path().join("opencode").join("auth.json");
    write(&auth, r#"{"openai":{"type":"api","key":"sk-keep-other"}}"#);
    let id = login_opencode_key(&tmp, "sk-test-rm-v1-key");

    let rm_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["rm", &format!("opencode-api-key/{id}")])
            .output()
            .unwrap(),
    );
    assert!(
        rm_stdout.contains(&format!("removed opencode-api-key/{id}")),
        "{rm_stdout}"
    );

    let live: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(live["openai"]["key"], "sk-keep-other");
    assert!(
        live.get("opencode-go").is_none(),
        "V1 live slot must be cleared: {live}"
    );
}

#[test]
fn login_commandcode_imports_api_key() {
    let tmp = tempfile::tempdir().unwrap();
    write_fast_quota_timeout(&tmp);

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["login", "commandcode", "--", "cc-test-key-1234"])
            .output()
            .unwrap(),
    );
    assert!(
        stdout.contains("login → commandcode/cc-"),
        "expected imported Command Code account, got: {stdout}"
    );

    let auth = tmp.path().join("commandcode").join("auth.json");
    let live: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(live["apiKey"], "cc-test-key-1234");
}

#[test]
fn run_commandcode_unknown_account_reports_not_found() {
    let tmp = tempfile::tempdir().unwrap();
    let output = isolated_subswap(&tmp)
        .args(["run", "commandcode", "ghost-cc"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("account not found"),
        "expected account-not-found error, got: {stderr}"
    );
}

/// 清掉 setup 阶段故意制造/可能受时序影响的额度测量与退避。
///
/// Command Code 的这些用例只验证「最终默认入口面对指定 mock 响应时的自动切换」；
/// 登录/切号后的状态面查询不是断言对象，但会把失败退避或旧观测持久化到
/// `quota_cache.json` 与 `quota_collection/`。清掉它们可避免 setup 的副作用污染
/// 最终断言，同时不绕过生产请求下限（最终运行仍走完整协调器与真实 mock 请求）。
fn clear_quota_measurements(tmp: &tempfile::TempDir) {
    let cache = app_root(tmp).join("cache");
    let _ = fs::remove_file(cache.join("quota_cache.json"));
    let _ = fs::remove_file(cache.join("quota_cache.json.lock"));
    let _ = fs::remove_dir_all(cache.join("quota_collection"));
}

fn login_commandcode_key(tmp: &tempfile::TempDir, key: &str) -> String {
    login_commandcode_key_at(tmp, key, OFFLINE_COMMANDCODE_BASE)
}

fn login_commandcode_key_at(tmp: &tempfile::TempDir, key: &str, base: &str) -> String {
    let stdout = assert_success(
        isolated_subswap(tmp)
            .args(["login", "commandcode", "--", key])
            .env("SUBSWAP_COMMANDCODE_BASE", base)
            .output()
            .unwrap(),
    );
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("login → commandcode/"))
        .unwrap_or_else(|| panic!("missing commandcode login id in: {stdout}"))
        .to_string()
}

const COMMANDCODE_EXHAUSTED_KEY: &str = "cc-test-exhausted-0000";
const COMMANDCODE_HEALTHY_KEY: &str = "cc-test-healthy-9999";
const COMMANDCODE_DEAD_KEY: &str = "cc-test-deadkey-1111";

/// 生成相对当前时间有效的 reset 时间，避免固定时间戳变成过去的 `reset now`。
fn commandcode_credits(
    monthly_credits: f64,
    five_hour_used: f64,
    five_hour_cap: f64,
    five_hour_exceeded: bool,
    weekly_used: f64,
) -> String {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let five_hour_reset = now_ms + 4 * 60 * 60 * 1000;
    let weekly_reset = now_ms + 6 * 24 * 60 * 60 * 1000;
    serde_json::json!({
        "credits": {
            "monthlyCredits": monthly_credits,
            "purchasedCredits": 0,
            "freeCredits": 0,
        },
        "windowLimits": {
            "fiveHour": {
                "used": five_hour_used,
                "cap": five_hour_cap,
                "exceeded": five_hour_exceeded,
                "resetAt": five_hour_reset,
            },
            "weekly": {
                "used": weekly_used,
                "cap": 6,
                "exceeded": false,
                "resetAt": weekly_reset,
            },
        },
    })
    .to_string()
}

fn commandcode_exhausted_credits() -> String {
    commandcode_credits(0.0, 3.0, 3.0, true, 1.0)
}

fn commandcode_healthy_credits() -> String {
    commandcode_credits(8.68, 0.12, 3.0, false, 1.32)
}

#[test]
fn default_entry_auto_swaps_exhausted_commandcode() {
    let tmp = tempfile::tempdir().unwrap();
    let mut bodies = HashMap::new();
    bodies.insert(
        COMMANDCODE_EXHAUSTED_KEY.to_string(),
        (200_u16, commandcode_exhausted_credits()),
    );
    bodies.insert(
        COMMANDCODE_HEALTHY_KEY.to_string(),
        (200, commandcode_healthy_credits()),
    );
    // setup 的 login/swap 后状态面也必须打本地 mock，绝不能拿合成 key 访问生产端点。
    let server = KeyedUsageServer::start(bodies);
    write_local_mock_quota_config(&tmp);
    let exhausted_id = login_commandcode_key_at(&tmp, COMMANDCODE_EXHAUSTED_KEY, server.base_url());
    let healthy_id = login_commandcode_key_at(&tmp, COMMANDCODE_HEALTHY_KEY, server.base_url());
    assert_ne!(exhausted_id, healthy_id);

    assert_success(
        isolated_subswap(&tmp)
            .args(["swap", &format!("commandcode/{exhausted_id}")])
            .env("SUBSWAP_COMMANDCODE_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    clear_quota_measurements(&tmp);

    write(
        &app_config_dir(&tmp).join("config.toml"),
        "[quota]\nmin_refresh_interval_ms = 0\nfetch_retries = 0\n[auto_swap]\nmanual_hold_ms = 0\n",
    );

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .env("SUBSWAP_COMMANDCODE_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    assert!(
        stdout.contains("auto: swapped to cc-…9999"),
        "exhausted Command Code 5h window must auto-swap to the healthy key: {stdout}"
    );

    let auth = tmp.path().join("commandcode").join("auth.json");
    let live: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(live["apiKey"], COMMANDCODE_HEALTHY_KEY);
}

#[test]
fn status_refresh_collects_without_auto_swap() {
    assert_refresh_without_auto_swap(false);
}

#[test]
fn status_stream_starts_with_cache_then_emits_each_observation_without_swapping() {
    assert_refresh_without_auto_swap(true);
}

fn assert_refresh_without_auto_swap(stream: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let mut bodies = HashMap::new();
    bodies.insert(
        COMMANDCODE_EXHAUSTED_KEY.to_string(),
        (200_u16, commandcode_exhausted_credits()),
    );
    bodies.insert(
        COMMANDCODE_HEALTHY_KEY.to_string(),
        (200, commandcode_healthy_credits()),
    );
    let server = KeyedUsageServer::start(bodies);
    write_local_mock_quota_config(&tmp);
    let exhausted_id = login_commandcode_key_at(&tmp, COMMANDCODE_EXHAUSTED_KEY, server.base_url());
    let healthy_id = login_commandcode_key_at(&tmp, COMMANDCODE_HEALTHY_KEY, server.base_url());
    assert_success(
        isolated_subswap(&tmp)
            .args(["swap", &format!("commandcode/{exhausted_id}")])
            .env("SUBSWAP_COMMANDCODE_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    clear_quota_measurements(&tmp);
    write(
        &app_config_dir(&tmp).join("config.toml"),
        "[quota]\nmin_refresh_interval_ms = 0\nfetch_retries = 0\n[auto_swap]\nmanual_hold_ms = 0\n",
    );

    // 缓存已清空：只有 --refresh 真经共享采集器拿到新观测，输出才可能是 ready。
    // 即使 active 已明确耗尽且候选健康，这个显式读取入口也绝不能像默认入口一样切号。
    let mut command = isolated_subswap(&tmp);
    command
        .args(["status", "--json", "--no-metrics", "--refresh"])
        .env("SUBSWAP_COMMANDCODE_BASE", server.base_url());
    if stream {
        command.arg("--stream");
    }
    let stdout = assert_success(command.output().unwrap());
    let snapshot: serde_json::Value = if stream {
        let mut frames = stdout
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
        for ready in 0..2 {
            let frame = frames.next().expect("missing incremental status snapshot");
            assert_eq!(frame["schema_version"], 1);
            let accounts = frame["accounts"].as_array().unwrap();
            assert_eq!(
                accounts
                    .iter()
                    .filter(|a| a["cached_at"].is_string())
                    .count(),
                ready
            );
            assert!(accounts
                .iter()
                .any(|a| a["id"] == exhausted_id && a["active"] == true));
        }
        let final_frame = frames.next().expect("missing final status snapshot");
        assert!(
            frames.next().is_none(),
            "unchanged snapshots must not be emitted"
        );
        final_frame
    } else {
        serde_json::from_str(&stdout).unwrap()
    };
    assert_eq!(snapshot["schema_version"], 1);
    assert!(snapshot.get("request_metrics").is_none());
    let accounts = snapshot["accounts"].as_array().unwrap();
    let active = accounts
        .iter()
        .find(|account| account["id"] == exhausted_id)
        .unwrap();
    let candidate = accounts
        .iter()
        .find(|account| account["id"] == healthy_id)
        .unwrap();
    assert_eq!(active["active"], true);
    assert_eq!(candidate["active"], false);
    assert_eq!(active["fetch_state"], "ready");
    assert_eq!(candidate["fetch_state"], "ready");
    assert!(active["cached_at"].is_string());

    let auth = tmp.path().join("commandcode").join("auth.json");
    let live: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(live["apiKey"], COMMANDCODE_EXHAUSTED_KEY);
}

#[test]
fn default_entry_does_not_auto_swap_commandcode_to_401_key() {
    let tmp = tempfile::tempdir().unwrap();
    let mut bodies = HashMap::new();
    bodies.insert(
        COMMANDCODE_EXHAUSTED_KEY.to_string(),
        (200_u16, commandcode_exhausted_credits()),
    );
    bodies.insert(
        COMMANDCODE_DEAD_KEY.to_string(),
        (401, r#"{"error":"invalid_api_key"}"#.into()),
    );
    let server = KeyedUsageServer::start(bodies);
    write_local_mock_quota_config(&tmp);
    let exhausted_id = login_commandcode_key_at(&tmp, COMMANDCODE_EXHAUSTED_KEY, server.base_url());
    let _dead_id = login_commandcode_key_at(&tmp, COMMANDCODE_DEAD_KEY, server.base_url());
    assert_success(
        isolated_subswap(&tmp)
            .args(["swap", &format!("commandcode/{exhausted_id}")])
            .env("SUBSWAP_COMMANDCODE_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    clear_quota_measurements(&tmp);

    write(
        &app_config_dir(&tmp).join("config.toml"),
        "[quota]\nmin_refresh_interval_ms = 0\nfetch_retries = 0\n[auto_swap]\nmanual_hold_ms = 0\n",
    );

    let stdout = assert_success(
        isolated_subswap(&tmp)
            .env("SUBSWAP_COMMANDCODE_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    assert!(
        !stdout.contains("auto: swapped"),
        "401 Command Code key must not become an auto-swap target: {stdout}"
    );

    let auth = tmp.path().join("commandcode").join("auth.json");
    let live: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(live["apiKey"], COMMANDCODE_EXHAUSTED_KEY);
}

#[test]
fn status_refresh_discovers_untracked_local_logins_without_auto_swap() {
    let tmp = tempfile::tempdir().unwrap();
    let mut bodies = HashMap::new();
    bodies.insert(
        COMMANDCODE_HEALTHY_KEY.to_string(),
        (200_u16, commandcode_healthy_credits()),
    );
    let server = KeyedUsageServer::start(bodies);
    write_local_mock_quota_config(&tmp);

    // 直接放置未经 `subswap login` 导入的原生登录态。
    let cc_auth_path = tmp.path().join("commandcode").join("auth.json");
    let cc_raw = serde_json::json!({ "apiKey": COMMANDCODE_HEALTHY_KEY }).to_string();
    write(&cc_auth_path, &cc_raw);

    let pi_auth_path = tmp.path().join("pi").join("auth.json");
    let pi_raw = serde_json::json!({
        "demo-provider": { "type": "api_key", "key": "sk-pi-zero-setup-1234" }
    })
    .to_string();
    write(&pi_auth_path, &pi_raw);

    // 1. 普通 `status` 必须保持零副作用：不会写入账号池。
    let plain_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["status", "--json", "--no-metrics"])
            .output()
            .unwrap(),
    );
    let plain_json: serde_json::Value = serde_json::from_str(&plain_stdout).unwrap();
    assert_eq!(
        plain_json["accounts"].as_array().unwrap().len(),
        0,
        "plain status must remain side-effect free"
    );

    // 2. `status --refresh` 自动发现本机登录并采额度，同时不装 Pi 扩展、不写回原生凭据。
    let refresh_stdout = assert_success(
        isolated_subswap(&tmp)
            .args(["status", "--refresh", "--json", "--no-metrics"])
            .env("SUBSWAP_COMMANDCODE_BASE", server.base_url())
            .output()
            .unwrap(),
    );
    let refresh_json: serde_json::Value = serde_json::from_str(&refresh_stdout).unwrap();
    let accounts = refresh_json["accounts"].as_array().unwrap();
    let cc_account = accounts
        .iter()
        .find(|a| a["provider"] == "commandcode")
        .unwrap_or_else(|| panic!("missing commandcode account in {refresh_stdout}"));
    assert_eq!(cc_account["active"], true);
    assert!(
        !cc_account["quotas"].as_array().unwrap().is_empty(),
        "discovered commandcode login should immediately fetch quotas: {refresh_stdout}"
    );

    let pi_account = accounts
        .iter()
        .find(|a| a["provider"] == "pi")
        .unwrap_or_else(|| panic!("missing pi account in {refresh_stdout}"));
    assert!(
        pi_account["id"].as_str().unwrap_or("").starts_with("pi-"),
        "expected discovered Pi slot id, got {pi_account}"
    );
    assert_eq!(pi_account["channel"], "demo-provider");
    assert!(!tmp.path().join("pi").join("extensions").exists());
    assert_eq!(fs::read_to_string(&cc_auth_path).unwrap(), cc_raw);
    assert_eq!(fs::read_to_string(&pi_auth_path).unwrap(), pi_raw);
}

/// 按 Bearer API key 返回不同 `/usage` 响应；并发可重入，供默认入口同时查多个账号。
struct KeyedUsageServer {
    addr: std::net::SocketAddr,
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl KeyedUsageServer {
    fn start(bodies: HashMap<String, (u16, String)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let bodies = bodies.clone();
                        std::thread::spawn(move || serve_go_usage(stream, &bodies));
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            base_url,
            stop,
            handle: Some(handle),
        }
    }

    fn base_url(&self) -> &str {
        &self.base_url
    }
}

impl Drop for KeyedUsageServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.addr, std::time::Duration::from_millis(100));
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn serve_go_usage(mut stream: TcpStream, bodies: &HashMap<String, (u16, String)>) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut request_bytes = Vec::new();
    let mut buffer = [0_u8; 2048];
    while request_bytes.len() < 8192 && std::time::Instant::now() < deadline {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                request_bytes.extend_from_slice(&buffer[..count]);
                if request_bytes.windows(4).any(|part| part == b"\r\n\r\n") {
                    break;
                }
            }
            // accept 后客户端还没来得及写完整 header 时不要伪造 401；继续等到总截止时间。
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
    // Drop 唤醒/健康探测可能只建立连接不发送请求；空请求不能映射成鉴权失败。
    if request_bytes.is_empty() {
        return;
    }
    let request = String::from_utf8_lossy(&request_bytes);
    let key = bearer_key(&request).unwrap_or_default();
    let (code, body) = bodies
        .get(&key)
        .cloned()
        .unwrap_or((401, r#"{"error":"unknown_key"}"#.into()));
    let reason = match code {
        200 => "OK",
        401 => "Unauthorized",
        429 => "Too Many Requests",
        _ => "Error",
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn bearer_key(request: &str) -> Option<String> {
    request.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if !name.eq_ignore_ascii_case("authorization") {
            return None;
        }
        let value = value.trim();
        value
            .strip_prefix("Bearer ")
            .or_else(|| value.strip_prefix("bearer "))
            .map(|s| s.trim().to_string())
    })
}

#[cfg(target_os = "macos")]
fn write_test_antigravity_credentials(tmp: &tempfile::TempDir, access: &str, expiry: &str) {
    let payload = serde_json::json!({
        "token": {
            "access_token": access,
            "refresh_token": "synthetic-refresh",
            "expiry": expiry,
        },
        "auth_method": "consumer",
        "id_token_email": "fixture@example.test",
    });
    let encoded = base64::engine::general_purpose::STANDARD.encode(payload.to_string());
    let value = format!("go-keyring-base64:{encoded}");
    let status = Command::new("/usr/bin/security")
        .args([
            "add-generic-password",
            "-U",
            "-s",
            "gemini",
            "-a",
            "antigravity",
            "-w",
            &value,
        ])
        .arg(test_keychain_path(tmp))
        .status()
        .unwrap();
    assert!(status.success(), "write isolated Antigravity credentials");
    let raw = assert_success(
        Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-s",
                "gemini",
                "-a",
                "antigravity",
                "-w",
            ])
            .arg(test_keychain_path(tmp))
            .output()
            .unwrap(),
    );
    let encoded = raw.trim().strip_prefix("go-keyring-base64:").unwrap();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let actual: serde_json::Value = serde_json::from_slice(&decoded).unwrap();
    assert_eq!(actual["token"]["access_token"], access);
    assert_eq!(actual["token"]["expiry"], expiry);
}

#[cfg(target_os = "macos")]
const ANTIGRAVITY_SUMMARY: &str = r#"{
    "groups": [
        {"displayName":"Gemini Models","buckets":[
            {"bucketId":"gemini-5h","window":"5h","remainingFraction":0.7},
            {"bucketId":"gemini-weekly","window":"weekly","remainingFraction":0.8}
        ]},
        {"displayName":"Claude and GPT models","buckets":[
            {"bucketId":"3p-5h","window":"5h","remainingFraction":0.6},
            {"bucketId":"3p-weekly","window":"weekly","remainingFraction":0.9}
        ]}
    ]
}"#;

#[cfg(target_os = "macos")]
struct AntigravityTestKeychain<'a>(&'a tempfile::TempDir);

#[cfg(target_os = "macos")]
impl Drop for AntigravityTestKeychain<'_> {
    fn drop(&mut self) {
        teardown_test_keychain(self.0);
    }
}

/// 真实 CLI 路径：原生登录续期后立即用新凭证恢复，不沿用旧凭证的失败状态。
#[cfg(target_os = "macos")]
#[test]
fn antigravity_default_recovers_after_native_credential_changes() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    let _cleanup = AntigravityTestKeychain(&tmp);
    fs::create_dir_all(tmp.path().join("antigravity")).unwrap();
    let server = KeyedUsageServer::start(HashMap::from([
        ("expired-fixture".into(), (200, ANTIGRAVITY_SUMMARY.into())),
        ("renewed-fixture".into(), (200, ANTIGRAVITY_SUMMARY.into())),
    ]));
    write_test_antigravity_credentials(&tmp, "expired-fixture", "2001-01-01T00:00:00Z");

    let invoke = || {
        isolated_subswap(&tmp)
            .env("SUBSWAP_ANTIGRAVITY_BASE", server.base_url())
            .env("SUBSWAP_ANTIGRAVITY_TOKEN_URL", OFFLINE_COMMANDCODE_BASE)
            .output()
            .unwrap()
    };
    let first = assert_success(invoke());
    assert!(
        first.contains("credentials expired; open native client"),
        "expired credential must be rejected before querying the accepting mock: {first}"
    );

    write_test_antigravity_credentials(&tmp, "renewed-fixture", "2100-01-01T00:00:00Z");
    let recovered = assert_success(invoke());
    assert!(recovered.contains("Gemini"), "missing Gemini: {recovered}");
    assert!(
        recovered.contains("Claude/GPT"),
        "missing Claude/GPT: {recovered}"
    );

    let snapshot = assert_success(
        isolated_subswap(&tmp)
            .args(["status", "--json", "--no-metrics"])
            .output()
            .unwrap(),
    );
    let snapshot: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let account = snapshot["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["provider"] == "antigravity")
        .expect("Antigravity account in Corral-compatible snapshot");
    assert_eq!(account["fetch_state"], "ready");
    assert_eq!(account["quotas"].as_array().unwrap().len(), 4);
}

/// 凭证变化不能绕过真实 429 退避。
#[cfg(target_os = "macos")]
#[test]
fn antigravity_default_keeps_rate_limit_after_native_credential_changes() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    let _cleanup = AntigravityTestKeychain(&tmp);
    fs::create_dir_all(tmp.path().join("antigravity")).unwrap();
    write(
        &app_config_dir(&tmp).join("config.toml"),
        "[quota]\nmin_refresh_interval_ms = 900000\nfailure_backoff_max_ms = 900000\n",
    );
    let server = KeyedUsageServer::start(HashMap::from([
        ("throttled-fixture".into(), (429, "{}".into())),
        ("renewed-fixture".into(), (200, ANTIGRAVITY_SUMMARY.into())),
    ]));
    write_test_antigravity_credentials(&tmp, "throttled-fixture", "2100-01-01T00:00:00Z");
    let invoke = || {
        isolated_subswap(&tmp)
            .env("SUBSWAP_ANTIGRAVITY_BASE", server.base_url())
            .env("SUBSWAP_ANTIGRAVITY_TOKEN_URL", OFFLINE_COMMANDCODE_BASE)
            .output()
            .unwrap()
    };
    let first = assert_success(invoke());
    assert!(first.contains("rate limit"), "expected rate limit: {first}");
    write_test_antigravity_credentials(&tmp, "renewed-fixture", "2100-01-01T00:00:00Z");
    let second = assert_success(invoke());
    assert!(
        second.contains("rate limit"),
        "429 backoff was lost: {second}"
    );
    assert!(
        !second.contains("Gemini"),
        "429 triggered a new query: {second}"
    );
}

/// 实际 401 请求之后，即使凭证变更也不能绕过同账号的请求间隔。
#[cfg(target_os = "macos")]
#[test]
fn antigravity_default_keeps_request_floor_after_401_and_credential_change() {
    let tmp = tempfile::tempdir().unwrap();
    setup_test_keychain(&tmp);
    let _cleanup = AntigravityTestKeychain(&tmp);
    fs::create_dir_all(tmp.path().join("antigravity")).unwrap();
    write(
        &app_config_dir(&tmp).join("config.toml"),
        "[quota]\nmin_refresh_interval_ms = 900000\nfailure_backoff_max_ms = 900000\n",
    );
    let server = KeyedUsageServer::start(HashMap::from([
        ("rejected-fixture".into(), (401, "{}".into())),
        ("renewed-fixture".into(), (200, ANTIGRAVITY_SUMMARY.into())),
    ]));
    write_test_antigravity_credentials(&tmp, "rejected-fixture", "2100-01-01T00:00:00Z");
    let invoke = || {
        isolated_subswap(&tmp)
            .env("SUBSWAP_ANTIGRAVITY_BASE", server.base_url())
            .env("SUBSWAP_ANTIGRAVITY_TOKEN_URL", OFFLINE_COMMANDCODE_BASE)
            .output()
            .unwrap()
    };
    let first = assert_success(invoke());
    assert!(
        first.contains("needs re-login"),
        "expected HTTP 401: {first}"
    );
    write_test_antigravity_credentials(&tmp, "renewed-fixture", "2100-01-01T00:00:00Z");
    let second = assert_success(invoke());
    assert!(
        !second.contains("Gemini"),
        "credential change bypassed the real-request floor: {second}"
    );
}
