//! subswap 核心：数据模型 + Provider 抽象 + 凭证仓库 + 路径与配置。

pub mod account_registry;
pub mod audit;
pub mod auto_policy;
pub mod checkout;
pub mod defaults;
pub mod error;
pub mod label;
pub mod manual_hold;
pub mod model;
pub mod paths;
pub mod provider;
pub mod quota_cache;
pub mod quota_collection;
pub mod quota_query;
pub mod quota_schedule;
pub mod registry;
pub mod request_metrics;
pub mod settings;
pub mod store;
pub mod swap;
pub mod time;

pub use account_registry::AccountRegistry;
pub use audit::{AuditEvent, AuditLog};
pub use auto_policy::{
    decide as auto_decide, AccountWithQuotas, PolicyConfig, PolicyDecision, ProviderSnapshot,
    QuotaFetchState,
};
pub use error::{Error, Result};
pub use label::{channel_name_for_url, looks_like_secret, repair_secret_labels};
pub use manual_hold::{hold_remaining_ms, record_manual_swap, record_manual_swap_with_hold};
pub use model::{
    Account, AccountId, BillingKind, ClientTarget, OfficialDisconnect, Quota, QuotaPoolSemantics,
    QuotaStatus, QuotaWindow,
};
pub use provider::{Provider, RequestCredential};
pub use quota_cache::{is_authentication_failure, CachedEntry, QuotaCache, ValidEntry};
pub use quota_collection::{
    collect_quota, collect_quota_at, invalidate_collection_state, CollectionState,
    CollectionStatus, QuotaReading,
};
pub use quota_query::query_quota_with_retry;
pub use registry::ProviderRegistry;
pub use store::{CredentialStore, FileStore, KeyringStore};
