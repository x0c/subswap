//! 默认入口的渐进式渲染：先出账号骨架，quota 拉到一个刷一个。
//!
//! 设计要点：
//! - 交互终端用 ANSI `\x1b[NA\x1b[J` 回到块首再重绘；`N` 按终端物理行数计算，避免长行软换行后旧帧残留。
//!   非交互场景仅在最终态打印一次。
//! - 不区分 stdout / stderr：所有可视输出都走 stdout 一条线，便于 `subswap | tee` 抓取。
//! - **视觉分层**：交互终端下用 ANSI dim/color 区分轻重点 —— 次要信息（编号、reset 时间、ok 状态）灰掉，
//!   告警（warn=黄、full=红）和当前激活账号（cyan/bold *）保留醒目色；非交互或重定向时全部退化为纯文本。
//! - **编号**：每行前打全局编号（跨 provider 连续）。`subswap swap N` 与 `subswap rm N` 使用 `AppContext::list_ordered`
//!   生成相同顺序，保证编号一致。

use std::io::{self, Write};

use anyhow::Result;
use chrono::{DateTime, Utc};
use subswap_core::{
    AccountWithQuotas, ProviderSnapshot, Quota, QuotaFetchState, QuotaStatus, QuotaWindow,
};
use unicode_width::UnicodeWidthChar;

pub struct InlineRenderer {
    enabled: bool,
    rendered_lines: usize,
    last_output: String,
}

impl InlineRenderer {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            rendered_lines: 0,
            last_output: String::new(),
        }
    }

    pub fn render(
        &mut self,
        snapshots: &[ProviderSnapshot],
        auto_lines: &[AutoLine],
    ) -> Result<()> {
        let output = render_to_string(snapshots, auto_lines, self.enabled);
        if self.enabled && self.last_output == output {
            return Ok(());
        }
        let mut out = io::stdout().lock();
        if self.enabled && self.rendered_lines > 0 {
            write!(out, "\x1b[{}A\x1b[J", self.rendered_lines)?;
        }
        out.write_all(output.as_bytes())?;
        out.flush()?;
        if self.enabled {
            self.rendered_lines = rendered_line_count(&output, terminal_width());
            self.last_output = output;
        }
        Ok(())
    }
}

fn terminal_width() -> usize {
    terminal_width_from_os()
        .or_else(terminal_width_from_env)
        .unwrap_or(80)
        .max(1)
}

#[cfg(unix)]
fn terminal_width_from_os() -> Option<usize> {
    use std::os::fd::AsRawFd;

    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // 只读 stdout 的 TTY 尺寸；失败时回退到 COLUMNS/80。
    let result = unsafe { libc::ioctl(io::stdout().as_raw_fd(), libc::TIOCGWINSZ, &mut size) };
    if result == 0 && size.ws_col > 0 {
        Some(size.ws_col as usize)
    } else {
        None
    }
}

#[cfg(not(unix))]
fn terminal_width_from_os() -> Option<usize> {
    None
}

fn terminal_width_from_env() -> Option<usize> {
    std::env::var("COLUMNS").ok()?.parse::<usize>().ok()
}

fn rendered_line_count(output: &str, terminal_width: usize) -> usize {
    let width = terminal_width.max(1);
    output
        .split_inclusive('\n')
        .map(|segment| {
            let has_newline = segment.ends_with('\n');
            let text = segment.strip_suffix('\n').unwrap_or(segment);
            if has_newline || !text.is_empty() {
                physical_rows(text, width)
            } else {
                0
            }
        })
        .sum()
}

fn physical_rows(line: &str, terminal_width: usize) -> usize {
    let visible_width = visible_width(line);
    visible_width.div_ceil(terminal_width).max(1)
}

fn visible_width(text: &str) -> usize {
    let mut width = 0;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            skip_ansi_sequence(&mut chars);
            continue;
        }
        width += ch.width().unwrap_or(0);
    }
    width
}

fn skip_ansi_sequence<I>(chars: &mut std::iter::Peekable<I>)
where
    I: Iterator<Item = char>,
{
    if chars.next_if_eq(&'[').is_none() {
        return;
    }
    for ch in chars.by_ref() {
        if ('@'..='~').contains(&ch) {
            break;
        }
    }
}

/// 默认入口里被 AutoSwapPolicy 触发的提示行。挂在对应 Provider 块顶部展示。
pub struct AutoLine {
    pub provider: String,
    pub text: String,
    pub kind: AutoLineKind,
}

#[derive(Clone, Copy)]
pub enum AutoLineKind {
    /// 成功切换、信息类。bold cyan。
    Info,
    /// 失败 / degrade。red。
    Error,
}

pub fn render_to_string(
    snapshots: &[ProviderSnapshot],
    auto_lines: &[AutoLine],
    color: bool,
) -> String {
    let mut out = String::new();
    let has_any = snapshots.iter().any(|s| !s.accounts.is_empty()) || !auto_lines.is_empty();
    if !has_any {
        out.push_str(
            "No accounts. Sign in to a supported client, then run `subswap login <provider>`.\n",
        );
        return out;
    }

    let layout = render_layout(snapshots);
    let mut global_index: usize = 0;
    for snap in snapshots {
        let has_notice = auto_lines.iter().any(|line| line.provider == snap.provider);
        if snap.accounts.is_empty() && !has_notice {
            continue;
        }
        out.push_str(&format!("{}\n", style(color, "1", &snap.provider)));

        for line in auto_lines
            .iter()
            .filter(|line| line.provider == snap.provider)
        {
            let sgr = match line.kind {
                AutoLineKind::Info => "1;36",
                AutoLineKind::Error => "31",
            };
            out.push_str(&format!(
                "  {}\n",
                style(color, sgr, &format!("! {}", line.text))
            ));
        }

        let pool_width = provider_pool_width(&snap.accounts);
        for awq in &snap.accounts {
            global_index += 1;
            out.push_str(&render_row(awq, global_index, layout, pool_width, color));
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

#[derive(Clone, Copy)]
struct RenderLayout {
    index_width: usize,
    name_width: usize,
    quota_width: usize,
}

fn render_layout(snapshots: &[ProviderSnapshot]) -> RenderLayout {
    let account_count = snapshots.iter().map(|s| s.accounts.len()).sum::<usize>();
    let index_width = account_count.to_string().len().max(2);
    let name_width = snapshots
        .iter()
        .flat_map(|s| s.accounts.iter())
        .map(|a| account_name(a).chars().count())
        .max()
        .unwrap_or(0)
        .clamp(16, 36);
    let quota_width = snapshots
        .iter()
        .flat_map(|s| s.accounts.iter())
        .flat_map(|a| a.quotas.iter())
        .filter(|q| quota_has_display_value(q))
        .map(|q| visible_width(&format_quota_compact(q, false)))
        .max()
        .unwrap_or(0);

    RenderLayout {
        index_width,
        name_width,
        quota_width,
    }
}

fn provider_pool_width(accounts: &[AccountWithQuotas]) -> usize {
    accounts
        .iter()
        .flat_map(|a| a.quotas.iter())
        .filter(|q| quota_has_display_value(q))
        .filter_map(|q| q.pool_group())
        .map(visible_width)
        .max()
        .unwrap_or(0)
}

fn render_row(
    awq: &AccountWithQuotas,
    index: usize,
    layout: RenderLayout,
    pool_width: usize,
    color: bool,
) -> String {
    let active = awq.account.active;
    let star_plain = if active { "*" } else { " " };
    let star = if active {
        style(color, "1;36", star_plain)
    } else {
        star_plain.into()
    };
    let num_plain = format!("{index:>width$}", width = layout.index_width);
    let num = style(color, "2", &num_plain);

    let name_plain = truncate_to_width(&account_name(awq), layout.name_width);
    let name_padded = format!("{name_plain:<width$}", width = layout.name_width);
    let cont_indent =
        " ".repeat(2 + 1 + 1 + layout.index_width + 1 + visible_width(&name_padded) + 2);
    // 激活账号保持默认色（视觉上比 dim 的兄弟亮），非激活整体灰掉。
    let name = if active {
        name_padded
    } else {
        style(color, "2", &name_padded)
    };

    match &awq.fetch_state {
        QuotaFetchState::Ready => {
            if let Some(lines) =
                render_grouped_quotas(&awq.quotas, layout.quota_width, pool_width, color, None)
            {
                return join_account_lines(&star, &num, &name, &cont_indent, &lines);
            }
        }
        QuotaFetchState::Stale { cached_at, error } => {
            let age = format_age(*cached_at);
            let reason = compact_error(error);
            let tag = style(color, "2", &format!("(cached ~{age} · {reason})"));
            if let Some(lines) = render_grouped_quotas(
                &awq.quotas,
                layout.quota_width,
                pool_width,
                color,
                Some(&tag),
            ) {
                return join_account_lines(&star, &num, &name, &cont_indent, &lines);
            }
        }
        _ => {}
    }

    let body = match &awq.fetch_state {
        QuotaFetchState::Loading => style(color, "2", "quota loading"),
        QuotaFetchState::Failed(err) => {
            let compact = compact_error(err);
            // compact 本身可能已是 `quota ...` 开头（如协调器错误），避免拼成 `quota quota ...`。
            let text = if compact.strip_prefix("quota ").is_some() || compact == "quota" {
                compact
            } else {
                format!("quota {compact}")
            };
            // auth/rate-limit 用红，其他错误（network/timeout）也用红——
            // 失败状态本身就是高 signal，不需要再细分。
            style(color, "31", &text)
        }
        QuotaFetchState::Ready => render_quota_parts(&awq.quotas, layout.quota_width, color),
        QuotaFetchState::Stale { cached_at, error } => {
            // 缓存数据 + 「为什么在用缓存」：年龄 + 压缩后的失败原因,让用户一眼看出是限流/网络等。
            let parts = render_quota_parts(&awq.quotas, layout.quota_width, color);
            let age = format_age(*cached_at);
            let reason = compact_error(error);
            let tag = style(color, "2", &format!("(cached ~{age} · {reason})"));
            if parts.is_empty() {
                tag
            } else {
                format!("{parts}  {tag}")
            }
        }
    };

    if body.is_empty() {
        if awq.account.manual_only() {
            let tag = style(color, "2", "custom");
            format!("  {star} {num} {name}  {tag}")
        } else {
            format!("  {star} {num} {name}")
        }
    } else {
        format!("  {star} {num} {name}  {body}")
    }
}

fn join_account_lines(
    star: &str,
    num: &str,
    name: &str,
    cont_indent: &str,
    lines: &[String],
) -> String {
    let mut out = String::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx == 0 {
            out.push_str(&format!("  {star} {num} {name}  {line}"));
        } else {
            out.push('\n');
            out.push_str(cont_indent);
            out.push_str(line);
        }
    }
    out
}

/// 当账号下的可展示额度显式携带子池名（如 `Gemini` / `Claude/GPT`）时，按池出现顺序分行对齐渲染。
fn render_grouped_quotas(
    quotas: &[Quota],
    quota_width: usize,
    pool_width: usize,
    color: bool,
    stale_tag: Option<&str>,
) -> Option<Vec<String>> {
    let displayable: Vec<&Quota> = quotas
        .iter()
        .filter(|q| quota_has_display_value(q))
        .collect();
    if displayable.is_empty() || !displayable.iter().any(|q| q.pool_group().is_some()) {
        return None;
    }
    let mut groups: Vec<(&str, Vec<Quota>)> = Vec::new();
    for q in displayable {
        let label = q.pool_group().unwrap_or("");
        if let Some((_, bucket)) = groups.iter_mut().find(|(g, _)| *g == label) {
            bucket.push(q.clone());
        } else {
            groups.push((label, vec![q.clone()]));
        }
    }
    let width = pool_width.max(
        groups
            .iter()
            .map(|(g, _)| visible_width(g))
            .max()
            .unwrap_or(0),
    );
    let mut lines = Vec::with_capacity(groups.len());
    for (idx, (group_name, group_quotas)) in groups.into_iter().enumerate() {
        let padded = pad_visible(group_name.to_string(), width);
        let group_styled = style(color, "2", &padded);
        let parts = render_quota_parts(&group_quotas, quota_width, color);
        let mut line = if width > 0 {
            format!("{group_styled}  {parts}")
        } else {
            parts
        };
        if idx == 0 {
            if let Some(tag) = stale_tag {
                line.push_str("  ");
                line.push_str(tag);
            }
        }
        lines.push(line);
    }
    Some(lines)
}

pub fn account_name(awq: &AccountWithQuotas) -> String {
    // 展示名统一走 core 的脱敏入口：registry 里历史遗留的密钥 label 绝不打印原文。
    awq.account.display_label()
}

/// 把形如 `org-foo::alice@x.com` 的复合 id 截取展示用尾段。
///
/// 只处理 id（`login →` 回执等）；账号名一律走 [`subswap_core::Account::display_label`]。
pub fn account_ref(value: &str) -> String {
    value
        .rsplit_once("::")
        .map(|(_, tail)| tail.to_string())
        .unwrap_or_else(|| value.to_string())
}

pub fn truncate_to_width(value: &str, width: usize) -> String {
    let count = value.chars().count();
    if count <= width {
        return value.to_string();
    }
    if width <= 1 {
        return "…".into();
    }
    let keep = width - 1;
    format!("{}…", value.chars().take(keep).collect::<String>())
}

/// 用于把 auto policy 的 reason 字符串归类到易读短语；正则/关键词依赖与 core 一致。
pub fn compact_policy_reason(reason: &str) -> String {
    if reason.contains("no swap candidate") {
        "no candidate".into()
    } else if reason.contains("quota fetch failed") {
        "quota unavailable".into()
    } else {
        compact_error(reason)
    }
}

/// 把 reqwest/底层错误压成一行用户友好短语。语义粗判，不需要精确分类。
pub fn compact_error(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    // 429 的上游正文可能包含 401 或 re-login，限流不能误报成登录失效。
    if lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("too many requests")
    {
        return "429 rate limited".into();
    }
    if lower.contains("no keyring entry")
        || lower.contains("no matching entry")
        || lower.contains("no credentials")
    {
        if lower.contains("subswap login codex") {
            return "missing credentials; run `subswap login codex`".into();
        }
        if lower.contains("subswap login claude") {
            return "missing credentials; run `subswap login claude`".into();
        }
        return "missing credentials; re-login".into();
    }
    if lower.contains("credential store") {
        return "keyring error".into();
    }
    // refresh token 作废 → 必须在原生客户端重新登录(parked 自刷无法救回)。
    // 排在 401 之前:它本质也是鉴权失效,但提示更具体。
    if lower.contains("re-login") || lower.contains("invalid_grant") {
        return "needs re-login".into();
    }
    if lower.contains("credential expired") {
        return "credentials expired; open native client".into();
    }
    if lower.contains("usage unavailable") {
        return "usage unavailable".into();
    }
    if lower.contains("quota query already in progress") {
        return "usage refresh in progress".into();
    }
    if lower.contains("401")
        || lower.contains("unauthorized")
        || lower.contains("authentication")
        || lower.contains("invalid authentication credentials")
    {
        return "401 auth failed".into();
    }
    if lower.contains("timeout") {
        if let Some(attempts) = attempt_count(err) {
            return format!("timeout after {attempts} attempts");
        }
        return "timeout".into();
    }
    if lower.contains("network") || lower.contains("request ") {
        return "network error".into();
    }
    if lower.contains("parse") || lower.contains("not json") {
        return "bad response".into();
    }
    if lower.contains("missing") {
        return "missing metadata".into();
    }
    err.split(':').next().unwrap_or("error").trim().to_string()
}

fn attempt_count(err: &str) -> Option<&str> {
    let after = err.rsplit_once(" after ")?.1;
    let (count, tail) = after.split_once(" attempt")?;
    if count.chars().all(|c| c.is_ascii_digit()) && (tail.starts_with('s') || tail.is_empty()) {
        Some(count)
    } else {
        None
    }
}

pub fn format_quota_compact(q: &Quota, color: bool) -> String {
    let w_label = match q.window {
        QuotaWindow::FiveHour => "5h".to_string(),
        QuotaWindow::SevenDay => "7d".to_string(),
        QuotaWindow::Month => "mo".to_string(),
        // Cursor 官方模型窗口；必须短标签，否则默认入口一行会被撑爆。
        QuotaWindow::FirstPartyModels => "1st".to_string(),
        QuotaWindow::Api => "API".to_string(),
        // Cursor 套餐 Credits；`$` 短标签，余量按分→美元展示。
        QuotaWindow::Credits => "$".to_string(),
        // Codex 重置道具；`RS` 短标签，展示可用张数（`used`）而非百分比。
        QuotaWindow::ResetCredits => "RS".to_string(),
        // 无时长信息：不猜长度，避免把未知窗口画成某个已知窗口。
        QuotaWindow::Custom => "--".to_string(),
        // 时长 token 本身就是标签（如 `20d` / `3h`），不新增枚举。
        QuotaWindow::Timed(seconds) => QuotaWindow::duration_token(seconds),
    };
    // 重置道具：`used` 存可用张数（`limit` 固定 0，不参与百分比语义）。
    // 时间是道具过期（不是额度重置），用 `exp` 与 5h/7d 的 `reset` 区分。
    if matches!(q.window, QuotaWindow::ResetCredits) {
        let count_plain = if q.used == 1 {
            "1 reset"
        } else {
            &format!("{} resets", q.used)
        };
        let exp_plain = q
            .reset_at
            .map(format_reset_at)
            .unwrap_or_else(|| "--".into());
        let w_styled = style(color, "2", &format!("{w_label:<2}"));
        let bracket_l = style(color, "2", "[");
        let bracket_r = style(color, "2", "]");
        let count = style(color, status_sgr(q.status), count_plain);
        let exp_padded = format!("exp {exp_plain:<6}");
        let exp = style(color, "2", &exp_padded);
        return format!("{w_styled} {bracket_l}{count} {exp}{bracket_r}");
    }
    // 百分比窗口：数据层 `Quota.used` 仍是已用百分比，仅在展示层翻转成余量。
    // Credits：`used`/`limit` 存分，展示美元余量。
    let usage_plain = if matches!(q.window, QuotaWindow::Credits) {
        if q.limit > 0 {
            let remaining_cents = q.limit.saturating_sub(q.used);
            format!("${:.2} left", remaining_cents as f64 / 100.0)
        } else {
            "--".into()
        }
    } else if q.limit > 0 {
        format!("{:>3}% left", q.limit.saturating_sub(q.used))
    } else {
        "--".into()
    };
    let reset_plain = q
        .reset_at
        .map(format_reset_at)
        .unwrap_or_else(|| "--".into());

    let usage_sgr = status_sgr(q.status);
    // 耗尽窗口（0% 已是加粗红）把 `reset in xx` 一并标红，避免同一块只剩一半警示色。
    let reset_sgr = if matches!(q.status, QuotaStatus::Exhausted) {
        usage_sgr
    } else {
        "2"
    };

    let w_styled = style(color, "2", &format!("{w_label:<2}"));
    let bracket_l = style(color, "2", "[");
    let bracket_r = style(color, "2", "]");
    let usage = style(color, usage_sgr, &usage_plain);
    let reset_padded = format!("reset {reset_plain:<6}");
    let reset = style(color, reset_sgr, &reset_padded);

    format!("{w_styled} {bracket_l}{usage} {reset}{bracket_r}")
}

fn status_sgr(status: QuotaStatus) -> &'static str {
    match status {
        // ok 灰掉，让用户视线略过；warn 黄，full 红+加粗，Unknown 也灰。
        QuotaStatus::Ok | QuotaStatus::Unknown => "2",
        QuotaStatus::Warn => "33",
        QuotaStatus::Exhausted => "1;31",
    }
}

pub fn quota_has_display_value(q: &Quota) -> bool {
    q.limit > 0 || q.reset_at.is_some() || !matches!(q.status, QuotaStatus::Unknown)
}

/// 窗口的展示顺序：时间窗口按**真实时长**从短到长，非时间池排在其后。
///
/// 不依赖窗口名单：厂商新增窗口长度（如 20 天）一定落在 7d 与月之间，
/// 而不是像枚举写法那样掉到所有已知窗口之后。
pub(crate) fn window_display_order(window: QuotaWindow) -> (u8, u64, u8) {
    if let Some(seconds) = window.duration_seconds() {
        return (0, seconds, 0);
    }
    let pool = match window {
        QuotaWindow::FirstPartyModels => 0,
        QuotaWindow::Api => 1,
        // Credits 追加在 1st / API 之后；重置道具挂最后（Custom 之前）。
        QuotaWindow::Credits => 2,
        QuotaWindow::ResetCredits => 3,
        QuotaWindow::Custom => 4,
        // 时间窗口在函数开头已返回；这里只为满足穷尽匹配。
        QuotaWindow::FiveHour
        | QuotaWindow::SevenDay
        | QuotaWindow::Month
        | QuotaWindow::Timed(_) => 5,
    };
    (1, 0, pool)
}

fn render_quota_parts(quotas: &[Quota], quota_width: usize, color: bool) -> String {
    let mut sorted: Vec<&Quota> = quotas
        .iter()
        .filter(|q| quota_has_display_value(q))
        .collect();
    sorted.sort_by_key(|q| window_display_order(q.window));
    let parts: Vec<String> = sorted
        .into_iter()
        .map(|q| pad_visible(format_quota_compact(q, color), quota_width))
        .collect();
    if parts.is_empty() {
        if quotas.is_empty() {
            String::new()
        } else {
            style(color, "2", "quota unknown")
        }
    } else {
        parts.join("  ")
    }
}

fn pad_visible(value: String, width: usize) -> String {
    let padding = width.saturating_sub(visible_width(&value));
    if padding == 0 {
        value
    } else {
        format!("{value}{}", " ".repeat(padding))
    }
}

fn format_age(cached_at: DateTime<Utc>) -> String {
    let delta = Utc::now().signed_duration_since(cached_at);
    let seconds = delta.num_seconds().max(0);
    if seconds < 90 * 60 {
        format!("{}m ago", (seconds + 59) / 60)
    } else if seconds < 48 * 60 * 60 {
        format!("{}h ago", (seconds + 3599) / 3600)
    } else {
        format!("{}d ago", (seconds + 86_399) / 86_400)
    }
}

pub fn format_reset_at(reset_at: DateTime<Utc>) -> String {
    let delta = reset_at.signed_duration_since(Utc::now());
    let seconds = delta.num_seconds();
    if seconds <= 0 {
        "now".into()
    } else if seconds < 90 * 60 {
        format!("in {}m", (seconds + 59) / 60)
    } else if seconds < 48 * 60 * 60 {
        format!("in {}h", (seconds + 3599) / 3600)
    } else {
        format!("in {}d", (seconds + 86_399) / 86_400)
    }
}

/// ANSI SGR 包装；`color=false` 时直接返回原文，便于管道 / `--no-color` 场景。
fn style(color: bool, sgr: &str, body: &str) -> String {
    if !color || sgr.is_empty() {
        return body.to_string();
    }
    format!("\x1b[{sgr}m{body}\x1b[0m")
}

#[cfg(test)]
mod tests {
    use super::*;
    use subswap_core::AccountId;
    use subswap_core::QuotaPoolSemantics;

    fn quota(window: QuotaWindow, used: u64, limit: u64, status: QuotaStatus) -> Quota {
        Quota {
            provider: "test".into(),
            account_id: AccountId("a".into()),
            window,
            used,
            limit,
            reset_at: Some(Utc::now() + chrono::Duration::hours(2)),
            status,
            note: None,
        }
    }

    #[test]
    fn quota_format_is_block_like_plain() {
        let text = format_quota_compact(
            &quota(QuotaWindow::FiveHour, 6, 100, QuotaStatus::Ok),
            false,
        );
        assert!(text.starts_with("5h [ 94% left"));
        assert!(text.contains("reset in 2h"));
        assert!(!text.contains("ok"), "status text block must be gone");
        assert!(!text.contains('\x1b'), "plain mode must not emit escapes");
    }

    #[test]
    fn cursor_quota_shows_remaining_like_other_providers() {
        let first_party = format_quota_compact(
            &quota(QuotaWindow::FirstPartyModels, 59, 100, QuotaStatus::Ok),
            false,
        );
        let api = format_quota_compact(&quota(QuotaWindow::Api, 57, 100, QuotaStatus::Ok), false);
        assert!(first_party.starts_with("1st [ 41% left"));
        assert!(api.starts_with("API [ 43% left"));
        assert!(!first_party.contains("used"));
        assert!(!api.contains("used"));
    }

    #[test]
    fn cursor_credits_shows_dollar_remaining() {
        let text = format_quota_compact(
            &quota(QuotaWindow::Credits, 1288, 2000, QuotaStatus::Ok),
            false,
        );
        assert!(text.starts_with("$  [$7.12 left"), "got {text:?}");
        assert!(!text.contains('%'));
    }

    #[test]
    fn quota_format_paints_warn_yellow_full_red() {
        let warn = format_quota_compact(
            &quota(QuotaWindow::FiveHour, 95, 100, QuotaStatus::Warn),
            true,
        );
        assert!(
            warn.contains("\x1b[33m"),
            "warn must use yellow SGR: {warn:?}"
        );
        let full = format_quota_compact(
            &quota(QuotaWindow::FiveHour, 100, 100, QuotaStatus::Exhausted),
            true,
        );
        assert!(
            full.contains("\x1b[1;31m"),
            "exhausted must use bold red: {full:?}"
        );
        assert!(
            full.contains("\x1b[1;31mreset in 2h"),
            "exhausted reset countdown must share the red paint: {full:?}"
        );
        assert!(
            !warn.contains("\x1b[1;31mreset"),
            "warn reset countdown stays dim: {warn:?}"
        );
        // ok 的 reset 仍是 dim，不要顺手把整张表都染色。
        let ok = format_quota_compact(&quota(QuotaWindow::FiveHour, 6, 100, QuotaStatus::Ok), true);
        assert!(
            ok.contains("\x1b[2mreset in 2h"),
            "ok reset countdown must stay dim: {ok:?}"
        );
    }

    #[test]
    fn unknown_quota_without_data_is_hidden() {
        let q = Quota {
            provider: "test".into(),
            account_id: AccountId("a".into()),
            window: QuotaWindow::Month,
            used: 0,
            limit: 0,
            reset_at: None,
            status: QuotaStatus::Unknown,
            note: None,
        };
        assert!(!quota_has_display_value(&q));
    }

    #[test]
    fn compact_error_preserves_timeout_attempt_count() {
        let text = compact_error("quota fetch: quota fetch timeout after 2 attempts");
        assert_eq!(text, "timeout after 2 attempts");
    }

    #[test]
    fn compact_error_names_missing_credentials() {
        let text = compact_error(
            "credential store: no keyring entry for codex:x:auth_json; run `subswap login codex`",
        );
        assert_eq!(text, "missing credentials; run `subswap login codex`");
    }

    #[test]
    fn compact_error_names_claude_missing_credentials() {
        let text =
            compact_error("no credentials for claude:a@x.com; run `subswap login claude` ...");
        assert_eq!(text, "missing credentials; run `subswap login claude`");
    }

    #[test]
    fn compact_error_names_platform_missing_credentials() {
        let text = compact_error("credential store: No matching entry found in secure storage");
        assert_eq!(text, "missing credentials; re-login");
    }

    #[test]
    fn compact_error_names_dead_refresh_token() {
        // parked 账号 refresh token 作废:展示具体的 re-login 提示,而非泛化的 401。
        assert_eq!(
            compact_error(
                "quota fetch: re-login required for claude:a@x.com; refresh token invalid"
            ),
            "needs re-login"
        );
        assert_eq!(
            compact_error("refresh returned 400 Bad Request: {\"error\":\"invalid_grant\"}"),
            "needs re-login"
        );
    }

    #[test]
    fn compact_error_distinguishes_expiry_unknown_and_throttling() {
        assert_eq!(
            compact_error("quota fetch: Claude credential expired; open Claude Code to renew"),
            "credentials expired; open native client"
        );
        assert_eq!(
            compact_error("quota fetch: Claude usage unavailable; no valid quota windows"),
            "usage unavailable"
        );
        assert_eq!(
            compact_error("quota fetch: 429 rate limited: usage endpoint throttled"),
            "429 rate limited"
        );
        assert_eq!(
            compact_error("quota fetch: 429 rate limited: 401 unauthorized; re-login"),
            "429 rate limited"
        );
    }

    #[test]
    fn failed_state_does_not_duplicate_quota_prefix() {
        // 协调器错误自带 `quota` 前缀时，不能拼成 `quota quota ...`。
        let snap = ProviderSnapshot {
            provider: "claude".into(),
            pool_semantics: QuotaPoolSemantics::Stacked,
            accounts: vec![make_awq(
                "a@x.com",
                false,
                QuotaFetchState::Failed(
                    "quota fetch: quota reading expired after reset; waiting for the next refresh"
                        .into(),
                ),
            )],
        };
        let text = render_to_string(&[snap], &[], false);
        assert!(text.contains("quota fetch"), "{text}");
        assert!(!text.contains("quota quota"), "{text}");
    }

    fn make_awq(id: &str, active: bool, fetch: QuotaFetchState) -> AccountWithQuotas {
        AccountWithQuotas {
            account: subswap_core::Account {
                provider: "test".into(),
                id: AccountId(id.into()),
                label: id.into(),
                active,
                created_at: Utc::now(),
                last_used_at: None,
                priority: 100,
                extra: serde_json::Map::new(),
            },
            quotas: Vec::new(),
            fetch_state: fetch,
        }
    }

    #[test]
    fn render_to_string_emits_global_numbers() {
        let snap_a = ProviderSnapshot {
            provider: "claude".into(),
            pool_semantics: QuotaPoolSemantics::Stacked,
            accounts: vec![
                make_awq("a@x.com", true, QuotaFetchState::Loading),
                make_awq("b@x.com", false, QuotaFetchState::Loading),
            ],
        };
        let snap_b = ProviderSnapshot {
            provider: "codex".into(),
            pool_semantics: QuotaPoolSemantics::Stacked,
            accounts: vec![make_awq("c@x.com", false, QuotaFetchState::Loading)],
        };
        let text = render_to_string(&[snap_a, snap_b], &[], false);
        assert!(text.contains(" 1 a@x.com"), "{text}");
        assert!(text.contains(" 2 b@x.com"), "{text}");
        assert!(text.contains(" 3 c@x.com"), "{text}");
    }

    #[test]
    fn render_to_string_shows_notice_for_provider_with_zero_accounts() {
        // 客户端登录着但同步失败:该 provider 一个账号都没有,但必须有一行说明原因,
        // 不能像过去那样整段静默消失(见 sync_local_active 的 signed_in_but_untracked)。
        let claude = ProviderSnapshot {
            provider: "claude".into(),
            pool_semantics: QuotaPoolSemantics::Stacked,
            accounts: vec![make_awq("a@x.com", true, QuotaFetchState::Ready)],
        };
        let cursor = ProviderSnapshot {
            provider: "cursor".into(),
            pool_semantics: QuotaPoolSemantics::Parallel,
            accounts: Vec::new(),
        };
        let notices = [AutoLine {
            provider: "cursor".into(),
            text:
                "signed in as auth0|u1 but not tracked (bad response); run `subswap login cursor`"
                    .into(),
            kind: AutoLineKind::Error,
        }];
        let text = render_to_string(&[claude, cursor], &notices, false);
        assert!(
            text.contains("cursor"),
            "provider header must still print: {text}"
        );
        assert!(
            text.contains("signed in as auth0|u1 but not tracked"),
            "notice line must print even with zero accounts: {text}"
        );
    }

    #[test]
    fn quota_parts_render_5h_before_7d_regardless_of_provider_return_order() {
        // Kimi 的 /usages 先给 7d(usage 字段)再给 5h(limits[]);Claude 反过来。
        // 渲染必须与 provider 返回顺序无关,统一展示 5h 在前。
        let reversed = vec![
            quota(QuotaWindow::SevenDay, 25, 100, QuotaStatus::Ok),
            quota(QuotaWindow::FiveHour, 23, 100, QuotaStatus::Ok),
        ];
        let rendered = render_quota_parts(&reversed, 0, false);
        let pos_5h = rendered.find("5h").expect("5h label present");
        let pos_7d = rendered.find("7d").expect("7d label present");
        assert!(pos_5h < pos_7d, "expected 5h before 7d, got: {rendered}");
    }

    /// 厂商新增非标准窗口（20d）必须按时长插入 7d 与月之间，而不是排在所有已知窗口之后。
    #[test]
    fn quota_parts_order_timed_windows_by_duration_not_by_name() {
        let quotas = vec![
            quota(QuotaWindow::Month, 10, 100, QuotaStatus::Ok),
            quota(QuotaWindow::FirstPartyModels, 10, 100, QuotaStatus::Ok),
            quota(
                QuotaWindow::from_seconds(20 * 86_400),
                10,
                100,
                QuotaStatus::Ok,
            ),
            quota(QuotaWindow::SevenDay, 10, 100, QuotaStatus::Ok),
            quota(
                QuotaWindow::from_seconds(3 * 3_600),
                10,
                100,
                QuotaStatus::Ok,
            ),
            quota(QuotaWindow::FiveHour, 10, 100, QuotaStatus::Ok),
            quota(QuotaWindow::Custom, 0, 0, QuotaStatus::Unknown),
        ];
        let rendered = render_quota_parts(&quotas, 0, false);
        let order = ["3h", "5h", "7d", "20d", "mo", "1st", "--"];
        let positions: Vec<usize> = order
            .iter()
            .map(|label| {
                rendered
                    .find(label)
                    .unwrap_or_else(|| panic!("{label} missing: {rendered}"))
            })
            .collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "unexpected order: {rendered}"
        );
        // 3h 比 5h 短，必须排在它前面；20d 必须落在 7d 与 30d 之间。
        assert!(rendered.contains("3h"));
        assert!(rendered.contains("20d"));
    }

    #[test]
    fn reset_credits_format_shows_count_not_percent() {
        let single = Quota {
            provider: "codex".into(),
            account_id: AccountId("a".into()),
            window: QuotaWindow::ResetCredits,
            used: 1,
            limit: 0,
            reset_at: Some(Utc::now() + chrono::Duration::days(29)),
            status: QuotaStatus::Ok,
            note: Some("1 available: Full reset (Weekly + 5 hr)".into()),
        };
        let text = format_quota_compact(&single, false);
        assert!(text.starts_with("RS [1 reset"), "got {text:?}");
        assert!(text.contains("exp in 29d"), "got {text:?}");
        assert!(
            !text.contains('%'),
            "reset count must not render as percent: {text:?}"
        );

        let multi = Quota {
            used: 2,
            ..single.clone()
        };
        let text = format_quota_compact(&multi, false);
        assert!(text.starts_with("RS [2 resets"), "got {text:?}");
    }

    #[test]
    fn reset_credits_render_last_before_custom() {
        let quotas = vec![
            quota(QuotaWindow::Custom, 0, 0, QuotaStatus::Unknown),
            quota(QuotaWindow::ResetCredits, 1, 0, QuotaStatus::Ok),
            quota(QuotaWindow::FiveHour, 23, 100, QuotaStatus::Ok),
        ];
        let rendered = render_quota_parts(&quotas, 0, false);
        let pos_5h = rendered.find("5h").expect("5h label present");
        let pos_rs = rendered.find("RS").expect("RS label present");
        assert!(pos_5h < pos_rs, "expected 5h before RS, got: {rendered}");
    }

    #[test]
    fn render_to_string_aligns_columns_across_providers() {
        let mut claude = make_awq("long-address@example.com", false, QuotaFetchState::Ready);
        claude.quotas = vec![
            quota(QuotaWindow::FiveHour, 30, 100, QuotaStatus::Ok),
            quota(QuotaWindow::SevenDay, 40, 100, QuotaStatus::Ok),
        ];

        let mut custom = make_awq("DeepSeek", false, QuotaFetchState::Ready);
        custom
            .account
            .extra
            .insert("manual_only".into(), true.into());

        let mut codex = make_awq("x@y.io", true, QuotaFetchState::Ready);
        codex.quotas = vec![
            quota(QuotaWindow::FiveHour, 1, 100, QuotaStatus::Ok),
            quota(QuotaWindow::SevenDay, 92, 100, QuotaStatus::Warn),
        ];

        let text = render_to_string(
            &[
                ProviderSnapshot {
                    provider: "claude".into(),
                    pool_semantics: QuotaPoolSemantics::Stacked,
                    accounts: vec![claude, custom],
                },
                ProviderSnapshot {
                    provider: "codex".into(),
                    pool_semantics: QuotaPoolSemantics::Stacked,
                    accounts: vec![codex],
                },
            ],
            &[],
            false,
        );

        let claude_row = text
            .lines()
            .find(|line| line.contains("long-address@example.com"))
            .unwrap();
        let custom_row = text.lines().find(|line| line.contains("DeepSeek")).unwrap();
        let codex_row = text.lines().find(|line| line.contains("x@y.io")).unwrap();

        let five_hour_col = claude_row.find("5h [").unwrap();
        assert_eq!(codex_row.find("5h ["), Some(five_hour_col), "{text}");
        assert_eq!(custom_row.find("custom"), Some(five_hour_col), "{text}");

        let seven_day_col = claude_row.find("7d [").unwrap();
        assert_eq!(codex_row.find("7d ["), Some(seven_day_col), "{text}");
    }

    #[test]
    fn render_active_row_has_cyan_star_in_color_mode() {
        let snap = ProviderSnapshot {
            provider: "claude".into(),
            pool_semantics: QuotaPoolSemantics::Stacked,
            accounts: vec![make_awq("a@x.com", true, QuotaFetchState::Loading)],
        };
        let text = render_to_string(&[snap], &[], true);
        assert!(text.contains("\x1b[1;36m*"), "{text:?}");
    }

    #[test]
    fn rendered_line_count_includes_soft_wrapped_rows_and_blank_lines() {
        let output = "\x1b[2m1234567890X\x1b[0m\n\n";
        assert_eq!(output.lines().count(), 2);
        assert_eq!(rendered_line_count(output, 10), 3);
    }

    #[test]
    fn rendered_line_count_handles_wide_characters() {
        assert_eq!(rendered_line_count("账号账号账号\n", 5), 3);
    }

    #[test]
    fn multi_pool_quotas_render_aligned_sub_rows_without_custom_dash() {
        let mut ag = make_awq("zxooxv@gmail.com", true, QuotaFetchState::Ready);
        ag.account.provider = "antigravity".into();
        ag.quotas = vec![
            Quota {
                note: Some("Gemini · Five Hour Limit Remaining".into()),
                ..quota(QuotaWindow::FiveHour, 30, 100, QuotaStatus::Ok)
            },
            Quota {
                note: Some("Gemini · Weekly Limit Remaining".into()),
                ..quota(QuotaWindow::SevenDay, 9, 100, QuotaStatus::Ok)
            },
            Quota {
                note: Some("Claude/GPT · Five Hour Limit Remaining".into()),
                ..quota(QuotaWindow::FiveHour, 0, 100, QuotaStatus::Ok)
            },
            Quota {
                note: Some("Claude/GPT · Weekly Limit Remaining".into()),
                ..quota(QuotaWindow::SevenDay, 0, 100, QuotaStatus::Ok)
            },
        ];
        let snap = ProviderSnapshot {
            provider: "antigravity".into(),
            pool_semantics: QuotaPoolSemantics::Stacked,
            accounts: vec![ag],
        };
        let text = render_to_string(&[snap], &[], false);
        let lines: Vec<&str> = text.trim_end().lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert_eq!(rendered_line_count(&text, 200), 4, "{text}");
        assert!(lines[1].contains("*  1 zxooxv@gmail.com"), "{text}");
        assert!(lines[1].contains("Gemini      5h [ 70% left"), "{text}");
        assert!(lines[1].contains("7d [ 91% left"), "{text}");
        assert!(lines[2].contains("Claude/GPT  5h [100% left"), "{text}");
        assert_eq!(
            lines[1].find("5h ["),
            lines[2].find("5h ["),
            "pool sub-rows must align 5h column: {text}"
        );
        assert!(
            !text.contains("-- ["),
            "must never emit mystery `--`: {text}"
        );
    }

    #[test]
    fn secret_label_renders_channel_name_never_the_key() {
        let mut api = make_awq("deepseek", true, QuotaFetchState::Ready);
        let key = "sk-dummy-key-0001";
        api.account.label = key.into();
        api.account.extra.insert("manual_only".into(), true.into());
        api.account.extra.insert(
            "api_config".into(),
            serde_json::json!({ "base_url": "https://api.deepseek.com/anthropic" }),
        );
        let snap = ProviderSnapshot {
            provider: "claude".into(),
            pool_semantics: QuotaPoolSemantics::Stacked,
            accounts: vec![api],
        };
        let text = render_to_string(&[snap], &[], false);
        assert!(text.contains("DeepSeek"), "{text}");
        assert!(text.contains("custom"), "{text}");
        assert!(!text.contains(key), "key leaked into rendered row: {text}");
    }
}
