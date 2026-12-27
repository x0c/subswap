import {
	lazyStream,
	type Api,
	type AssistantMessage,
	type AssistantMessageEvent,
	type AssistantMessageEventStream,
	type Model,
	type Provider,
	type ProviderResponse,
	type SimpleStreamOptions,
	type StreamOptions,
	type TranscriptContext,
} from "@earendil-works/pi-ai";
import type { RequestSecret, SubswapAccount } from "./subswap.ts";
import { channelOf } from "./subswap.ts";

type RequestOptions = SimpleStreamOptions & Record<string, unknown>;
type StreamKind = "stream" | "streamSimple";

export interface PoolState {
	lastHealthyId?: string;
	cooldowns: Map<string, number>;
}

export interface FailoverNotice {
	provider: string;
	from: string;
	to: string;
	reason: string;
}

export interface PoolHooks {
	onFailover?: (notice: FailoverNotice) => void;
	onAccountFailure?: (account: SubswapAccount) => void;
	/**
	 * Non-native pools only: derive the per-attempt request model from the
	 * account and its live secret (custom channels may carry per-account
	 * endpoint/model). Native pools leave the request model untouched.
	 */
	resolveModel?: (account: SubswapAccount, secret: RequestSecret, model: Model<Api>) => Model<Api>;
}

interface Terminal {
	start?: AssistantMessageEvent & { type: "start" };
	event: AssistantMessageEvent & { type: "error" };
}

// 本轮级联中最近一次的失败：HTTP 拒绝与凭证 setup 失败互相覆盖，耗尽时只呈现最近者。
type LastFailure =
	| { kind: "http"; start?: Terminal["start"]; event: Terminal["event"] }
	| { kind: "setup"; error: Error };

const DEFAULT_COOLDOWN_MS = 5 * 60_000;
const AUTH_COOLDOWN_MS = 60_000;
const OVERLOAD_COOLDOWN_MS = 60_000;
const MAX_COOLDOWN_MS = 6 * 60 * 60_000;

export function newPoolState(): PoolState {
	return { cooldowns: new Map() };
}

/**
 * Whether a reported quota window has nothing left for the current clock.
 * The server marks a window `exhausted` when it is spent or rate-limited and
 * reports when it resets; a window whose reset already passed no longer blocks.
 */
export function isQuotaExhausted(account: SubswapAccount, now: number): boolean {
	return (account.quotas ?? []).some((quota) => {
		if (quota.resetAtMs !== undefined && quota.resetAtMs <= now) return false;
		if (quota.status === "exhausted") return true;
		return quota.used !== undefined && quota.limit !== undefined && quota.limit > 0 && quota.used >= quota.limit;
	});
}

/** Latest reset instant of the spent quota windows, i.e. when the account can serve again. */
function quotaResetAt(account: SubswapAccount, now: number): number | undefined {
	let until: number | undefined;
	for (const quota of account.quotas ?? []) {
		if (quota.resetAtMs === undefined || quota.resetAtMs <= now) continue;
		const spent = quota.status === "exhausted"
			|| (quota.used !== undefined && quota.limit !== undefined && quota.limit > 0 && quota.used >= quota.limit);
		if (!spent) continue;
		until = Math.max(until ?? 0, quota.resetAtMs);
	}
	return until;
}

export function classifyAccountFailure(message: string, status?: number): boolean {
	if (status === 401 || status === 402 || status === 429 || status === 529) return true;
	if (status === 403) {
		return /quota|credit|billing|balance|budget|funds|overdue|rate.?limit|usage[ _-]+limit|request[ _-]+blocked|unauthorized|forbidden|invalid.*(?:key|token)|authentication|go.?usage.?limit|free.?usage.?limit|budget.?limit/i.test(message);
	}
	// 2xx 只表示流已建立，额度拒绝仍可能来自流内；明确的其它 HTTP 错误不按文字误切。
	if (status !== undefined && (status < 200 || status >= 300)) return false;
	return /\b(?:401|402|429|529)\b|too[ _-]+many[ _-]+requests|overloaded(?:_error)?|(?:requests?|tokens?)[ _-]+per[ _-]+minute|\bthrottl(?:ed|ing)\b|\busage[ _-]+limit[ _-]+(?:has[ _-]+been[ _-]+)?(?:reached|exceeded)\b|hit[ _-]+(?:your|the)[ _-]+usage[ _-]+limit|(?:go|free)[ _]usage[ _]limit(?:error|[ _](?:has[ _]been[ _])?(?:reached|exceeded))|budget.?limit|budget policy.*reached|accountquotaexceeded|individual[ _-]+quota[ _-]+reached|quota[ _-]+(?:exceed|reached)|quota.?exceed|request[ _-]+blocked|creditlimitexceeded|insufficient.*(?:credit|quota|balance|funds)|account.?budget.?exceeded|invoice.*overdue|resource_exhausted|rate.?limit|invalid.*(?:api.?key|token)|authentication_error|unauthorized/i.test(message);
}

export function cooldownFor(message: string, status: number | undefined, headers: Record<string, string> | undefined, now: number): number {
	const base = status === 401 || status === 403
		? AUTH_COOLDOWN_MS
		: status === 529
			? OVERLOAD_COOLDOWN_MS
			: DEFAULT_COOLDOWN_MS;
	const retryAfter = headerValue(headers, "retry-after");
	if (retryAfter) {
		const seconds = Number(retryAfter);
		const retryAt = Number.isFinite(seconds) && seconds >= 0
			? now + Math.min(seconds * 1000, MAX_COOLDOWN_MS)
			: Date.parse(retryAfter);
		return Number.isFinite(retryAt) ? Math.max(now + base, Math.min(retryAt, now + MAX_COOLDOWN_MS)) : now + base;
	}
	const retryAfterMs = headerValue(headers, "retry-after-ms");
	if (retryAfterMs) {
		const ms = Number(retryAfterMs);
		if (Number.isFinite(ms) && ms >= 0) {
			return Math.max(now + base, now + Math.min(ms, MAX_COOLDOWN_MS));
		}
	}
	return now + base;
}

/**
 * Cooldown for one rejected attempt: the transport's `Retry-After` when the
 * response carried one, otherwise the conservative default, extended to the
 * reset instant of a spent quota window so an exhausted account is not retried
 * every few minutes for a window that reopens next week.
 */
function rejectionCooldown(
	account: SubswapAccount,
	message: string,
	response: Pick<ProviderResponse, "status" | "headers"> | undefined,
	now: number,
): number {
	const base = cooldownFor(message, response?.status, response?.headers, now);
	const reset = quotaResetAt(account, now);
	return reset === undefined ? base : Math.max(base, Math.min(reset, now + MAX_COOLDOWN_MS));
}

export function orderedAccounts(accounts: SubswapAccount[], state: PoolState, attempted: ReadonlySet<string>, now: number, channel?: string): SubswapAccount[] {
	const inChannel = channel === undefined
		? accounts
		: accounts.filter((account) => channelOf(account) === channel);
	// A spent subscription window cannot serve a request: routing one to it turns
	// a healthy account's transient throttle into a surfaced quota failure. Spent
	// accounts stay eligible only while the whole pool has nothing else to offer.
	const spent = new Set(inChannel.filter((account) => isQuotaExhausted(account, now)).map((account) => account.id));
	const eligible = spent.size === inChannel.length
		? inChannel
		: inChannel.filter((account) => !spent.has(account.id));
	const remaining = eligible.filter((account) => !attempted.has(account.id));
	const available = remaining.filter((account) => (state.cooldowns.get(account.id) ?? 0) <= now);
	const candidates = available.length > 0 ? available : remaining;
	return candidates.sort((a, b) => {
		const healthyA = Number(a.id === state.lastHealthyId);
		const healthyB = Number(b.id === state.lastHealthyId);
		if (healthyA !== healthyB) return healthyB - healthyA;
		if (a.active !== b.active) return Number(b.active) - Number(a.active);
		return (state.cooldowns.get(a.id) ?? 0) - (state.cooldowns.get(b.id) ?? 0);
	});
}

function callProvider(
	provider: Provider<Api>,
	kind: StreamKind,
	model: Model<Api>,
	context: TranscriptContext,
	options: RequestOptions,
): AssistantMessageEventStream {
	return kind === "streamSimple"
		? provider.streamSimple(model, context, options)
		: provider.stream(model, context, options);
}

function isAbort(event: AssistantMessageEvent & { type: "error" }, signal: AbortSignal): boolean {
	return event.reason === "aborted" || signal.aborted;
}

// ASCII 大小写不敏感的响应头查找：fetch Headers 本来就是小写，但不依赖调用方。
function headerValue(headers: Record<string, string> | undefined, name: string): string | undefined {
	if (!headers) return undefined;
	for (const key of Object.keys(headers)) {
		if (key.toLowerCase() === name) return headers[key];
	}
	return undefined;
}

// 失败响应到达不了 onResponse（客户端在返回前就抛错），所以由 fetch 自身记录状态与响应头。
function recordHeaders(headers: Headers | undefined): Record<string, string> {
	const record: Record<string, string> = {};
	headers?.forEach((value, key) => {
		record[key.toLowerCase()] = value;
	});
	return record;
}

// 只保留 message：setup 错误来自外部 resolveSecret，避免把非 message 字段带入 Pi 错误面。
function sanitizedSetupError(error: unknown): Error {
	return error instanceof Error ? new Error(error.message) : new Error(String(error));
}

// 合成原生形态的取消事件：调用方在 start 之前取消时，原生适配器同样直接以 error/aborted 结束。
function abortedEvent(model: Model<Api>): AssistantMessageEvent & { type: "error" } {
	const aborted: AssistantMessage = {
		role: "assistant",
		content: [],
		api: model.api,
		provider: model.provider,
		model: model.id,
		usage: {
			input: 0, output: 0, cacheRead: 0, cacheWrite: 0, totalTokens: 0,
			cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 },
		},
		stopReason: "aborted",
		timestamp: Date.now(),
	};
	return { type: "error", reason: "aborted", error: aborted };
}

function pooledStream(
	provider: Provider<Api>,
	accounts: SubswapAccount[],
	state: PoolState,
	resolveSecret: (account: SubswapAccount, signal: AbortSignal) => Promise<RequestSecret>,
	kind: StreamKind,
	model: Model<Api>,
	context: TranscriptContext,
	options: RequestOptions | undefined,
	hooks: PoolHooks,
): AssistantMessageEventStream {
	return lazyStream(model, async () => {
		const attempted = new Set<string>();
		// One pool serves exactly one channel; mixed channels are a wiring bug,
		// never a failover path. Fail closed before any credential is resolved.
		const poolChannel = accounts.length > 0
			? channelOf(accounts[0] as SubswapAccount)
			: undefined;
		if (poolChannel !== undefined) {
			const mixed = accounts.some((account) => channelOf(account) !== poolChannel);
			if (mixed) throw new Error(`Subswap provider ${provider.id} mixes channels; refusing to stream`);
		}
		const requestOptions = { ...(options ?? {}) } as RequestOptions;
		const signal = requestOptions.signal ?? new AbortController().signal;
		let lastFailure: LastFailure | undefined;
		// 本轮写入的冷却（id 与写入值）：取消时回滚，取消不留痕；被并发请求覆盖的值不动。
		const cooledThisRequest = new Map<string, number>();
		const setCooldown = (id: string, until: number): void => {
			state.cooldowns.set(id, until);
			cooledThisRequest.set(id, until);
		};
		const rollbackCooldowns = (): void => {
			for (const [id, until] of cooledThisRequest) {
				if (state.cooldowns.get(id) === until) state.cooldowns.delete(id);
			}
			cooledThisRequest.clear();
		};

		return (async function* (): AsyncGenerator<AssistantMessageEvent> {
			while (true) {
				// 调用方已取消：立即停，不再试其它账号，不调失败/切换 hook。
				if (signal.aborted) {
					rollbackCooldowns();
					yield abortedEvent(model);
					return;
				}
				const candidates = orderedAccounts(accounts, state, attempted, Date.now(), poolChannel);
				const account = candidates[0];
				if (!account) {
					if (lastFailure?.kind === "http") {
						if (lastFailure.start) yield lastFailure.start;
						yield lastFailure.event;
						return;
					}
					throw lastFailure?.kind === "setup"
						? lastFailure.error
						: new Error(`Subswap provider ${provider.id} has no usable accounts`);
				}
				attempted.add(account.id);
				let secret: RequestSecret;
				try {
					secret = await resolveSecret(account, signal);
				} catch (error) {
					// 解析凭证时被取消：按取消处理，不记冷却、不调 hook。
					if (signal.aborted) {
						rollbackCooldowns();
						yield abortedEvent(model);
						return;
					}
					lastFailure = { kind: "setup", error: sanitizedSetupError(error) };
					setCooldown(account.id, Date.now() + AUTH_COOLDOWN_MS);
					continue;
				}

				const attemptOptions = {
					...requestOptions,
					apiKey: secret.apiKey,
					maxRetries: 0,
				} as RequestOptions;
				// Custom channels may resolve a per-account endpoint/model; the
				// native branch keeps the request model untouched.
				const attemptModel = hooks.resolveModel?.(account, secret, model) ?? model;
				const onResponse = attemptOptions.onResponse;
				let response: Pick<ProviderResponse, "status" | "headers"> | undefined;
				attemptOptions.onResponse = async (nextResponse, responseModel) => {
					response = { status: nextResponse.status, headers: { ...nextResponse.headers } };
					await onResponse?.(nextResponse, responseModel);
				};
				// `onResponse` only fires for an accepted response; a rejected request
				// (the 429 that carries `Retry-After`) throws inside the API client first,
				// so the transport status and headers are recorded at fetch instead.
				const attemptFetch = requestOptions.fetch;
				attemptOptions.fetch = async (input: RequestInfo | URL, init?: RequestInit) => {
					const fetched = await (attemptFetch ?? globalThis.fetch)(input, init);
					response = { status: fetched.status, headers: recordHeaders(fetched.headers) };
					return fetched;
				};

				let start: Terminal["start"];
				let outputStarted = false;
				let rotate = false;
				let terminalSeen = false;
				const inner = callProvider(provider, kind, attemptModel, context, attemptOptions);
				for await (const event of inner) {
					if (event.type === "start") {
						start = event;
						continue;
					}
					if (event.type === "error") {
						terminalSeen = true;
						const errorText = event.error.errorMessage ?? "Provider request failed";
						if (!isAbort(event, signal) && !outputStarted && classifyAccountFailure(errorText, response?.status)) {
							setCooldown(account.id, rejectionCooldown(account, errorText, response, Date.now()));
							hooks.onAccountFailure?.(account);
							if (orderedAccounts(accounts, state, attempted, Date.now(), poolChannel).length > 0) {
								lastFailure = { ...(start ? { start } : {}), event, kind: "http" };
								const next = orderedAccounts(accounts, state, attempted, Date.now(), poolChannel)[0];
								if (next) {
									hooks.onFailover?.({
										provider: provider.id,
										from: account.displayLabel,
										to: next.displayLabel,
										reason: response?.status ? `HTTP ${response.status}` : errorText,
									});
								}
								rotate = true;
								break;
							}
						}
						if (!outputStarted && start) yield start;
						yield event;
						return;
					}
					if (event.type === "done") {
						terminalSeen = true;
						state.lastHealthyId = account.id;
						state.cooldowns.delete(account.id);
						if (!outputStarted && start) yield start;
						yield event;
						return;
					}
					if (!outputStarted) {
						outputStarted = true;
						if (start) yield start;
					}
					yield event;
				}
				if (rotate) continue;
				if (!terminalSeen) throw new Error(`Subswap provider ${provider.id} stream ended without a terminal event`);
			}
		})();
	});
}

export function poolProvider(
	base: Provider<Api>,
	poolId: string,
	displayName: string,
	accounts: SubswapAccount[],
	state: PoolState,
	resolveSecret: (account: SubswapAccount, signal: AbortSignal) => Promise<RequestSecret>,
	hooks: PoolHooks = {},
): Provider<Api> {
	const models = base.getModels().map((model) => ({
		...model,
		provider: poolId,
		name: `${model.name} (Subswap)`,
	}));
	const auth = {
		apiKey: {
			name: `${displayName} managed by Subswap`,
			async check() {
				return accounts.length > 0 ? { type: "oauth" as const, source: "subswap" } : undefined;
			},
			async resolve({ signal }: { signal: AbortSignal }) {
				const account = orderedAccounts(accounts, state, new Set(), Date.now())[0];
				if (!account) return undefined;
				const secret = await resolveSecret(account, signal);
				return { auth: { apiKey: secret.apiKey }, source: "subswap" };
			},
		},
	};
	return {
		...base,
		id: poolId,
		name: displayName,
		auth,
		getModels: () => models,
		getAllModels: () => models,
		stream(model, context, options) {
			return pooledStream(base, accounts, state, resolveSecret, "stream", model, context, options as RequestOptions, hooks);
		},
		streamSimple(model, context, options) {
			return pooledStream(base, accounts, state, resolveSecret, "streamSimple", model, context, options as RequestOptions, hooks);
		},
	};
}
