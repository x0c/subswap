# CLI 命令面

| 命令 | 说明 |
|---|---|
| `subswap` | 默认入口：扫本地自动 import → 立即显示账号骨架 → quota 渐进刷新 → 单 Provider 就绪即做 AutoSwap 决策 → 最终状态；同时 best-effort 拉起 `subswapd`（用户无感） |
| `subswap add-api [claude\|codex\|pi]` | 交互式登记自定义 API；不带 provider 时先选择 Claude Code、Codex 或 Pi，带入参时跳过选择；非交互必须显式给 provider。保存后不自动激活。`pi --preset volcengine` 可附 `--ak-id/--ak-secret`（成对）配额度查询凭据 |
| `subswap login <claude\|codex>` | 调用官方 CLI 登录流程，完成后导入/覆盖当前登录账号并标记为 active |
| `subswap login <kimi\|cursor\|commandcode\|antigravity>` | **不驱动登录**：用户先在对应客户端登录（Command Code 也可把 API key 写在 `--` 后面；Antigravity 别名 `agy`/`gemini`，当前支持 macOS 钥匙串），本命令只导入当前状态并标记为 active |
| `subswap login opencode` | 导入已登录的官方 Console 账号；未登录时调官方命令（V2 `opencode auth login opencode` / V1 `opencode console login`）登录后导入。不会把 Go API key 当成官方账号 |
| `subswap login opencode-api-key` | 单独导入 Go API key（可用 `-- <key>`）；仅手动切换和监控余量，不参与自动换号。别名 `opencode-go` |
| `subswap login volcengine` | 火山 key 导入 Pi 抽屉：`-- <key>` 导入 `pi/volcengine` slot 并激活（可附 `--ak-id/--ak-secret` 配额度；别名 `ark`）；只传 AK/SK 时为已存在 slot 账号补配；无参数时报错指引。`add-api pi --preset volcengine` 同样支持 `--ak-id/--ak-secret` |
| `subswap login pi` | Pi 账号池同步 + 扩展显式安装入口：先幂等建 `~/.pi/agent/extensions/subswap-pi` link（指向别处永不覆盖）、`node_modules` 缺失才 `npm install --ignore-scripts`、`check` 失败只警告。缺 `pi` / 缺源码只 hint。同步 live 全部 slot（active 对齐 `settings.json` 默认选择）。改完在 Pi 里 `/reload`（或重启）。详见「Pi 扩展」 |
| `subswap swap [<id\|N>] [--no-default]` | 手动切换；`<id>` 用 id/label/`<provider>/<id>`，`<N>` 用默认入口列出的全局序号。无参只打印编号清单（不查 quota）。裸数字/引用与 `swap` 完全同语义。`--no-default`（仅 Pi 有意义）只改写 slot、不更新 `settings.json` 默认选择 |
| `subswap rm <id\|N>` | 删除账号：清 subswap 记录（registry + keyring），引用形式同 `swap`。**永不因 active / `manual_only` /「请先 swap」而拒绝**——当前正在用的自定义 API 号会先退出 API 模式（Claude 恢复 `settings.json` 受管字段；Codex 恢复 `config.toml` 的 `model` / `model_provider`；清 `.subswap-api.json`）再删。删的是该 provider 当前原生登录账号时，尽力从原生客户端登出/断开（codex/kimi/commandcode 删 live 文件；claude 移除 oauthAccount 并清钥匙串/file 凭证；cursor 清桌面库或 agent 凭证，桌面运行中先请它正常退出且不再拉起；opencode 系经官方 `auth logout`，V1 `opencode-api-key` 清 live slot）；删的是 parked 账号时只清本地。原生登出失败只警告，仍清本地；若客户端仍登录，下次入口可能再导入。要重新纳入已删的号，用对应 provider 的 `login` |
| `subswap run <provider> <id> [-- args]` | 账号隔离启动：把该账号凭证投影到私有目录，设隔离环境变量后启动原生 CLI（codex/claude/kimi/commandcode/OpenCode V1 API Key/pi 有 env 映射的 slot），**不动全局活账号**；退出时吸收轮换后的凭证。Cursor、Antigravity、OpenCode 官方账号与 V2 API Key、Pi 无 env 映射的 slot 不支持此模式 |
| `subswap shell <id>` | 起一个导出好隔离环境变量的子 shell，交互里连跑多条命令；provider 从账号推断；退出时吸收凭证 |
| `subswap env <id>` | 打印 `export` 行供 `eval`。**注意**：eval 模式不持锁、退出后不吸收凭证，仅供临时短用 |
| `subswap doctor` | 环境自检（含 `[pi]`：`pi --version`、扩展 link、node>=22.19，只读不改状态） |
| `subswap status [--json] [--no-metrics] [--refresh]` | 默认是**只读快照**：导出账号、有效 quota 窗口与原始观测时间、daemon 状态与本机请求指标；不 sync active、不查额度、不自动切换、不拉 daemon、不写任何状态。供 GUI / widget / 脚本反复调用。显式 `--refresh` 时先做本地运行时凭据发现（复用与默认入口相同的仅读运行时/只写 Subswap 池逻辑，不装 Pi 扩展），再经共享采集器检查一次 quota，最后输出同构快照；不 AutoSwap、不拉 daemon |
| `subswap auth <id\|N> [--renew] [--raw]` | **受信本机消费者**的请求凭证投影：默认输出恰好一个 JSON 对象，`kind=credential`（access token / Pi 长效 API key + 可选过期时间）或 `kind=environment`（环境变量映射，如顶层 volcengine 只读兼容）；`--raw` 只输出 access token / API key 原文，供 Codex 官方 auth helper 使用。只含当前请求 secret，**绝不返回 refresh token**；普通模式投影期间不切 active、不查额度、不续期、不写 active/quota/registry/cache/audit、不拉起 daemon（例外仅为全新 home 的目录创建与一次性旧布局迁移）。`--renew` 仅在临近过期（60 秒窗）时只续期该账号（parked 走既有 OAuth，active 只走官方 app-server 协调；Pi 长效 key 直接回退投影），仍不碰额度/默认入口/AutoSwap/active 切换。stdout 是敏感数据 |

`add-api` / `login` / `swap <目标>` / `rm` 成功后的 status-after-action 见下节。

### 账号展示名与密钥

账号 `label` 只是展示名：默认入口、`subswap --json` 的 `label`、`status --json` 的 `display_label`、自动切换提示与日志一律经 `Account::display_label()` 解析，疑似密钥的 label 永不打印原文，改用渠道名（`extra.channel` → 端点推出的渠道，如 `api.deepseek.com` → `DeepSeek` → 端点 host → 账号 id）。`add-api` 把用户贴进 `--name` 的密钥写成渠道名（同机同 Provider 撞名时退回 id），密钥形态的 `--id` 直接拒绝；启动时 `repair_secret_labels` 把已落盘、且等于 CredentialStore 里某个值或带密钥前缀（≥20 字符）的 label 改回渠道名（幂等，只在真改写时写盘）。密钥只存 CredentialStore，`registry.toml` 不得出现。展示名不是账号引用：`swap`/`rm` 按存储的 label 或 id 解析，引用用 `N` / `provider/id` 最稳。详见 [troubleshooting/2026-11-30](troubleshooting/2026-11-30-default-entry-prints-api-key-label.md)。

### 只读状态快照（`status`）

`subswap status --json` 是 GUI 与 widget 的唯一读取入口。它只读 `<config>/registry.toml`、`<cache>/quota_cache.json` 与本机请求指标文件，**不构造 Provider**，因此不会读取原生客户端钥匙串、启动客户端进程或访问网络。

JSON 顶层 `schema_version` 当前为 `1`；新增字段保持追加式，旧消费者可忽略：

| 字段 | 含义 |
|---|---|
| `generated_at` | 本次快照生成时间。**不是**额度观测时间；每次重绘都会变化 |
| `stale_after_ms` | 展示/决策可接受的最大数据年龄，来自 `[quota].decision_max_age_ms` |
| `daemon_running` | PID 文件对应的进程是否存活；只探测，不发送信号 |
| `auto_swap` / `warn_pct` / `exhausted_pct` | 当前展示与自动切换配置 |
| `accounts[]` | 每个账号的 `cached_at`（原始观测时间）、`fetch_state`、`manual_only`、`error` 与有效窗口 |
| `request_metrics` | 本机请求计数器只读快照；文件缺失时仍是稳定结构，`available=false` |

账号的 `fetch_state`：

- `ready`：有未 reset 的缓存窗口，且观测年龄小于 `stale_after_ms`。
- `stale`：曾成功查询过，但所有窗口已 reset/过期，或观测年龄已超限；`cached_at` 仍保留原值，`quotas` 不展示过期数字。
- `failed`：当前没有可信额度，且有最近一次查询错误。
- `missing`：从未成功查询过；`manual_only` 的自定义 API 账号通常停在这里。

reset 已过的窗口不会伪装成当前额度；账号本身及其原始 `cached_at` 仍保留。读取 `status` 不会刷新 `cached_at`、不会写 `quota_cache.json`、不会启动 daemon，也不会更新 `request_metrics.json`。若某次查询失败晚于成功缓存（例如新数据刚拿到后又收到 429），该账号标记为 `stale` 并保留原观测时间与失败错误，不会继续显示 `ready`。消费者判断额度新鲜度应看 `accounts[].cached_at` 与 `fetch_state`，不能把顶层 `generated_at` 当作观测时间。

`status` 在全新的空 home 上同样只返回空快照：不创建 `config` / `data` / `state` / `cache` 目录，也不写任何文件。只读路径解析与写入路径解析共用同一套平台规则，但只读入口不会 `create_dir_all`。

`request_metrics` 只统计 **subswap 自己实际发起** 的直接 HTTP 请求、原生 RPC 调用与采集/缓存/合并/推迟事件。它看不到官方客户端（如 Claude Code、Codex CLI）内部自行发出的、subswap 未经过的 HTTP 流量；`native_rpc_*` 与 `http_*` 分开计数。账号维度只保存 SHA-256 短键，不包含邮箱、URL 或令牌。

GUI/小组件按秒级重绘轮询时应加 `--no-metrics`：计数器会随 60 分钟桶和账号维度增长（实测完整输出已超过 160 KiB），而图形界面只用账号与额度字段。该开关只省略 `request_metrics`，其他字段、只读语义与退出码不变；默认输出仍保留计数器供诊断。私有 Subswap Apple 客户端已改为优先请求精简输出，并在旧版 CLI 不认识该开关时回退到完整输出。

不带 `--json` 时输出同一份数据的紧凑人读视图，仍然只读。

### 请求凭证投影（`auth`）

`subswap auth <id|N>` 面向受信本机消费者（当前为 [Pi 集成](../integrations/pi/README.md)），不是给人读的日常命令。它输出恰好一个 JSON 对象，`schema_version` 当前为 `1`：

| 字段 | 含义 |
|---|---|
| `provider` / `id` | 规范化 Provider 与账号 id |
| `kind` | `credential` 或 `environment` |
| `secret` | `credential` 形态的当前 access token / API key |
| `expires_at_ms` | access token 过期时间（Unix 毫秒）；长期 API key 省略 |
| `env` | `environment` 形态的环境变量映射（如 Volcengine 的 `ANTHROPIC_AUTH_TOKEN` 与模型配置） |

约束：

- **只导出当前请求所需 secret，绝不返回 refresh token。** Codex 读取 blob 的 `tokens.access_token`；Volcengine 复用 `EnvIsolatedProvider::isolation_env`。
- 普通模式投影期间只读：不切换 active、不查额度、不续期 token、不写 active/quota/registry/cache/audit，不拉起 daemon；共享引擎的 live/legacy 读取不回填凭证仓库。例外仅为全新 home 的目录创建（`AppPaths::resolve`）与一次性旧布局迁移（keyring 懒回填、旧 OpenCode API Key 迁移），已就绪的 home 上投影本身不触发。CLI 日志走 stderr，stdout 永远恰好一个 JSON 对象。
- `subswap auth <id|N> --renew`：仍新鲜（离过期 60 秒以上）直接返回同一投影，不做网络工作；临近过期才只续期该账号——parked 走既有直连 OAuth（含 dead-token 守卫），active 只走官方协调（Codex 经官方 app-server，含身份预检与 live-owner 重验；官方协调不可用时保守拒绝）。`--renew` 同样不查额度、不跑默认入口/AutoSwap、不改 registry active、不拉起 subswapd。
- 不支持的 Provider 明确报错，不静默返回空 secret。
- `--raw` 只对 `credential` 形态输出 secret 原文加换行，不输出 JSON；用于 Codex `[model_providers.<id>.auth]` command helper。环境变量形态不支持 `--raw`。
- stdout 是敏感数据：调用方不得写入日志、会话或通知；应按凭证过期时间缓存，并在账号请求失败后丢弃重读。

### 额度窗口排序与标签

窗口顺序由**真实时长**决定，不靠枚举名字：默认入口、`status`（人读与 JSON 消费方）以及 Apple 客户端都按同一规则展示，避免某家厂商新增窗口后排在更长的窗口后面。

- 时间窗口按秒数从短到长：5h（`five_hour`）→ 7d（`seven_day`）→ 30d（`month`）。
- 非标准时长用**时长 token** 表示：`<n>d` / `<n>h` / `<n>m` / `<n>s`（例如厂商新增 20 天窗口 → `20d`）。这些 token 在 JSON 的 `window` 字段里同样稳定，客户端自行解析秒数；token 本身就是列标签，不再需要逐个补枚举。
- 非时间池（`first_party_models` / `api` / `credits` / `reset_credits`）排在所有时间窗口之后，按各自固定顺序展示；无法识别时长的窗口保留源顺序，排在最后。
- Provider 只要知道上游窗口长度，就必须走 `QuotaWindow::from_seconds` 映射（5h/7d/28–31 天自动归入标准 token，其余落到时长 token），**不要**再落到 `QuotaWindow::Custom`（`custom` 无时长，客户端只能把它排在最后且显示 `--`）。
- **多池同窗分组**：同一账号拥有多个独立额度池且含同名时间窗口时（如 Antigravity 的 `Gemini`、可选 `Gemini 4 Argon` 与 `Claude/GPT` 各有 `5h`/`7d`），Provider 在 `Quota.note` 写入 `<池名> · <桶说明>`（`Quota::pool_group()` 提取前缀）：默认入口按池分行对齐渲染，`status` 人读视图以 `|` 分隔各池，`status --json` 将同名窗口自动消歧为 `<pool_slug>_<window>`（如 `gemini_5h`、`gemini_7d`、`claude_5h`、`claude_7d`），单池 Provider 键名保持 `five_hour` / `seven_day` 不变。

后台采集节奏由默认入口与 `subswapd` 执行，普通 `status` 不参与：激活账号约每 3 分钟、停放/已确认耗尽账号约每 15 分钟；同账号真实请求仍受 90 秒最小间隔与 Provider 更严下限约束。调度只增加最多 10% 的正向抖动，不会提前；已知 reset 后延迟约 2 秒再显式采集。数据超过 5 分钟（`decision_max_age_ms`）只用于展示，不能作为自动切换依据。具体默认值以 [CONFIG.md](CONFIG.md) 为准。

`status --refresh` 是给客户端冷启动 / 回前台等**显式用户动作**使用的按需检查，不是给轮询或 Widget 使用的新后台节奏。它会先只读扫描本机已登录的各 runtime 凭据（与默认入口同构的本地发现，`Pi` 同步 `auth.json` 全量 slot，不装扩展、macOS 默认不弹窗读钥匙串），再复用默认入口的渐进采集与共享协调器检查 quota；新鲜缓存直接命中，过期或缺失项并发检查，同 Provider 串行；真实请求仍服从最小间隔、Provider 下限、跨进程 coalescing、失败退避与服务端 `Retry-After`。完成后输出的 `StatusSnapshot` schema 与普通 `status` 完全一致，且仍保留每个账号原始 `cached_at`。该 flag 不运行 AutoSwap、不启动 daemon，也不会写回任何外部 runtime 的登录态；因此只读查询设备也能做到即装即用而不会切号。旧 CLI 不支持此 flag，客户端应回退到普通 `status`。

Interactive `subswap` renders the saved account list and valid cached quota before live account discovery, then updates in place as new quota results arrive. Piped output and the existing JSON commands still produce one final result. Clients that need incremental results can explicitly use `status --json --refresh --stream`: stdout is newline-delimited schema-1 snapshots, starting with the local cache and continuing only when visible status data changes. Consumers may keep the last complete line if collection is interrupted. The existing `status --json` and `status --json --refresh` contracts are unchanged, including for Corral and widgets.

同样地，`subswapd` 每轮也会为全部已支持的 runtime（Claude、Codex、Kimi、Cursor、OpenCode、Command Code、Antigravity、Pi）自动发现尚未入池的新本地登录与 slot（`Pi` 同步全量 slot；macOS `Claude` 遵循相同无钥匙串弹窗原则），无需预先手动执行 `subswap login`。

### Automatic swap safety

The default entry and daemon preserve healthy accounts across every provider. Automatic switching requires a confirmed threshold breach or exhaustion and a confirmed usable target. Loading, query errors, quota endpoint 429, stale caches, and an earlier reset on another depleted account never justify replacing the current selection. Manual `swap` remains available independently of quota queries. See [AUTO_SWAP_DESIGN.md](design/AUTO_SWAP_DESIGN.md).

## Codex 切换生效（须重启客户端）

Codex 的手动 `swap` 与自动换号都会改 `~/.codex/auth.json`（及 registry），**默认入口与 `subswapd` 均已覆盖 Codex**。官方 Codex 把登录态缓存在进程内，**已打开的会话不会热读新号**——须重启 Codex CLI，或重载 IDE 窗口后再开对话。立刻用某号且不动全局活号：用 `subswap run codex <账号>`。禁止指望社区 Codex 热补丁。详见 [PROVIDER_KNOWLEDGE_BASE.md](PROVIDER_KNOWLEDGE_BASE.md)「切换生效边界」与 [troubleshooting/2026-09-11](troubleshooting/2026-09-11-codex-swap-requires-restart.md)。

After a successful manual Codex swap, the CLI prints `Restart running Codex CLI sessions to use this account.` The default entry gives the same reminder when it performs an automatic Codex swap. This notice applies to already running sessions; a newly started Codex process reads the selected account.

### 账号环境隔离（`run` / `shell` / `env`）

与 `swap`（全局原地切换）并存：不同终端可并行用不同账号，不改全局活账号。
机制：Codex → `CODEX_HOME`；Kimi → `KIMI_CODE_HOME`；OpenCode V1 API Key → `XDG_DATA_HOME` + `OPENCODE_AUTH_CONTENT`
（后两者走 `crates/providers/common` 的 `IsolatedProvider`，注册在 `AppContext.isolated`）；Claude → `CLAUDE_CONFIG_DIR`
（macOS 另设 `CLAUDE_SECURESTORAGE_CONFIG_DIR` 隔离钥匙串 item 命名空间，专用分支，不在该表内）。
完整设计见 [docs/design/ACCOUNT_ISOLATION_DESIGN.md](design/ACCOUNT_ISOLATION_DESIGN.md)。

Cursor 凭证在桌面应用 SQLite，切换需客户端退出后事务写入再重启确认，无法安全投影成独立目录 → 只支持全局 `login` / `swap` / `rm` / 额度查询，不支持 `run` / `shell` / `env`。

Claude 隔离只隔离账号身份，不隔离工作环境：`projects` / `sessions` / `plugins` / `skills` /
`commands` 等非账号内容共享全局 `~/.claude`。因此 `subswap run claude <账号>` 仍应能 `--resume` 其它账号留下的会话；若 resume 看不到会话，优先检查隔离目录是否误把这些非账号目录做成私有副本。

```bash
subswap run codex 6 -- --version        # 用 6 号账号在隔离环境跑 codex
subswap run kimi alice-uid              # 隔离启动 kimi（KIMI_CODE_HOME 指到私有目录）
subswap run opencode-api-key go-abcd1234 # 仅 V1 可隔离启动 Go Key
subswap run claude alice@x.com          # 隔离启动 claude（按 id 引用）
subswap shell 3                          # 进子 shell，环境已隔离到 3 号账号
eval "$(subswap env codex/bob@x.com)"   # 临时把当前 shell 指向某 codex 账号
```

- **并发与全局切换**：同一账号可同时被多个隔离会话借用；隔离会话运行时，手动 `swap` 和自动切换仍可切换该账号。若恰逢 OAuth refresh token 轮换，低概率会使其中一个会话需要重新登录（为保证全局切换始终可用而接受）。daemon 仅会跳过该具体隔离中的 Claude 账号的后台保活，避免后台刷新与其抢刷。
- **全局活账号告警**：对当前全局 active 账号起隔离会话会告警——若同时被非隔离客户端使用，可能作废其 refresh token。

### Structured activation result (`swap --json`, adopted 2026-11-02)

A successful `subswap --json swap <target>` writes exactly one JSON object to stdout: canonical `provider`, account `id`, and optional `notice` from the Provider capability. It does not print the human acknowledgement, query quota, render the post-action table, or start a status read. The confirmed native activation and its required audit/registry work complete before success is emitted. Non-JSON behavior is unchanged. Apple command receipts consume this result so provider-specific restart requirements stay owned by Rust instead of being hardcoded in Swift. Older non-structured CLI output may be parsed conservatively, but missing notices must not be invented from a provider-name branch.

### 写操作后回到状态面

`add-api` / `login` / `swap <目标>` / `rm` 成功后，先打一行结果，再打印与无参 `subswap` 相同的账号余量表（编号、`*`、quota 块一致）。约束：

- 不 `sync_local_active`：刚 `rm` 掉的号不会被当场导回。
- 不 AutoSwap：刚手动 `swap` 过去的号不会被余量刷新顶走。
- 不拉起 daemon。
- 仍走同一套 quota 缓存与节流；缓存够新时不打端点。

不附加这张表：`run` / `shell` / `env`、`doctor`、无参 `swap`、`--json`、失败或取消。

隐藏一次性命令：`subswap migrate-local` —— 从旧版本地账号目录搬到 subswap；`--help` 不可见。

辅助二进制 `subswapd`：默认入口自动 detach 拉起，负责周期 quota 轮询 / 自动切换 / Claude token 后台保活。Unix-only；Windows 只提供前台 CLI；macOS 默认不自动拉起（避免 Keychain 额外授权弹窗）。启用 macOS 自动拉起：`SUBSWAP_AUTO_DAEMON=1`。单实例靠 `<state>/subswapd.pid` 文件锁。关掉：`pkill subswapd`；禁止自动拉起：`SUBSWAP_NO_DAEMON=1`。**在 macOS 未启用自动拉起时，Codex/其它 provider 的后台自动切号不会跑**——只有主动执行无参 `subswap` 才会采样并自动切；切完仍须重启已打开的 Codex 才生效（上一节）。**换二进制后必须重启 `subswapd`**：运行中的旧进程仍按旧逻辑采样，还会把自己的额度结果（可能是空）写进共享的 `quota_cache.json`，新 CLI 在缓存下限（`quota.min_refresh_interval_ms`，默认 90 秒）内直接显示它写的结果；排查「装了新构建还是不对」时先确认 daemon 启动时间晚于安装时间。

## 火山方舟 Coding Plan

新 key 一律进 Pi 抽屉：`subswap login volcengine -- <api-key> [--ak-id <AK> --ak-secret <SK>]`（别名 `ark`）
或 `subswap add-api pi --preset volcengine --ak-id <AK> --ak-secret <SK>`；账号 id 仍是 `ark-<指纹>`，
引用形式为 `pi/<id>`（bare id 仍能解析）。顶层 `volcengine` provider 只读保留：既有账号早前已按同 id
迁进 Pi，不再从 Claude `settings.json` 导入、不参与默认入口 live 对齐，也不再收新的推理 key；旧文档里的
`volcengine/<id>` 引用已失效。

Pi 火山账号写 Pi 的 `auth.json` slot 与 `settings.json` 默认选择，端点是 OpenAI 兼容路径
`.../api/coding/v3`；模型不再绑定账号那一个值——`subswap-volcengine` 暴露扩展内置的方舟 Coding Plan
模型目录（13 个实测模型，含 `deepseek-v4-1-flash`、`kimi-k3.1-pro`，表在
[integrations/pi/src/volcengine-models.ts](../integrations/pi/src/volcengine-models.ts)），账号自身的
`model` 只在自定义端点渠道或追加目录外 id（如 `ark-code-latest`）时起作用。历史 Claude 路径
`.../api/coding` + `ark-code-latest` 只属于旧顶层实现，两者不要互相改写。全部 `manual_only`、固定订阅 `flat`，也不支持 `run` / `shell` / `env`
隔离（无 env 映射，只走文件切换）。额度与顶层旧实现共用 AK/SK V4 签名直查：先 `GetCodingPlanUsage`
百分比、空时再试 `GetAFPUsage` 绝对值，未订阅时试 `arkcli`（15s 超时）兜底，缺 AK/SK 或未订阅时显示
`custom`、不伪造余量。余量查不出见
[troubleshooting/2026-11-16](troubleshooting/2026-11-16-pi-ark-quota-shows-custom.md)，
账号与迁移细节见 [PROVIDER_KNOWLEDGE_BASE.md](PROVIDER_KNOWLEDGE_BASE.md)「火山方舟 Coding Plan」。

## OpenCode

`opencode` 只显示官方 Console 登录。`subswap login opencode` 导入当前登录及官方客户端已保存的其他账号；没有登录时交给 V2 `opencode auth login opencode` 或 V1 `opencode console login`。Console 账号只在本地记录非敏感元数据，额度走 `/console/api/go/status`，V2 切换走官方 `opencode auth switch opencode <credential-id>`。同一 workspace 的不同用户保留为不同账号。自动换号只在这些官方账号之间进行；停用账号可查余量，凭证过期时显示未知，不伪装成 0%。V1 只能发现当前账号且没有非交互切号命令。

`opencode-api-key` 单独显示 Go API key；`subswap login opencode-api-key` 可导入官方已保存的 Key，或用 `-- <key>` 显式导入。Key 的余量走 `/zen/go/v1/usage`，所有 Key 都只允许手动选择，不参与自动换号。V2 只通过官方 `opencode auth switch opencode-go <credential-id>` 切换已连接的 Key；尚未在官方客户端连接的 Key 会明确报错，先运行 `opencode auth login opencode-go`。V1 仍只改 `auth.json` 的 `opencode-go` 项并保留其他供应商。旧版本混在 `opencode` 下的 Key 在升级时自动迁入独立列表，凭证和账号 ID 保留。

隔离运行只支持 V1 Key（`XDG_DATA_HOME` + `OPENCODE_AUTH_CONTENT`）。V2 Key 与 Console 账号均不支持；V2 会明确报错，避免以错误凭证启动。

## Command Code

`subswap login commandcode` 不驱动官方登录：先 `command-code login`，或把 API key 写在 `--` 后面直接导入（别名 `command-code` / `cmd`）。切换覆盖 `~/.commandcode/auth.json`。额度走 undocumented `GET /alpha/billing/credits`（与官方 CLI `/usage` 同源，Bearer API key，**不用** Web Cookie 的 `/internal/usage`）：5h / weekly 百分比窗口 + `$` 余量（monthly+purchased+free）。5 小时滚动窗口走自动换号阈值；周 / Credits 只在明确耗尽时触发。隔离运行设 `HOME`（物化 `.commandcode/auth.json`）并注入 `COMMANDCODE_API_KEY`。

## Antigravity

**Policy hold:** The existing Antigravity quota and auto-rotation paths below access the service using native OAuth credentials or automate account rotation; Google's current terms and consumer-plan FAQ prohibit or do not support these paths. Do not run them while a compliant replacement is pending; see [provider policy and status-line limits](PROVIDER_KNOWLEDGE_BASE.md#antigravity--gemini).

`subswap login antigravity`（别名 `agy` / `gemini`）不驱动浏览器登录：先在官方 `agy` TUI 完成 Google 登录，再导入当前 macOS 钥匙串（service `gemini` / account `antigravity`）凭证；无参 `subswap` 与 `subswapd` 在采额度及自动换号前也会自动把钥匙串里外部新登录的账号入池，防止旧自动换号决策覆盖刚登录的账号。默认入口按独立额度池分行展示 `Gemini`（及独立 `Gemini 4 Argon`/`Carbon` 桶）与 `Claude/GPT` 的 `5h` / `7d` 余量；任一池 `5h` 超阈值或任一窗口明确耗尽时触发自动切换，切换后须重启已打开的 `agy` 会话。不支持 `run` / `shell` / `env` 隔离运行，也不支持 `subswap auth` 凭证投影（仅官方 `agy` 消费 OAuth 令牌）。详见 [PROVIDER_KNOWLEDGE_BASE.md](PROVIDER_KNOWLEDGE_BASE.md)「Antigravity / Gemini」。

## Cursor

`subswap login cursor` 不打开浏览器或复制 Cursor 登录流程：先在 Cursor 桌面端或 `cursor-agent` 完成登录，再运行该命令导入。之后可用通用编号或 `cursor/<邮箱>` 执行 `swap` / `rm`。
只要客户端仍登录着，打开列表就会像 Claude / Codex / Kimi 一样自动收入——包括 `rm` 删过的号：`rm` 只清 subswap 记录，不记住「这个号被删过」；客户端不登出，下次运行会自动收回。要彻底不再出现，先在客户端登出。
只装命令行、没装桌面应用时同样能导入：macOS 读官方钥匙串，Linux 读命令行登录文件。若命令行已登录但列表仍没有 Cursor，见 [troubleshooting/2026-08-14-cursor-quota-missing-cli-keychain.md](troubleshooting/2026-08-14-cursor-quota-missing-cli-keychain.md)。
若多个 Cursor 账号余量数字完全一样，见
[troubleshooting/2026-08-14-cursor-quota-cloned-across-accounts.md](troubleshooting/2026-08-14-cursor-quota-cloned-across-accounts.md)。

Cursor 正在运行时，`swap` 会先请求它正常退出，等待进程完全结束后再切换账号，成功后自动重新打开；任一步失败都会恢复原账号状态，避免 Cursor 退出时把内存中的旧凭证写回磁盘。默认入口显示：
`1st` / `API`（来自 `usage-summary` 百分比）以及 Spending 页的 **Credits 赠送余额**
（`get-credit-grants-balance`，如 `$ [$11.10 left]`）。**无赠送时不显示 `$` 列**（官方返回 `{}`），
不是漏查；有列且 `$0.00` 才表示「曾有赠送、现已用尽」。**Credits ≠ Pro 的 $20 API 已含池**——后者与
`API` 列是同一池。自动换号把 `1st` / Credits / `API` 当**并行可用池**（任一有余量即可用）。口径见
[PROVIDER_KNOWLEDGE_BASE.md](PROVIDER_KNOWLEDGE_BASE.md)「额度与刷新边界」。

## Pi 扩展

`subswap login pi` 是 Pi 扩展（`integrations/pi`）的显式安装入口，与默认入口尾部
best-effort 调用同一条 `ensure_pi_extension` 链（幂等，类比 daemon 拉起）：

- 缺 `pi` 只 hint，返回成功，不报错；
- 扩展 link（`~/.pi/agent/extensions/subswap-pi`）不存在才 `ln -s`（比较时
  canonicalize），指向别处**永不覆盖**只警告，存在但不是 symlink 同样只警告；
- `node` 需 `>=22.19`，不满足只警告并跳过依赖安装；
- 源码下 `node_modules` 缺失才 `npm install --ignore-scripts`，`npm run check`
  失败只警告；
- `SUBSWAP_NO_PI=1` 时整条链直接跳过（测试 / 用户禁用逃生口）。

从 checkout 安装（含 typecheck）：

```bash
make install-pi
```

`subswap doctor` 的 `[pi]` 段只读探针（`pi --version`、扩展 link、node 版本），
不建 link、不跑 npm。扩展源码变更后，已在运行的 Pi 仍需 `/reload` 或重启才生效；
账号增删同样要 `/reload` 或开新会话。

## 自定义 API

```bash
subswap add-api                 # 先交互选择 Claude Code 或 Codex
subswap add-api claude          # 跳过客户端选择，进入 Claude 向导
subswap add-api codex           # 跳过客户端选择，进入 Codex 向导
subswap swap deepseek
subswap swap <原 OAuth 账号>
```

不带 provider 且stdin/stdout都是终端时，`add-api` 第一项选择客户端，不再隐式默认 Claude；带 `claude` / `codex` 时跳过该项。脚本等非交互场景必须显式传 provider，避免继续依赖旧的 Claude 默认值。

### Claude Code

Claude 向导沿用 DeepSeek / Kimi / Custom 预设：

- DeepSeek 预设自动填充 `https://api.deepseek.com/anthropic`、Opus/Sonnet/Haiku 三档模型与 effort；用户只需确认名称并输入隐藏 API Key。
- Kimi 预设自动填充 `https://api.kimi.com/coding`、effort 与 `ANTHROPIC_API_KEY` 认证；向导分别选择 Opus、Sonnet、Haiku 三档。Opus/Sonnet 可选 `kimi-for-coding`、`k3`、`k3[1m]`，Haiku 可选 `kimi-for-coding` 或 `kimi-for-coding-highspeed`；三档默认均为 `kimi-for-coding`。非交互（`--yes`）同默认；可用 `--opus-model`、`--sonnet-model`、`--haiku-model` 覆盖。
- Custom 模式逐项询问端点、认证方式、Opus/Sonnet/Haiku 三档模型与 effort。

为保持 Claude Code 运行语义，subswap 自动把 Sonnet 作为默认模型、Haiku 作为子任务模型；这两个内部映射不出现在添加向导或参数中。
- 保存后只进入现有 Claude 账号列表，不自动切换；编号、`swap`、`rm` 与 OAuth 账号一致。

```bash
subswap add-api claude --preset deepseek --api-key "$DEEPSEEK_API_KEY" --yes
subswap add-api claude --preset kimi --api-key "$KIMI_API_KEY" --yes
```

自定义 API 账号没有 quota，统一标记为 `manual_only`：不能被自动选中；处于 active 时自动换号完全停用。
删除 active 的自定义 API 不会被拒绝：先恢复进入 API 模式前的受管配置，再删除本地账号与 Key。

### Codex

Codex 向导询问名称、稳定 ID、Responses API 端点、隐藏 API Key、模型与计费方式；无 Claude 的角色模型或认证字段预设。

```bash
subswap add-api codex
subswap add-api codex --id gateway --name "Gateway" \
  --endpoint "https://gateway.example.com/v1" \
  --api-key "$GATEWAY_API_KEY" --model "gpt-your-model" --yes
subswap swap gateway
subswap swap <原 Codex OAuth 账号>
```

激活使用 Codex 官方 `[model_providers.subswap]` 与 command-backed `auth`：模型、端点与 `wire_api = "responses"` 写入 `~/.codex/config.toml`，helper 执行 `subswap auth codex/<id> --raw` 按需取 Key。Key 只存 CredentialStore，不写入 `config.toml`、registry 或 shell 配置。切到另一个自定义渠道会保留首次进入 API 模式前的 OAuth 配置；切回 OAuth 或删除 active 渠道时恢复 `model` / `model_provider`、移除 Subswap Provider 与 `.subswap-api.json`，其他 Codex 配置保持不变。切换后仍需重启已经运行的 Codex 会话。

`subswap run codex <自定义渠道>` / `shell` / `env` 同样在私有 `CODEX_HOME` 物化该配置；helper 仍只从 Subswap 读取 Key，隔离 `auth.json` 不复制 Key。全局自定义渠道不会污染隔离启动的 OAuth 账号。自定义渠道无订阅 quota，全部 `manual_only`。

`subswap --json add-api <claude|codex|pi> ...` 成功时只输出一份 `provider` / `id` / `active` JSON 回执，不打印人读提示或余量表。

### Pi

Pi 抽屉用预设登记多路复用 Key，只写入 Subswap 私有凭证仓库与 registry，不主动覆盖 `~/.pi/agent/auth.json` 或激活默认模型：

```bash
subswap add-api pi --preset opencode-go --api-key "$OPENCODE_API_KEY" --yes
subswap add-api pi --preset opencode-zen --api-key "$OPENCODE_API_KEY" --yes
subswap add-api pi --preset deepseek --api-key "$DEEPSEEK_API_KEY" --yes
subswap add-api pi --preset volcengine --api-key "$ARK_KEY" --ak-id "$ARK_AK" --ak-secret "$ARK_SK" --yes
```

- 支持预设：`deepseek`、`volcengine`（`.../api/coding/v3` / 默认 `kimi-k3.1-pro`；Pi 侧 `subswap-volcengine` 暴露方舟 Coding Plan 模型目录，账号 `--model` 取目录外 id 时会追加一条；可附 `--ak-id`/`--ak-secret`（成对）配额度直查）、`opencode-go`（Go 订阅，`channel=opencode-go`，支持 `/zen/go/v1/usage` 查 `5h`/`7d`/`mo` 余量，Pi 侧暴露为 `subswap-opencode-go` 池）、`opencode-zen`（别名 `opencode`，Console 按量余额，`channel=opencode-zen`，无订阅余量显示 `custom`，Pi 侧暴露为 `subswap-opencode-zen` 池；与顶层 Console OAuth `opencode` 及 OpenCode CLI V2 的 `opencode-api-key` 互不冲突）、`custom`（须显式传 `--id`/`--endpoint`/`--model`）。
- 进程隔离映射：`deepseek` → `DEEPSEEK_API_KEY`、`kimi-coding`/`kimi` → `KIMI_API_KEY`、`opencode-go`/`opencode-zen`/`opencode` → `OPENCODE_API_KEY`，支持 `subswap run/shell/env pi/<id>`。
- 需要切 Pi 原生单槽 `auth.json` 与 `settings.json` 默认项时仍用 `subswap swap pi/<id>`（加 `--no-default` 跳过写 `settings.json`）。若仅给 Pi 扩展号池复用，无需手动 `swap`。

<!-- 该文档整理/压缩于 2026-09-05 -->
