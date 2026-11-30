# Antigravity quota says `needs re-login` while `agy` is signed in

Subswap maps an Antigravity quota HTTP 401/403 to `quota needs re-login`. This describes the quota request, which uses the locally stored access token; it does not prove the `agy` session signed out or the refresh token was revoked. For the active account, Subswap reads the matching live macOS Keychain entry before falling back to its stored copy. It does not renew or reject an expired active access token before querying quota; it leaves renewal to `agy`.

## Diagnosis and recovery

1. Compare the latest Antigravity HTTP statuses in Subswap's local request metrics with the `token refreshed` events under `~/.gemini/antigravity-cli/log/`. Do not print the Keychain payload or copy credentials into diagnostics.
2. Reopen `agy` and let it renew the existing session. Use `subswap status --refresh` once to check quotas without auto-swapping; it still honors the shared refresh interval and failure backoff. Re-importing the same Keychain credential cannot renew it. Only sign in again if `agy` itself asks for it. If quota still returns 401/403 after a confirmed native renewal and a fresh Subswap attempt, investigate rather than repeatedly signing in.
3. Confirm a new successful quota observation; an old cached percentage alone is insufficient. `corral quotas` reads the same snapshot.

## Verified case

On macOS with `agy` 1.5.20 and Subswap 1.17.2, `agy` refreshed the access token at 23:10 on November 29, expiring at 00:10:29. Subswap's quota requests succeeded at 23:57, then returned 401 from 00:30 to 09:54. At 09:54:40 on November 30, the reopened `agy` reported that the Keychain token expired at 00:10:29 (`expired=true`); at 09:54:42 it refreshed the token without signing in again. Subswap recorded HTTP 200 at 09:56 and showed both quota pools again. `corral quotas --json` returned all four windows for the same account. A stale access token and lack of active renewal explain this incident; cached failure backoff may delay the next attempt but is not the cause of the overnight 401s.

## Outstanding product issue

The active-account path should recover quota after native credential expiry without asking the user to sign in again. A future implementation must use the native client's coordination and preserve credential safety; it must also retain the shared request throttle. Do not unconditionally launch `agy models` as a fix: [Antigravity CLI issue 1514](https://github.com/google-antigravity/antigravity-cli/issues/1514) reports that this command deleted an unexpired SSH token file while renewing a Keychain token on Linux. Its applicability to other operating systems and versions has not been established.
