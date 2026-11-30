# Antigravity quota says `needs re-login` while `agy` is signed in

Subswap maps an Antigravity quota HTTP 401/403 to `quota needs re-login`. This describes the quota request, which uses the locally stored access token; it does not prove the `agy` session signed out or the refresh token was revoked. For the active account, Subswap reads the matching live macOS Keychain entry before falling back to its stored copy. It does not renew or reject an expired active access token before querying quota; it leaves renewal to `agy`.

## Diagnosis and recovery

1. Compare the latest Antigravity HTTP statuses in Subswap's local request metrics with the `token refreshed` events under `~/.gemini/antigravity-cli/log/`. Do not print the Keychain payload or copy credentials into diagnostics.
2. Use `agy`'s own `/usage` to view quota. The installed Subswap 1.17.2 default entry, `status --refresh`, and daemon still use the policy-held third-party OAuth quota path; do not run them until replaced. `subswap status` and `corral quotas` without `--refresh` read the existing cache only and can be stale.

## Verified case

On macOS with `agy` 1.5.20 and Subswap 1.17.2, `agy` refreshed the access token at 23:10 on November 29, expiring at 00:10:29. Subswap's quota requests succeeded at 23:57, then returned 401 from 00:30 to 09:54. At 09:54:40 on November 30, the reopened `agy` reported that the Keychain token expired at 00:10:29 (`expired=true`); at 09:54:42 it refreshed the token without signing in again. Subswap recorded HTTP 200 at 09:56 and showed both quota pools again. `corral quotas --json` returned all four windows for the same account. A stale access token and lack of active renewal explain this incident; cached failure backoff may delay the next attempt but is not the cause of the overnight 401s.

## Compliant recovery decision pending

The owner requires compliance with Google's terms. The existing direct OAuth quota calls and automatic rotation are policy-held: see the [provider policy boundary](../PROVIDER_KNOWLEDGE_BASE.md#antigravity--gemini). Wrapping or automatically launching `agy` to renew is not a confirmed compliant workaround. Separately, [Antigravity CLI issue 1514](https://github.com/google-antigravity/antigravity-cli/issues/1514) reports that `agy models` deleted an unexpired SSH token file while renewing a Keychain token on Linux.

The official [status-line feed](https://antigravity.google/docs/cli/statusline) supplies quota data to user-configured local commands while `agy` is running. [OpenUsage](https://github.com/janekbaraniewski/openusage/tree/de25592/internal/providers/antigravity) demonstrates local capture and display without accessing OAuth or calling a quota API. Its installer refuses to replace an existing status command; this machine already has a custom one. The owner also requires that `agy`'s `settings.json` remain user-managed. Google's forum has [not answered](https://discuss.ai.google.dev/t/is-it-permitted-for-a-third-party-desktop-utility-to-display-quota-data-from-the-antigravity-cli-statusline/178823) whether third-party local display of that feed is allowed. No reuse of source code or automatic configuration change has been made.

The feed cannot provide new quota while `agy` is closed. Replacing the old feature with passive, last-seen data therefore changes functionality and requires a product decision; automatic rotation is not available through this path. Corral must consume whichever compliant snapshot is selected.
