//! CLI 进程级共享上下文：注册 Provider、打开 keyring、加载 registry。

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use subswap_core::{
    paths::AppPaths, Account, AccountRegistry, AuditLog, CredentialStore, FileStore, KeyringStore,
    ProviderRegistry,
};
use subswap_provider_antigravity::AntigravityProvider;
use subswap_provider_claude::ClaudeProvider;
use subswap_provider_codex::CodexProvider;
use subswap_provider_commandcode::CommandcodeProvider;
use subswap_provider_common::{EnvIsolatedProvider, IsolatedProvider};
use subswap_provider_cursor::CursorProvider;
use subswap_provider_kimi::KimiProvider;
use subswap_provider_opencode::{OpencodeApiKeyProvider, OpencodeProvider};
use subswap_provider_pi::PiProvider;
use subswap_provider_volcengine::VolcengineProvider;

pub struct AppContext {
    pub store: Arc<dyn CredentialStore>,
    pub registry: Arc<AccountRegistry>,
    pub claude: Arc<ClaudeProvider>,
    pub codex: Arc<CodexProvider>,
    pub kimi: Arc<KimiProvider>,
    pub cursor: Arc<CursorProvider>,
    pub opencode: Arc<OpencodeProvider>,
    pub opencode_api_key: Arc<OpencodeApiKeyProvider>,
    pub commandcode: Arc<CommandcodeProvider>,
    pub antigravity: Arc<AntigravityProvider>,
    pub volcengine: Arc<VolcengineProvider>,
    pub pi: Arc<PiProvider>,
    pub providers: ProviderRegistry,
    /// 隔离运行（`run`/`shell`/`env`）查表：provider id → 通用隔离抽象。
    /// Claude 不在此表中，走 `run.rs` 里的专用分支（macOS 钥匙串 / API 账号逻辑不适配此通用形状）。
    /// 新增一个文件型 provider 只需在这里插一行，无需再改 `run.rs` 的 dispatch 逻辑。
    pub isolated: HashMap<&'static str, Arc<dyn IsolatedProvider>>,
    /// 进程 env 隔离（`run`/`shell`/`env`）：API Key 直接注入子进程，无需物化目录。
    /// Claude 自定义 API 与 Volcengine 共用该机制，按 provider 查表，不按名分发。
    pub env_isolated: HashMap<&'static str, Arc<dyn EnvIsolatedProvider>>,
    pub audit: AuditLog,
}

impl AppContext {
    pub fn build() -> Result<Self> {
        Self::build_with_label_repair(true)
    }

    /// 只读入口不得把现有账号展示名写回 registry。
    pub fn build_without_label_repair() -> Result<Self> {
        Self::build_with_label_repair(false)
    }

    fn build_with_label_repair(repair_labels: bool) -> Result<Self> {
        // 凭证后端：明文文件 + 旧钥匙串懒迁移。避免 macOS 每次读凭证弹钥匙串授权框。
        let paths = AppPaths::resolve()?;
        let store: Arc<dyn CredentialStore> = Arc::new(FileStore::with_legacy_keyring(
            paths.credentials_file(),
            KeyringStore::new(),
        ));
        let registry = Arc::new(AccountRegistry::from_default_paths()?);
        // 历史版本可能把 API Key 存成账号 label（见 docs/troubleshooting/2026-11-30）：
        // 展示层已脱敏，这里把落盘原文改写回渠道名，registry 不再保留密钥。幂等。
        if repair_labels {
            if let Err(e) = subswap_core::repair_secret_labels(&registry, store.as_ref()) {
                tracing::warn!(err = %e, "repair secret account labels failed; continuing");
            }
        }
        subswap_provider_opencode::migrate_legacy_api_keys(store.as_ref(), &registry)?;
        // 顶层 volcengine 一次性搬进 Pi 抽屉（幂等；无 volcengine 账号时 no-op），
        // 再为旧版迁移误删 AK/SK 的 pi 账号从残留恢复（无残留则 warn，不管）。
        if let Err(e) =
            subswap_provider_pi::migrate_legacy_volcengine_to_pi(store.as_ref(), &registry)
        {
            tracing::warn!(err = %e, "migrate volcengine to pi failed; continuing");
        }
        if let Err(e) =
            subswap_provider_pi::backfill_volcengine_quota_credentials(store.as_ref(), &registry)
        {
            tracing::warn!(err = %e, "backfill pi volcengine quota AK/SK failed; continuing");
        }

        let claude = Arc::new(ClaudeProvider::new(store.clone(), registry.clone()));
        let codex = Arc::new(subswap_provider_codex::new(store.clone(), registry.clone()));
        let kimi = Arc::new(subswap_provider_kimi::new(store.clone(), registry.clone()));
        let cursor = Arc::new(CursorProvider::new(store.clone(), registry.clone())?);
        let opencode = Arc::new(subswap_provider_opencode::new(
            store.clone(),
            registry.clone(),
        ));
        let opencode_api_key = Arc::new(OpencodeApiKeyProvider::new(
            opencode.go_engine(),
            registry.clone(),
        ));
        let commandcode = Arc::new(subswap_provider_commandcode::new(
            store.clone(),
            registry.clone(),
        ));
        let antigravity = Arc::new(subswap_provider_antigravity::AntigravityProvider::new(
            store.clone(),
            registry.clone(),
        ));
        let volcengine = Arc::new(subswap_provider_volcengine::new(
            store.clone(),
            registry.clone(),
        ));
        let pi = Arc::new(subswap_provider_pi::new(store.clone(), registry.clone()));

        let mut providers = ProviderRegistry::new();
        providers.register(claude.clone());
        providers.register(codex.clone());
        providers.register(kimi.clone());
        providers.register(cursor.clone());
        providers.register(opencode.clone());
        providers.register(opencode_api_key.clone());
        providers.register(commandcode.clone());
        providers.register(antigravity.clone());
        providers.register(volcengine.clone());
        providers.register(pi.clone());

        let mut isolated: HashMap<&'static str, Arc<dyn IsolatedProvider>> = HashMap::new();
        isolated.insert("codex", codex.clone());
        isolated.insert("kimi", kimi.clone());
        isolated.insert("opencode-api-key", opencode.go_engine());
        isolated.insert("commandcode", commandcode.clone());

        let mut env_isolated: HashMap<&'static str, Arc<dyn EnvIsolatedProvider>> = HashMap::new();
        env_isolated.insert("claude", claude.clone());
        env_isolated.insert("volcengine", volcengine.clone());
        env_isolated.insert("pi", pi.clone());

        let audit = AuditLog::from_default_paths()?;

        Ok(Self {
            store,
            registry,
            claude,
            codex,
            kimi,
            cursor,
            opencode,
            opencode_api_key,
            commandcode,
            antigravity,
            volcengine,
            pi,
            providers,
            isolated,
            env_isolated,
            audit,
        })
    }

    /// 按「全局显示顺序」展开所有账号：先按 provider id 字母序（与 `ProviderRegistry` 一致），
    /// 再按 registry.toml 文件内的存储顺序。`subswap` 默认入口、`subswap swap N`、`subswap rm N`
    /// 共享同一编号映射，保证 `swap 3` 切到屏幕上看见的第 3 行。
    pub fn list_ordered(&self) -> Result<Vec<Account>> {
        let mut out = Vec::new();
        for pid in self.providers.ids() {
            out.extend(self.registry.list_by_provider(&pid)?);
        }
        Ok(out)
    }
}
