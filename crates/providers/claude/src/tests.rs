use super::*;

#[test]
fn native_cache_rejects_wrong_account_stale_future_and_reset_windows() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let id = AccountId("a@x.com".into());
    let path = global_config_path(home);
    let mut root = serde_json::json!({
        "oauthAccount":{"emailAddress":"a@x.com","accountUuid":"account-a"},
        "cachedUsageUtilization":{"accountUuid":"account-a","fetchedAtMs":Utc::now().timestamp_millis(),
            "utilization":{"five_hour":{"utilization":25,"resets_at":(Utc::now()+chrono::Duration::hours(1)).to_rfc3339()}}}
    });
    let write = |value: &serde_json::Value| std::fs::write(&path, value.to_string()).unwrap();
    write(&root);
    assert_eq!(cached_native_usage(home, &id, 180_000).unwrap()[0].used, 25);
    root["cachedUsageUtilization"]["accountUuid"] = "account-b".into();
    write(&root);
    assert!(cached_native_usage(home, &id, 180_000).is_none());
    root["cachedUsageUtilization"]["accountUuid"] = "account-a".into();
    for offset in [-200_000, 200_000] {
        root["cachedUsageUtilization"]["fetchedAtMs"] =
            (Utc::now().timestamp_millis() + offset).into();
        write(&root);
        assert!(cached_native_usage(home, &id, 180_000).is_none());
    }
    root["cachedUsageUtilization"]["fetchedAtMs"] = Utc::now().timestamp_millis().into();
    root["cachedUsageUtilization"]["utilization"]["five_hour"]["resets_at"] = (Utc::now()
        - chrono::Duration::seconds(1))
    .to_rfc3339()
    .into();
    write(&root);
    assert!(cached_native_usage(home, &id, 180_000).is_none());
}

/// 锁死隔离钥匙串 service 名公式：`Claude Code-credentials-<sha256(dir).hex[:8]>`。
/// 已知向量：sha256("abc") = ba7816bf...，前 8 位 = "ba7816bf"。
#[cfg(target_os = "macos")]
#[test]
fn isolated_keychain_service_matches_formula() {
    assert_eq!(
        isolated_keychain_service("abc"),
        "Claude Code-credentials-ba7816bf"
    );
}

fn mk_creds(expires_at: Option<i64>, refresh: Option<&str>) -> CredentialsFile {
    CredentialsFile {
        oauth: crate::claude_files::ClaudeOauth {
            access_token: "old-token".into(),
            refresh_token: refresh.map(str::to_string),
            expires_at,
            scopes: vec![],
            other: serde_json::Map::new(),
        },
        other: serde_json::Map::new(),
    }
}

#[test]
fn is_expired_or_soon_handles_none() {
    let c = mk_creds(None, None);
    assert!(!is_expired_or_soon(&c, 60_000));
}

#[test]
fn is_expired_or_soon_true_when_past() {
    let past = Utc::now().timestamp_millis() - 60_000;
    let c = mk_creds(Some(past), None);
    assert!(is_expired_or_soon(&c, 60_000));
}

#[test]
fn is_expired_or_soon_true_when_within_slack() {
    let near = Utc::now().timestamp_millis() + 60_000;
    let c = mk_creds(Some(near), None);
    assert!(is_expired_or_soon(&c, 5 * 60_000));
}

#[test]
fn is_expired_or_soon_false_when_safely_future() {
    let future = Utc::now().timestamp_millis() + 24 * 60 * 60_000;
    let c = mk_creds(Some(future), None);
    assert!(!is_expired_or_soon(&c, 60_000));
}

#[test]
fn refresh_token_expiry_is_honored_when_present() {
    // 老版本客户端不写该字段 → 保持原行为，不判过期。
    assert!(!refresh_token_expired(&mk_creds(None, Some("rt"))));

    let mut fresh = mk_creds(None, Some("rt"));
    fresh.oauth.other.insert(
        "refreshTokenExpiresAt".into(),
        (Utc::now().timestamp_millis() + 24 * 60 * 60_000).into(),
    );
    assert!(!refresh_token_expired(&fresh));

    let mut stale = mk_creds(None, Some("rt"));
    stale.oauth.other.insert(
        "refreshTokenExpiresAt".into(),
        (Utc::now().timestamp_millis() - 1).into(),
    );
    assert!(refresh_token_expired(&stale));
}

#[tokio::test]
async fn refresh_is_refused_offline_when_refresh_token_expired() {
    let mut creds = mk_creds(None, Some("rt"));
    creds.oauth.other.insert(
        "refreshTokenExpiresAt".into(),
        (Utc::now().timestamp_millis() - 1).into(),
    );
    let err = apply_refresh_to_creds("a@x.com", &mut creds)
        .await
        .unwrap_err();
    // 文本含 "re-login"，CLI 会压成 needs re-login，而不是白打一次请求换 invalid_grant。
    assert!(err.to_string().contains("re-login"), "{err}");
}

#[test]
fn make_quota_percent_input() {
    let q = make_quota(
        &AccountId("x".into()),
        QuotaWindow::FiveHour,
        Some(42.0),
        None,
    );
    assert_eq!(q.used, 42);
    assert_eq!(q.limit, 100);
    assert_eq!(q.status, QuotaStatus::Ok);
}

#[test]
fn make_quota_small_percent_is_not_treated_as_ratio() {
    let q = make_quota(
        &AccountId("x".into()),
        QuotaWindow::FiveHour,
        Some(0.97),
        None,
    );
    assert_eq!(q.used, 1);
    assert_eq!(q.status, QuotaStatus::Ok);
}

#[test]
fn make_quota_exhausted() {
    let q = make_quota(
        &AccountId("x".into()),
        QuotaWindow::FiveHour,
        Some(100.0),
        None,
    );
    assert_eq!(q.status, QuotaStatus::Exhausted);
}

#[test]
fn dead_refresh_guard_tracks_by_token_and_recovers_on_rotation() {
    use subswap_core::FileStore;
    let tmp = tempfile::tempdir().unwrap();
    let provider = ClaudeProvider {
        store: Arc::new(FileStore::new(tmp.path().join("creds.json"))),
        registry: Arc::new(AccountRegistry::new(tmp.path().join("registry.toml"))),
        claude_home: tmp.path().join("claude"),
        dead_refresh: Arc::new(Mutex::new(HashSet::new())),
    };
    // 空 token 永不判死;未标记前不算死。
    assert!(!provider.is_refresh_dead(""));
    assert!(!provider.is_refresh_dead("rt-old"));
    provider.mark_refresh_dead("rt-old");
    assert!(provider.is_refresh_dead("rt-old"));
    // 轮换出的新 token 指纹不同 → 自动恢复刷新。
    assert!(!provider.is_refresh_dead("rt-new"));
}

#[test]
fn invalid_grant_classification_and_relogin_error_text() {
    assert!(is_invalid_grant(&Error::QuotaFetch(
        "refresh returned 400: {\"error\":\"invalid_grant\"}".into()
    )));
    assert!(!is_invalid_grant(&Error::QuotaFetch(
        "request timeout".into()
    )));
    // 透出给 CLI 的错误文本含 "re-login",供 compact_error 归一成 needs re-login。
    let msg = relogin_required_error(&AccountId("a@x.com".into())).to_string();
    assert!(msg.contains("re-login"), "{msg}");
}

#[tokio::test]
async fn query_quota_rejects_missing_access_token_without_network_request() {
    use subswap_core::FileStore;

    let tmp = tempfile::tempdir().unwrap();
    let store = Arc::new(FileStore::new(tmp.path().join("creds.json")));
    let registry = Arc::new(AccountRegistry::new(tmp.path().join("registry.toml")));
    let id = AccountId("a@x.com".into());
    store
        .set(
            PROVIDER_ID,
            id.0.as_str(),
            CRED_FIELD,
            r#"{"claudeAiOauth":{"accessToken":"","refreshToken":"R1"}}"#,
        )
        .unwrap();
    registry
        .upsert(Account {
            provider: PROVIDER_ID.into(),
            id: id.clone(),
            label: id.0.clone(),
            active: false,
            created_at: Utc::now(),
            last_used_at: None,
            priority: 100,
            extra: serde_json::Map::new(),
        })
        .unwrap();
    let provider = ClaudeProvider {
        store,
        registry,
        claude_home: tmp.path().join("claude"),
        dead_refresh: Arc::new(Mutex::new(HashSet::new())),
    };

    let err = provider.query_quota(&id).await.unwrap_err();
    assert!(err.to_string().contains("access token missing"), "{err}");
    assert!(err.to_string().contains("re-login"), "{err}");

    // 缺 access token 时不得发任何 HTTP；未写入计数文件也证明路径在发送前返回。
    let metrics_dir = tempfile::tempdir().unwrap();
    let metrics_path = metrics_dir.path().join("request_metrics.json");
    let err = subswap_core::request_metrics::with_sink(
        metrics_path.clone(),
        provider.query_quota(&id),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("access token missing"), "{err}");
    assert!(err.to_string().contains("re-login"), "{err}");

    // 缺 access token 时不得发任何 HTTP。
    assert!(!metrics_path.exists());
    let metrics = subswap_core::request_metrics::snapshot_at(&metrics_path);
    assert_eq!(metrics["totals"]["requests"]["http_start"], 0);
    assert_eq!(metrics["available"], false);
}

#[tokio::test]
async fn expired_active_credential_sends_no_http() {
    use subswap_core::FileStore;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("claude");
    std::fs::create_dir_all(&home).unwrap();
    let id = AccountId("active@x.com".into());
    std::fs::write(
        crate::paths::global_config_path(&home),
        r#"{"oauthAccount":{"emailAddress":"active@x.com"}}"#,
    )
    .unwrap();

    let provider = ClaudeProvider {
        store: Arc::new(FileStore::new(tmp.path().join("creds.json"))),
        registry: Arc::new(AccountRegistry::new(tmp.path().join("registry.toml"))),
        claude_home: home,
        dead_refresh: Arc::new(Mutex::new(HashSet::new())),
    };
    // 直接走 active 的 query_usage 预检，不经过 live/keychain 读取：
    // 过期凭证必须在 oauth::fetch_usage 之前返回，且不发任何 HTTP。
    let mut creds = mk_creds(Some(1), Some("refresh-active"));
    creds.oauth.access_token = "expired-access".into();
    let metrics_dir = tempfile::tempdir().unwrap();
    let metrics_path = metrics_dir.path().join("request_metrics.json");
    let err = subswap_core::request_metrics::with_sink(
        metrics_path.clone(),
        provider.query_usage(&id, creds, true),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("renew"), "{err}");
    assert!(
        !metrics_path.exists(),
        "expired active credential sent HTTP"
    );
}

#[tokio::test]
async fn pre_refresh_skips_dead_token_until_rotation() {
    use subswap_core::FileStore;

    let tmp = tempfile::tempdir().unwrap();
    let provider = ClaudeProvider {
        store: Arc::new(FileStore::new(tmp.path().join("creds.json"))),
        registry: Arc::new(AccountRegistry::new(tmp.path().join("registry.toml"))),
        claude_home: tmp.path().join("claude"),
        dead_refresh: Arc::new(Mutex::new(HashSet::new())),
    };
    let id = AccountId("a@x.com".into());
    provider.mark_refresh_dead("dead-refresh");
    let mut creds = mk_creds(Some(0), Some("dead-refresh"));
    assert!(!best_effort_pre_refresh(&provider, &id, &mut creds).await);
    assert_eq!(creds.oauth.access_token, "old-token");
    assert_eq!(creds.oauth.refresh_token.as_deref(), Some("dead-refresh"));
}

#[test]
fn isolated_home_shares_everything_except_account_files() {
    let tmp = tempfile::tempdir().unwrap();
    let global = tmp.path().join("global");
    let isolated = tmp.path().join("isolated");
    std::fs::create_dir_all(global.join("projects")).unwrap();
    std::fs::create_dir_all(global.join("plugins")).unwrap();
    std::fs::write(global.join("projects/session.jsonl"), "session").unwrap();
    std::fs::write(global.join("plugins/plugin.json"), "{}").unwrap();
    std::fs::write(global.join("CLAUDE.md"), "@AGENTS.md").unwrap();
    std::fs::write(global.join(".credentials.json"), "global-credentials").unwrap();
    std::fs::write(
        global.join("settings.json"),
        r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"api-token","KEEP":"yes"},"permissions":{"allow":["Read"]}}"#,
    )
    .unwrap();

    link_shared_claude_home(&global, &isolated).unwrap();

    assert!(std::fs::symlink_metadata(isolated.join("projects"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(std::fs::symlink_metadata(isolated.join("plugins"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(std::fs::symlink_metadata(isolated.join("CLAUDE.md"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(!isolated.join(".credentials.json").exists());

    let settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(isolated.join("settings.json")).unwrap())
            .unwrap();
    assert!(settings["env"].get("ANTHROPIC_AUTH_TOKEN").is_none());
    assert_eq!(settings["env"]["KEEP"], "yes");
    assert_eq!(settings["permissions"]["allow"][0], "Read");
}

#[test]
fn isolated_home_merges_old_projects_before_linking() {
    let tmp = tempfile::tempdir().unwrap();
    let global = tmp.path().join("global");
    let isolated = tmp.path().join("isolated");
    std::fs::create_dir_all(global.join("projects")).unwrap();
    std::fs::create_dir_all(isolated.join("projects")).unwrap();
    std::fs::write(isolated.join("projects/old.jsonl"), "old").unwrap();

    link_shared_claude_home(&global, &isolated).unwrap();

    assert_eq!(
        std::fs::read_to_string(global.join("projects/old.jsonl")).unwrap(),
        "old"
    );
    assert!(std::fs::symlink_metadata(isolated.join("projects"))
        .unwrap()
        .file_type()
        .is_symlink());
}

/// 物化隔离目录后 `.claude.json` 必须含 `hasCompletedOnboarding = true`。
/// 否则 claude 会对每个隔离会话跑「Select login method」首次引导流程，
/// 即使钥匙串里已有有效凭证也一样（根因见 ACCOUNT_ISOLATION_DESIGN.md §2.3）。
#[test]
fn materialize_isolated_sets_has_completed_onboarding() {
    use crate::claude_files::mark_onboarding_complete;

    let tmp = tempfile::tempdir().unwrap();
    let config_dir = tmp.path().join("isolated");
    std::fs::create_dir_all(&config_dir).unwrap();
    let config_path = global_config_path(&config_dir);

    // 模拟 write_oauth_account_into_global 的初始状态：只有 oauthAccount。
    std::fs::write(
        &config_path,
        r#"{"oauthAccount":{"emailAddress":"test@x.com"}}"#,
    )
    .unwrap();

    mark_onboarding_complete(&config_path).unwrap();

    let val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_path).unwrap()).unwrap();
    assert_eq!(
        val["hasCompletedOnboarding"],
        serde_json::Value::Bool(true),
        "隔离目录 .claude.json 缺 hasCompletedOnboarding，claude 会弹首次引导登录框"
    );
    // 确保原有字段没被覆掉。
    assert_eq!(val["oauthAccount"]["emailAddress"], "test@x.com");
}

#[test]
fn capture_on_leave_updates_store_for_owner() {
    use subswap_core::FileStore;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("claude");
    std::fs::create_dir_all(&home).unwrap();

    // live credentials.json:refreshToken=R2(Claude Code 刚轮换到的最新值)。
    let live_creds =
        r#"{"claudeAiOauth":{"accessToken":"AT2","refreshToken":"R2","expiresAt":111}}"#;
    std::fs::write(credentials_path(&home), live_creds).unwrap();
    std::fs::write(
        global_config_path(&home),
        r#"{"oauthAccount":{"emailAddress":"a@x.com"}}"#,
    )
    .unwrap();

    let store = FileStore::new(tmp.path().join("creds.json"));
    let registry = AccountRegistry::new(tmp.path().join("registry.toml"));

    // store 先放陈旧副本 R1。
    store
        .set(
            PROVIDER_ID,
            "a@x.com",
            CRED_FIELD,
            r#"{"claudeAiOauth":{"accessToken":"AT1","refreshToken":"R1"}}"#,
        )
        .unwrap();
    registry
        .upsert(Account {
            provider: PROVIDER_ID.into(),
            id: AccountId("a@x.com".into()),
            label: "a@x.com".into(),
            active: true,
            created_at: Utc::now(),
            last_used_at: None,
            priority: 100,
            extra: serde_json::Map::new(),
        })
        .unwrap();

    capture_live_into_store(&store, &registry, &home, false).unwrap();

    // 回灌后 store 应反映 live 的 R2。
    let stored = store
        .get(PROVIDER_ID, "a@x.com", CRED_FIELD)
        .unwrap()
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(v["claudeAiOauth"]["refreshToken"], "R2");
}

#[test]
fn capture_on_leave_preserves_refresh_when_live_missing_it() {
    use subswap_core::FileStore;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("claude");
    std::fs::create_dir_all(&home).unwrap();

    // live credentials.json:Claude Code 轮换期间钥匙串短暂缺 refreshToken。
    let live_creds = r#"{"claudeAiOauth":{"accessToken":"AT2","expiresAt":222}}"#;
    std::fs::write(credentials_path(&home), live_creds).unwrap();
    std::fs::write(
        global_config_path(&home),
        r#"{"oauthAccount":{"emailAddress":"a@x.com"}}"#,
    )
    .unwrap();

    let store = FileStore::new(tmp.path().join("creds.json"));
    let registry = AccountRegistry::new(tmp.path().join("registry.toml"));

    // store 里已有可续期的 refresh token R1，不能被这次回灌抹空。
    store
        .set(
            PROVIDER_ID,
            "a@x.com",
            CRED_FIELD,
            r#"{"claudeAiOauth":{"accessToken":"AT1","refreshToken":"R1"}}"#,
        )
        .unwrap();
    registry
        .upsert(Account {
            provider: PROVIDER_ID.into(),
            id: AccountId("a@x.com".into()),
            label: "a@x.com".into(),
            active: true,
            created_at: Utc::now(),
            last_used_at: None,
            priority: 100,
            extra: serde_json::Map::new(),
        })
        .unwrap();

    capture_live_into_store(&store, &registry, &home, false).unwrap();

    // refresh token 必须保留(R1),access token 跟进最新值(AT2)。
    let stored = store
        .get(PROVIDER_ID, "a@x.com", CRED_FIELD)
        .unwrap()
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(v["claudeAiOauth"]["refreshToken"], "R1");
    assert_eq!(v["claudeAiOauth"]["accessToken"], "AT2");
}

#[test]
fn capture_on_leave_preserves_store_when_live_access_is_missing() {
    use subswap_core::FileStore;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("claude");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        credentials_path(&home),
        r#"{"claudeAiOauth":{"accessToken":"","expiresAt":222}}"#,
    )
    .unwrap();
    std::fs::write(
        global_config_path(&home),
        r#"{"oauthAccount":{"emailAddress":"a@x.com"}}"#,
    )
    .unwrap();

    let store = FileStore::new(tmp.path().join("creds.json"));
    let registry = AccountRegistry::new(tmp.path().join("registry.toml"));
    store
        .set(
            PROVIDER_ID,
            "a@x.com",
            CRED_FIELD,
            r#"{"claudeAiOauth":{"accessToken":"AT1","refreshToken":"R1","expiresAt":111}}"#,
        )
        .unwrap();
    registry
        .upsert(Account {
            provider: PROVIDER_ID.into(),
            id: AccountId("a@x.com".into()),
            label: "a@x.com".into(),
            active: true,
            created_at: Utc::now(),
            last_used_at: None,
            priority: 100,
            extra: serde_json::Map::new(),
        })
        .unwrap();

    capture_live_into_store(&store, &registry, &home, false).unwrap();

    let stored = store
        .get(PROVIDER_ID, "a@x.com", CRED_FIELD)
        .unwrap()
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(v["claudeAiOauth"]["accessToken"], "AT1");
    assert_eq!(v["claudeAiOauth"]["refreshToken"], "R1");
    assert_eq!(v["claudeAiOauth"]["expiresAt"], 111);
}

#[test]
fn capture_on_leave_overwrites_when_neither_side_has_refresh() {
    use subswap_core::FileStore;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("claude");
    std::fs::create_dir_all(&home).unwrap();

    let live_creds = r#"{"claudeAiOauth":{"accessToken":"AT2"}}"#;
    std::fs::write(credentials_path(&home), live_creds).unwrap();
    std::fs::write(
        global_config_path(&home),
        r#"{"oauthAccount":{"emailAddress":"a@x.com"}}"#,
    )
    .unwrap();

    let store = FileStore::new(tmp.path().join("creds.json"));
    let registry = AccountRegistry::new(tmp.path().join("registry.toml"));

    // store 里原本也没有 refresh token：两边都缺时维持原行为，正常覆盖。
    store
        .set(
            PROVIDER_ID,
            "a@x.com",
            CRED_FIELD,
            r#"{"claudeAiOauth":{"accessToken":"AT1"}}"#,
        )
        .unwrap();
    registry
        .upsert(Account {
            provider: PROVIDER_ID.into(),
            id: AccountId("a@x.com".into()),
            label: "a@x.com".into(),
            active: true,
            created_at: Utc::now(),
            last_used_at: None,
            priority: 100,
            extra: serde_json::Map::new(),
        })
        .unwrap();

    capture_live_into_store(&store, &registry, &home, false).unwrap();

    let stored = store
        .get(PROVIDER_ID, "a@x.com", CRED_FIELD)
        .unwrap()
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(v["claudeAiOauth"]["accessToken"], "AT2");
    assert!(v["claudeAiOauth"]["refreshToken"].is_null());
}

#[test]
fn capture_on_leave_skips_unmanaged_account() {
    use subswap_core::FileStore;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("claude");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        credentials_path(&home),
        r#"{"claudeAiOauth":{"accessToken":"AT","refreshToken":"R"}}"#,
    )
    .unwrap();
    std::fs::write(
        global_config_path(&home),
        r#"{"oauthAccount":{"emailAddress":"unmanaged@x.com"}}"#,
    )
    .unwrap();

    let store = FileStore::new(tmp.path().join("creds.json"));
    let registry = AccountRegistry::new(tmp.path().join("registry.toml"));

    // 该账号未注册 → 不回灌。
    capture_live_into_store(&store, &registry, &home, false).unwrap();
    assert!(store
        .get(PROVIDER_ID, "unmanaged@x.com", CRED_FIELD)
        .unwrap()
        .is_none());
}

#[test]
fn active_account_id_reads_oauth_account() {
    use subswap_core::FileStore;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("claude");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        global_config_path(&home),
        r#"{"oauthAccount":{"emailAddress":"active@x.com"}}"#,
    )
    .unwrap();

    let provider = ClaudeProvider {
        store: Arc::new(FileStore::new(tmp.path().join("creds.json"))),
        registry: Arc::new(AccountRegistry::new(tmp.path().join("registry.toml"))),
        claude_home: home,
        dead_refresh: Arc::new(Mutex::new(HashSet::new())),
    };
    assert_eq!(
        provider.active_account_id().unwrap(),
        Some(AccountId("active@x.com".into()))
    );
}

// ── reconcile_api_external_login 测试 ──

/// 准备 reconcile 测试的公共 fixture。
struct ReconFixture {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    provider: ClaudeProvider,
}

impl ReconFixture {
    fn new() -> Self {
        use subswap_core::FileStore;
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("claude");
        std::fs::create_dir_all(&home).unwrap();
        let provider = ClaudeProvider {
            store: Arc::new(FileStore::new(tmp.path().join("creds.json"))),
            registry: Arc::new(AccountRegistry::new(tmp.path().join("registry.toml"))),
            claude_home: home.clone(),
            dead_refresh: Arc::new(Mutex::new(HashSet::new())),
        };
        Self {
            _tmp: tmp,
            home,
            provider,
        }
    }

    fn write_settings(&self, json: &str) {
        std::fs::write(settings_path(&self.home), json).unwrap();
    }

    fn write_global(&self, json: &str) {
        std::fs::write(global_config_path(&self.home), json).unwrap();
    }

    fn write_api_state(
        &self,
        account_id: &str,
        restore_env: serde_json::Map<String, serde_json::Value>,
    ) {
        self.write_api_state_with_email(account_id, None, restore_env);
    }

    fn write_api_state_with_email(
        &self,
        account_id: &str,
        oauth_email: Option<&str>,
        restore_env: serde_json::Map<String, serde_json::Value>,
    ) {
        write_api_state(
            &api_state_path(&self.home),
            &ApiState {
                provider: PROVIDER_ID.into(),
                account_id: account_id.into(),
                oauth_email: oauth_email.map(str::to_string),
                restore_env,
            },
        )
        .unwrap();
    }

    fn api_state_exists(&self) -> bool {
        api_state_path(&self.home).exists()
    }

    fn settings_contains_key(&self, key: &str) -> bool {
        let v = read_settings(&settings_path(&self.home)).unwrap();
        v.get("env").and_then(|e| e.get(key)).is_some()
    }
}

#[test]
fn reconcile_skips_when_not_in_api_mode() {
    let f = ReconFixture::new();
    f.write_settings(r#"{"env":{"ANTHROPIC_MODEL":"old"}}"#);
    f.write_global(r#"{"oauthAccount":{"emailAddress":"a@x.com"}}"#);

    f.provider.reconcile_api_external_login().unwrap();

    // 没有哨兵文件 → 什么都不动。
    assert!(!f.api_state_exists());
    assert!(f.settings_contains_key("ANTHROPIC_MODEL"));
}

#[test]
fn reconcile_skips_when_api_matches_oauth() {
    let f = ReconFixture::new();
    f.write_settings(r#"{"env":{"ANTHROPIC_BASE_URL":"https://api.deepseek.com","ANTHROPIC_MODEL":"deepseek"}}"#);
    f.write_global(r#"{"oauthAccount":{"emailAddress":"alice@x.com"}}"#);
    // oauth_email 与 live oauthAccount 一致 → 不动。
    f.write_api_state_with_email("deepseek", Some("alice@x.com"), serde_json::Map::new());

    f.provider.reconcile_api_external_login().unwrap();

    assert!(f.api_state_exists());
    assert!(f.settings_contains_key("ANTHROPIC_BASE_URL"));
}

/// 旧版哨兵文件没有 oauth_email 字段时，无法判断是否有外部登录，保守跳过。
/// 典型场景：用户有 DeepSeek 等自定义 API 账号（account_id = "deepseek"），
/// 同时 Claude Code OAuth 账号在 global.json 里，两者邮箱永远不等，不能用 account_id 比较。
#[test]
fn reconcile_skips_when_no_oauth_email_in_state() {
    let f = ReconFixture::new();
    f.write_settings(r#"{"env":{"ANTHROPIC_BASE_URL":"https://api.deepseek.com"}}"#);
    f.write_global(r#"{"oauthAccount":{"emailAddress":"scottethanjfgg@gmail.com"}}"#);
    // 旧格式：account_id 是自定义 ID，没有 oauth_email。
    f.write_api_state("deepseek", serde_json::Map::new());

    f.provider.reconcile_api_external_login().unwrap();

    // 无 oauth_email → 跳过 reconcile，API 模式不动。
    assert!(f.api_state_exists());
    assert!(f.settings_contains_key("ANTHROPIC_BASE_URL"));
}

#[test]
fn reconcile_skips_when_oauth_absent() {
    let f = ReconFixture::new();
    f.write_settings(r#"{"env":{"ANTHROPIC_BASE_URL":"https://api.deepseek.com"}}"#);
    f.write_global(r#"{"projects":[]}"#); // 无 oauthAccount
    f.write_api_state("deepseek@x.com", serde_json::Map::new());

    f.provider.reconcile_api_external_login().unwrap();

    // 无 live oauthAccount → 保持 API 模式。
    assert!(f.api_state_exists());
    assert!(f.settings_contains_key("ANTHROPIC_BASE_URL"));
}

#[test]
fn reconcile_restores_and_deletes_on_mismatch() {
    let f = ReconFixture::new();
    let restore =
        serde_json::from_value(serde_json::json!({"ANTHROPIC_MODEL":"old-model"})).unwrap();
    f.write_settings(
        r#"{"env":{"ANTHROPIC_MODEL":"deepseek","ANTHROPIC_BASE_URL":"https://api.deepseek.com","KEEP":"yes"}}"#,
    );
    // live oauthAccount 变成了 new-user，与切入 API 时记录的 alice 不符 → 触发 reconcile。
    f.write_global(r#"{"oauthAccount":{"emailAddress":"new-user@x.com"}}"#);
    f.write_api_state_with_email("deepseek", Some("alice@x.com"), restore);

    f.provider.reconcile_api_external_login().unwrap();

    // 哨兵已删除。
    assert!(!f.api_state_exists());
    // 受管字段恢复为切入 API 前的值。
    let settings = read_settings(&settings_path(&f.home)).unwrap();
    assert_eq!(settings["env"]["ANTHROPIC_MODEL"], "old-model");
    // 非受管字段保留。
    assert_eq!(settings["env"]["KEEP"], "yes");
    // API 专用字段已移除。
    assert!(settings["env"].get("ANTHROPIC_BASE_URL").is_none());
}

#[test]
fn reconcile_idempotent_on_retry() {
    let f = ReconFixture::new();
    f.write_settings(r#"{"env":{"ANTHROPIC_BASE_URL":"https://api.deepseek.com"}}"#);
    f.write_global(r#"{"oauthAccount":{"emailAddress":"new-user@x.com"}}"#);
    f.write_api_state_with_email(
        "deepseek",
        Some("alice@x.com"),
        serde_json::from_value(serde_json::json!({})).unwrap(),
    );

    // 第一次 — 执行调和。
    f.provider.reconcile_api_external_login().unwrap();
    assert!(!f.api_state_exists());
    assert!(!f.settings_contains_key("ANTHROPIC_BASE_URL"));

    // 第二次 — 无哨兵文件，直接短路返回 Ok。
    f.provider.reconcile_api_external_login().unwrap();
    assert!(!f.api_state_exists());
}

#[test]
fn disconnect_skips_when_live_is_another_account() {
    use subswap_core::FileStore;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("claude");
    std::fs::create_dir_all(&home).unwrap();
    let provider = ClaudeProvider {
        store: Arc::new(FileStore::new(tmp.path().join("creds.json"))),
        registry: Arc::new(AccountRegistry::new(tmp.path().join("registry.toml"))),
        claude_home: home.clone(),
        dead_refresh: Arc::new(Mutex::new(HashSet::new())),
    };
    let id = AccountId("a@x.com".into());
    provider
        .registry
        .upsert(Account {
            provider: PROVIDER_ID.into(),
            id: id.clone(),
            label: id.0.clone(),
            active: false,
            created_at: Utc::now(),
            last_used_at: None,
            priority: 100,
            extra: serde_json::Map::new(),
        })
        .unwrap();
    let global_before = r#"{"oauthAccount":{"emailAddress":"b@x.com"}}"#;
    let creds_before = r#"{"claudeAiOauth":{"accessToken":"AT","refreshToken":"R"}}"#;
    std::fs::write(global_config_path(&home), global_before).unwrap();
    std::fs::write(credentials_path(&home), creds_before).unwrap();
    let out = disconnect_oauth_live(&home, &provider.registry, &id).unwrap();
    assert!(matches!(out, OfficialDisconnect::AlreadyGone));
    assert_eq!(
        std::fs::read_to_string(global_config_path(&home)).unwrap(),
        global_before
    );
    assert_eq!(
        std::fs::read_to_string(credentials_path(&home)).unwrap(),
        creds_before
    );
}

#[test]
fn disconnect_skips_api_account_without_touching_live() {
    use subswap_core::FileStore;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("claude");
    std::fs::create_dir_all(&home).unwrap();
    let provider = ClaudeProvider {
        store: Arc::new(FileStore::new(tmp.path().join("creds.json"))),
        registry: Arc::new(AccountRegistry::new(tmp.path().join("registry.toml"))),
        claude_home: home.clone(),
        dead_refresh: Arc::new(Mutex::new(HashSet::new())),
    };
    let id = AccountId("my-api".into());
    let mut extra = serde_json::Map::new();
    extra.insert(ACCOUNT_KIND_FIELD.into(), API_KIND.into());
    provider
        .registry
        .upsert(Account {
            provider: PROVIDER_ID.into(),
            id: id.clone(),
            label: id.0.clone(),
            active: false,
            created_at: Utc::now(),
            last_used_at: None,
            priority: 100,
            extra,
        })
        .unwrap();
    let global_before = r#"{"oauthAccount":{"emailAddress":"c@x.com"}}"#;
    let creds_before = r#"{"claudeAiOauth":{"accessToken":"AT","refreshToken":"R"}}"#;
    std::fs::write(global_config_path(&home), global_before).unwrap();
    std::fs::write(credentials_path(&home), creds_before).unwrap();
    let out = disconnect_oauth_live(&home, &provider.registry, &id).unwrap();
    assert!(matches!(out, OfficialDisconnect::AlreadyGone));
    assert_eq!(
        std::fs::read_to_string(global_config_path(&home)).unwrap(),
        global_before
    );
    assert_eq!(
        std::fs::read_to_string(credentials_path(&home)).unwrap(),
        creds_before
    );
}
