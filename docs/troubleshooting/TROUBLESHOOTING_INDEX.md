# 故障排查索引

| 文档 | 何时该读 |
|---|---|
| [Antigravity quota says `needs re-login` while `agy` is signed in](2026-11-30-antigravity-quota-needs-re-login.md) | Active access token expired while the login remained renewable; trace overnight 401s, native renewal, recovery and the unresolved automatic-renewal safety boundary. |
| [Pi 火山渠道只能选到一个模型](2026-11-16-pi-volcengine-single-model.md) | Pi 的 `subswap-volcengine` 只列出一行（通常 `kimi-k3.1-pro`）、方舟的 DeepSeek/GLM/Doubao 模型选不到；或想用 `add-api pi --preset volcengine --model` 加模型、结果选择器没变/多出重复账号前必读。含 `enabledModels` 过滤、channel#model 不参与选型、单模型 provider 的根因与目录化修复。 |
| [Pi drawer Ark accounts show `custom` with no quota windows](2026-11-16-pi-ark-quota-shows-custom.md) | Pi 抽屉里的火山方舟（Ark Coding Plan）账号只显示 `custom`、没有 `5h/7d/mo`，`--refresh` 无变化且没有报错；排查 Pi `query_quota` channel 分发、额度 AK/SK 是否成对存在、或旧 daemon 把空结果写进 `quota_cache.json` 前必读。 |
| [Antigravity missing Gemini `7d` or unlabeled `--` pools](2026-11-14-antigravity-missing-gemini-weekly-and-unlabeled-pools.md) | Antigravity prints unlabeled `100%` + `--` windows, omits `Gemini 7d` while showing `Claude/GPT`, or shows rolling `reset in 5h/7d` on untouched 100% buckets; read before changing `retrieveUserQuotaSummary` headers/UA, `Client-Metadata`, or multi-pool rendering. |
| [Pi Codex usage-limit failover](../design/PI_EXTENSION_DESIGN.md#codex-stream-quota-refusals-2026-11-12) | Pi reports `Codex error: The usage limit has been reached` while a sibling account has quota; normalized stream error text, HTTP 200/WebSocket classification, native-adapter regression and real installed failover evidence. |
| [OpenCode 同账号重复 Console 凭证导致 quota 401](2026-10-31-opencode-duplicate-console-credential-quota-401.md) | OpenCode 号显示 `needs re-login` 但官方客户端能正常聊天，或切号瞬间当前号报 401 而发一句话就好；改 Console 额度归属、active/parked 文案或自助续期前必读 |
| [Subswap Apple 客户端额度停留在旧数据（`status --json` 管道死锁）](2026-10-25-client-frozen-quota-pipe-deadlock.md) | 终端数据正确但 Mac/iOS 客户端、菜单栏或小组件冻结在旧额度；或客户端残留长期不退出的 `subswap status --json` 子进程；改 CLI 快照输出体积 / GUI 读取方式前。 |
| [Active Claude quota `credentials expired` after idle](2026-10-25-claude-active-quota-expired-while-idle.md) | Active Claude account shows `credentials expired; open native client` / `renew` while Claude Code works, especially after hours or days of not using it; before changing active credential renewal, the official refresh lock, or per-credential usage backoff; or when a reaped `proper-lockfile` holder refreshes/deletes a same-named replacement lock (Linux inode reuse). |
| [Active Claude quota `usage unavailable` (native query)](2026-10-11-claude-active-quota-native-null.md) | Active Claude account shows `usage unavailable` / `native client returned no limits` while its login works; or before letting subswap start Claude Code to read quota. |
| [Linux prebuilt GLIBC_2.39](2026-10-09-linux-glibc-2.39-prebuilt.md) | Installed Linux `subswap` prints `GLIBC_2.39` not found / weak version, or Release binaries fail on Ubuntu 22.04-class hosts; change Linux release linking / glibc floor before shipping. |
| [`rm` active manual-only refused](2026-10-09-rm-active-manual-only.md) | `rm` asks to swap away from an active Claude custom API / `manual_only` account, or deleting the current API profile leaves API env in `settings.json`. |
| [Persistent Claude usage 429 and login recovery failure](2026-10-09-claude-persistent-usage-429.md) | Cached versus fresh 429, native-query alternatives and login-clearing side effects; preserved credentials, failed real-request recovery, and inaccessible-email support boundaries. |
| [Active Codex quota stays loading](2026-10-09-codex-active-quota-loading.md) | Codex Unix WebSocket protocol mismatch, stale daemon identity, and reset-credit detail requests delaying the active account. |
| [2026-09-29 OpenCode 换号/切模型后 `encrypted_content was not issued to this caller`](2026-09-29-opencode-reasoning-encrypted-content-caller.md) | OpenCode（含 Muse Spark 经 Zen）多轮报 400 `encrypted_content was not issued to this caller`、重试必现；或 `subswap swap` 切 `opencode-go` 号后沿用旧 OpenCode 会话前必读 |
| [2026-09-29 Healthy-account automatic swaps across providers](2026-09-29-codex-auto-swap-with-healthy-accounts.md) | Healthy Codex/OpenCode swaps caused by quota completion order; v1.11.1 correction requires confirmed need and a usable target across all providers, including failure/stale/unknown boundaries. |
| [2026-09-11 Codex 已切换但对话仍用旧号 / 以为没自动切号](2026-09-11-codex-swap-requires-restart.md) | Codex 手动或自动切号后客户端仍是旧号、误以为「没做 Codex 自动切」、或排查「能不能热切不重启 / 要不要装热补丁」前必读 |
| [2026-09-25 Codex accounts briefly show identical quotas after a swap](2026-09-25-codex-quota-cloned-after-swap.md) | Active app-server responses from a previous account can be misattributed; verify account identity before caching or displaying usage. |
| [2026-09-07 Codex 停用号长期 `401 auth failed`（只有当前号有额度）](2026-09-07-codex-parked-quota-401.md) | Codex 带 `*` 的号正常、其余 `quota 401 auth failed`；或改停用号额度 / `CodexRuntime.refresh` / 临时 `CODEX_HOME`+app-server 前必读 |
| [2026-09-05 Cursor 全员 1st 见底却切到全空号（放过 API 余量）](2026-09-05-cursor-auto-swap-to-empty-over-api-remaining.md) | Cursor `! auto: swapped to` 目标 `1st`/`API` 都是 `0%`、旁边号 `API` 还有余量；或改 Cursor 三池并行自动换号前必读 |
| [2026-09-05 Cursor Credits 误当成 `$20` API 池](2026-09-05-cursor-credits-zero-despite-claimed-remaining.md) | Cursor `$ [$0.00 left]` 与 Spending 不符、把 Pro `$20`/API 当成 Credits、某号**没有** Credits/`$` 列、或改 `get-credit-grants-balance` / 并行池换号前必读 |
| [2026-09-05 Codex 同一账号两个 `7d`（附加 gpt-reserve）](2026-09-05-codex-duplicate-7d-from-additional-rate-limits.md) | Codex 行两个 `7d`、其一 `0% left`，或主周额度有余量却被当成周耗尽；改 `wham/usage` 窗口递归 / `additional_rate_limits` 前必读 |
| [2026-08-21 Cursor 自动切到 1st 0% 号](2026-08-21-cursor-auto-swap-to-zero-over-remaining.md) | `! auto: swapped to` 目标 `1st`/`API` 都是 `0%`、旁边号 `1st` 还有余量；改自动换号候选或 Cursor `1st`/`API` 策略前必读 |
| [2026-08-15 整段 Cursor 无声消失（症状族汇总）](2026-08-15-cursor-section-silently-missing.md) | 默认入口整段 Cursor（或任何 provider）不见——不是单账号余量查不出；先分辨三种已知根因，勿直接查额度接口 |
| [2026-08-14 Cursor 多个账号额度数字完全一样](2026-08-14-cursor-quota-cloned-across-accounts.md) | 多个 Cursor 账号余量/重置时间一模一样，或切 CLI 账号后其它号额度跟着变；改 CLI 切换、live 回灌、额度归属或钥匙串写入前必读 |
| [2026-08-14 本机 Cursor 命令行已登录但 subswap 没有 Cursor 额度](2026-08-14-cursor-quota-missing-cli-keychain.md) | 整段 Cursor 不出现、导入报「请先登录」，或 `agent login` 成功后新号没入池且 `agent status` 又回到旧号；改 CLI 凭证探测、钥匙串来源、自动切换或 `auth.json` 路径前必读 |
| [2026-07-28 Claude 能正常使用但 subswap 仍显示旧 401 / 空 access 被回灌](2026-07-28-claude-working-but-quota-stale-401.md) | Claude Code 已恢复但 subswap 仍显示旧 `401 auth failed`，或 parked 长期 429 且 access 变空；改鉴权退避、live→store 回灌或空 access 判定前必读 |
| [2026-07-26 Claude 额度 `bad response` / usage 响应字段漂移](2026-07-26-claude-usage-schema-drift-bad-response.md) | Claude 额度长期 `bad response`、连带 429、账号横跳；改 usage 解析、quota 失败退避或 `refreshTokenExpiresAt` 前必读 |
| [2026-07-09 Codex 用量 401 但 CLI 能正常用](2026-07-09-codex-quota-401-despite-working-cli.md) | Codex 能对话但 subswap 显示 `401 auth failed`；改/排查 app-server 额度查询、control socket、并发安全刷新与 429 fallback 边界前必读 |
| [2026-06-18 live capture 覆盖 refresh token](2026-06-18-live-capture-clobbers-refresh-token.md) | 切换后强制重登、日志 `refreshToken is empty in store`；改 capture-on-leave / capture-on-arrival 前必读 |
| [2026-06-14 429 vs invalid_grant](2026-06-14-claude-quota-unqueryable-429-vs-invalid-grant.md) | Claude 用量忽好忽坏、全员 cached、账号横跳；改缓存节流或死 token 守卫前必读；判别限流 vs token 失效时查此 |
| [2026-06-11 Claude Code keychain ACL 中毒](2026-06-11-claude-code-keychain-acl-poisoning.md) | 切换后反复弹「security wants to access "Claude Code-credentials"」；改 Claude keychain 读写（禁止 keyring crate，只能 fork `/usr/bin/security`）前必读 |
| [2026-06-08 Codex refresh token already used](2026-06-08-codex-refresh-token-already-used.md) | Codex/Claude 报 `refresh token already used` 强制重登；排查与原生客户端同时刷新竞态时查此 |
| [2026-06-06 filestore 凭据后端](2026-06-06-filestore-credential-backend.md) | 跨平台凭据保存异常、FileStore 读写/迁移失败，或 macOS Claude 激活后仍用旧号时阅读 |
| [2026-05-29 macOS Keychain 弹窗](2026-05-29-macos-keychain-prompts.md) | macOS Keychain 反复弹权限框（历史缓解；根治见 2026-06-06 / 2026-06-11） |
| [2026-05-29 daemon keyutils session 隔离](2026-05-29-daemon-keyutils-session-isolation.md) | Linux daemon 报 credential store NoEntry、CLI 却正常；改 daemon 保活或 Linux keyring 后端前阅读 |
| [2026-05-28 TOML null 序列化](2026-05-28-toml-null-serialization.md) | `registry.toml` 写出 null → `unsupported unit type`；给进 `Account.extra` 的 Option 字段加 serde 属性前必读 |
| [2026-05-28 Claude 配置父目录污染](2026-05-28-claude-config-dir-parent-pollution.md) | `CLAUDE_CONFIG_DIR` 自定义时 `.claude.json` 写到上级；改 `global_config_path` 前必读 |

<!-- 该文档整理/压缩于 2026-09-05 -->
