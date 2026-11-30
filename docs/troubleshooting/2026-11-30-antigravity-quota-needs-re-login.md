# Antigravity quota says `needs re-login` while `agy` is signed in

Subswap maps an Antigravity quota HTTP 401/403 to `quota needs re-login`. This describes the quota request, which uses the locally stored access token; it does not prove the `agy` session signed out or the refresh token was revoked. For the active account, Subswap reads the matching live macOS Keychain entry before falling back to its stored copy and leaves token renewal to `agy`.

## Diagnosis and recovery

1. Compare the latest Antigravity HTTP statuses in Subswap's local request metrics with the `token refreshed` events under `~/.gemini/antigravity-cli/log/`. Do not print the Keychain payload or copy credentials into diagnostics.
2. Reopen `agy` and let it renew the existing session. Use `subswap status --refresh` once to check quotas without auto-swapping; it still honors the shared refresh interval and failure backoff. Re-importing the same Keychain credential cannot renew it. Only sign in again if `agy` itself asks for it. If quota still returns 401/403 after a confirmed native renewal and a fresh Subswap attempt, investigate rather than repeatedly signing in.
3. Confirm a new successful quota observation; an old cached percentage alone is insufficient. `corral quotas` reads the same snapshot.

## Verified case

On macOS with `agy` 1.5.20 and Subswap 1.17.2, quota queries returned 401 through the 09:54 minute. `agy` logged a successful renewal at 09:54:42; Subswap recorded HTTP 200 at 09:56 and showed both quota pools again. `corral quotas --json` returned all four windows for the same account. The timeline confirms recovery after native renewal; it does not establish why the previously used access token was rejected.
