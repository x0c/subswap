//! 账号展示名与密钥脱敏。
//!
//! `registry.toml` 的 `label` 会出现在默认入口、`subswap --json`、`status --json`、自动切换提示
//! 与日志里。历史版本允许把 API Key 原样存进 `label`（早期 `add-api claude`），于是密钥被直接
//! 打印到终端与结构化输出。这里提供唯一解析入口 [`Account::display_label`]：疑似密钥的 label
//! 永不返回原文，改为渠道名；[`repair_secret_labels`] 把已经落盘的密钥 label 改写回渠道名。

use std::collections::HashSet;

use crate::account_registry::AccountRegistry;
use crate::error::Result;
use crate::model::Account;
use crate::store::CredentialStore;

/// 已知 API 渠道的展示名。
///
/// 只影响展示，不参与任何 Provider 分发：渠道是账号的端点身份，不是 Provider 类型。
const KNOWN_CHANNELS: [(&str, &str); 5] = [
    ("api.deepseek.com", "DeepSeek"),
    ("api.kimi.com", "Kimi"),
    ("api.moonshot.cn", "Kimi"),
    ("api.moonshot.ai", "Kimi"),
    ("api.anthropic.com", "Anthropic"),
];

/// 密钥前缀：命中即整段按密钥处理。
const SECRET_PREFIXES: [&str; 9] = [
    "sk-",
    "pk-",
    "rk-",
    "oc_sk_",
    "ghp_",
    "github_pat_",
    "xoxb-",
    "xoxp-",
    "Bearer ",
];

/// 文本是否像密钥。
///
/// 保守判定：宁可把过长的名字当成密钥（展示层只损失一个名字），也不打印真密钥。
/// 已主动脱敏的形态（如 `sk-…1234`）不是密钥原文，原样保留。
pub fn looks_like_secret(text: &str) -> bool {
    if text.contains('…') {
        return false;
    }
    if SECRET_PREFIXES.iter().any(|prefix| text.starts_with(prefix)) {
        return true;
    }
    // 长、无空格、无 @，且只由 token 常见字符组成：按密钥处理。
    text.len() >= 32
        && !text.contains(char::is_whitespace)
        && !text.contains('@')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
}

/// label 本身或其中任一 token 像密钥。
pub fn label_looks_like_secret(label: &str) -> bool {
    looks_like_secret(label) || label.split_whitespace().any(looks_like_secret)
}

/// 带密钥前缀且长度足够：基本不可能是人起的名字（用于落盘修复，比展示判定更严格）。
fn has_secret_prefix(text: &str) -> bool {
    text.len() >= 20 && SECRET_PREFIXES.iter().any(|prefix| text.starts_with(prefix))
}

/// endpoint 的 host（去掉 scheme、path、query 与用户信息）。
pub fn endpoint_host(url: &str) -> Option<&str> {
    let rest = url.trim();
    let rest = rest
        .split_once("://")
        .map(|(_, tail)| tail)
        .unwrap_or(rest);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    (!host.is_empty()).then_some(host)
}

/// 从 endpoint 推出渠道展示名：已知品牌名优先，其次 host 本身。
pub fn channel_name_for_url(url: &str) -> Option<String> {
    let host = endpoint_host(url)?;
    Some(
        KNOWN_CHANNELS
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(host))
            .map(|(_, name)| (*name).to_string())
            .unwrap_or_else(|| host.to_string()),
    )
}

impl Account {
    /// 面向用户与下游消费者的展示名；疑似密钥的 label 永不返回原文。
    ///
    /// 顺序：安全 label → 渠道标识（`extra.channel`）→ 端点推出的渠道名 → 展示 id → `API account`。
    pub fn display_label(&self) -> String {
        let label = self.label.trim();
        if !label.is_empty() && !label_looks_like_secret(label) {
            return label.to_string();
        }
        if let Some(channel) = self
            .channel()
            .filter(|channel| !label_looks_like_secret(channel))
        {
            return channel.to_string();
        }
        if let Some(name) = self.api_endpoint().and_then(channel_name_for_url) {
            return name;
        }
        let id = self.display_id();
        if !id.trim().is_empty() {
            return id;
        }
        // 异常数据（label 与 id 都为空）：绝不回退到疑似密钥的 label。
        "API account".to_string()
    }
}

/// 把 registry 里确实等于已存密钥的 label 改写回渠道名（幂等）。
///
/// 只改写能证明是密钥的 label：精确等于 [`CredentialStore`] 里某个值，或带密钥前缀且足够长。
/// 仅仅“看起来偏长”的用户自取名字保持原样——展示层已经另有脱敏兜底。
pub fn repair_secret_labels(
    registry: &AccountRegistry,
    store: &dyn CredentialStore,
) -> Result<usize> {
    let mut accounts = registry.load()?;
    if !accounts
        .iter()
        .any(|account| label_looks_like_secret(&account.label))
    {
        return Ok(0);
    }
    let mut used: HashSet<(String, String)> = accounts
        .iter()
        .filter(|account| !label_looks_like_secret(&account.label))
        .map(|account| (account.provider.clone(), account.label.trim().to_string()))
        .collect();
    let mut changed = 0usize;
    for account in &mut accounts {
        let label = account.label.trim();
        if !label_looks_like_secret(label) {
            continue;
        }
        if !has_secret_prefix(label) && !store.contains_value(label)? {
            continue;
        }
        // 同一 Provider 内展示名撞车时退回 id（id 在 Provider 内唯一），避免 `swap <label>` 变歧义。
        let mut next = account.display_label();
        if !used.insert((account.provider.clone(), next.clone())) {
            next = account.display_id();
            used.insert((account.provider.clone(), next.clone()));
        }
        account.label = next;
        changed += 1;
    }
    if changed > 0 {
        registry.save(&accounts)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Account, AccountId};
    use crate::store::FileStore;
    use chrono::Utc;

    fn account(id: &str, label: &str, extra: serde_json::Value) -> Account {
        Account {
            provider: "claude".into(),
            id: AccountId(id.into()),
            label: label.into(),
            active: false,
            created_at: Utc::now(),
            last_used_at: None,
            priority: 100,
            extra: extra.as_object().cloned().unwrap_or_default(),
        }
    }

    fn deepseek_api() -> serde_json::Value {
        serde_json::json!({ "kind": "api", "api_config": { "base_url": "https://api.deepseek.com/anthropic" } })
    }

    #[test]
    fn detects_keys_and_keeps_human_names() {
        assert!(looks_like_secret("sk-dummy-key-0001"));
        assert!(looks_like_secret("oc_sk_abcdef"));
        assert!(looks_like_secret(&"a".repeat(40)));
        assert!(label_looks_like_secret("fixture sk-dummy"));
        assert!(!looks_like_secret("sk-…1234"));
        assert!(!looks_like_secret("alice@example.com"));
        assert!(!looks_like_secret("Work account"));
        assert!(!looks_like_secret("DeepSeek"));
    }

    #[test]
    fn display_label_replaces_secret_with_channel_name() {
        let secret = account("deepseek", "sk-dummy-key-0001", deepseek_api());
        assert_eq!(secret.display_label(), "DeepSeek");

        let bare = account("bare@example.com", &"q".repeat(40), serde_json::json!({}));
        assert_eq!(bare.display_label(), "bare@example.com");

        let pi = account(
            "pi-123",
            &"q".repeat(40),
            serde_json::json!({ "channel": "opencode-go" }),
        );
        assert_eq!(pi.display_label(), "opencode-go");

        let custom = account(
            "gw",
            "sk-dummy-key-0001",
            serde_json::json!({ "api_config": { "base_url": "https://gateway.example/v1" } }),
        );
        assert_eq!(custom.display_label(), "gateway.example");
    }

    #[test]
    fn display_label_keeps_safe_names_and_derives_empty_ones() {
        assert_eq!(
            account("deepseek", "DeepSeek", deepseek_api()).display_label(),
            "DeepSeek"
        );
        assert_eq!(
            account("org-1::alice@example.com", "", serde_json::json!({})).display_label(),
            "alice@example.com"
        );
    }

    #[test]
    fn repair_rewrites_labels_that_equal_stored_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let registry = AccountRegistry::new(dir.path().join("registry.toml"));
        let store = FileStore::new(dir.path().join("credentials.json"));
        let key = "sk-dummy-key-0001";
        store.set("claude", "deepseek", "api_key", key).unwrap();
        registry
            .upsert(account("deepseek", key, deepseek_api()))
            .unwrap();
        // 自取的长名字不在仓库里：保留。
        registry
            .upsert(account("gw", "internal-gateway-production-2026", serde_json::json!({})))
            .unwrap();

        assert_eq!(repair_secret_labels(&registry, &store).unwrap(), 1);
        let labels: Vec<String> = registry
            .load()
            .unwrap()
            .into_iter()
            .map(|a| a.label)
            .collect();
        assert_eq!(labels, vec!["DeepSeek".to_string(), "internal-gateway-production-2026".to_string()]);
        // 幂等。
        assert_eq!(repair_secret_labels(&registry, &store).unwrap(), 0);
    }
}
