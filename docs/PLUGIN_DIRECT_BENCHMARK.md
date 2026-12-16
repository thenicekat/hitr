# HITR compared with direct MCP in OpenCode

> These measurements cover the plugin preview before integration with the 0.5.3 workspace tabs and the final response filter changes. The OpenCode study has not been repeated on the integrated build.

See the [follow-up study](PLUGIN_PERFORMANCE.md) for the optimized bridge, matched release builds, and simulated catalog sizes.

16 December 2026 · Apple Silicon · 7 matched pairs · 14 measured tasks

HITR centralizes provider connections, tool permissions and vault locking. The test put both providers behind one OpenCode entry. It did not demonstrate lower latency or lower token usage. Management convenience and security outcomes were not quantified.

| Result | Direct | HITR |
|---|---:|---:|
| Median elapsed time | 8.37 s | 13.24 s |
| Median reported token sum including cache reads | 13,783 | 14,661 |
| Exact answers with provider evidence | 7/7 | 6/7 |
| Exact answers in one agent call and one provider call | 7/7 | 4/7 |
| Agent calls across measured tasks | 7 | 10 |
| Actual provider reads | 7 | 6 |

The median **within-pair** change was +1.88 seconds and +743 tokens. Even among the six pairs with matching successful results, the median differences were +1.39 seconds and +469.5 tokens. Differences between the separate medians are not the same statistic as the median of paired differences.

**Live GitHub.** HITR was faster in both warm comparisons and slower in both cold comparisons. The first cold HITR attempt returned FAILED without a provider call. There was no retained tool error for that attempt, so its cause is unresolved. The other three pairs returned the same result on both paths. Two warm runs cannot support a speed claim.

**Simulated Grafana.** Both paths returned the same UID in all three pairs. HITR was slower in all three. Two HITR trials used extra OpenCode execute calls. One recovered from an unknown eval identifier. Both made only one actual dashboard request. The gap includes agent behavior and does not estimate gateway overhead in isolation.

**Token accounting.** Total reported usage was 98,241 direct and 124,955 via HITR, of which 45,952 and 74,112 respectively were cache reads. Uncached input was 49,809 direct and 47,177 via HITR. HITR used more output and reasoning tokens. Quoting only one of these measures as cost savings would be misleading.

**Next test.** Investigate the failed and extra execute calls. Test shorter or more discoverable tool names with the same control group. Use authorized live Grafana access, an expanded task set and a release-mode gateway. Predefine a larger sample and report provider-specific results before making performance claims.

## Trial design

OpenCode 2.4.4 ran SubQ Savant 1.4 with the same provider settings and task text on both paths. Each arm had a new home directory, XDG locations, work directory, config, database, loopback ports, server process and conversation. One arm ran at a time. The caller used its existing SubQ access. The harness read the provider configuration in memory and never rewrote the normal OpenCode configuration.

| Path | Connections visible to OpenCode | Provider tools |
|---|---|---|
| Direct | Two remote HTTP MCP entries | GitHub list_tags and list_branches, Grafana search_dashboards |
| HITR | One local MCP entry through the Rust gateway over a private Unix socket | The same three provider tools, with HITR prefixes |

HITR also advertised its ordinary two built-in saved-request tools. No collection was loaded. This tests the native broker and plugins in an unlocked test process, without the desktop UI, vault decryption or an interactive sign-in. The direct arm has no HITR dependency. The common loopback adapter restricts GitHub access to the same read-only calls in both arms. It forwards calls to the live GitHub MCP server for the public thenicekat/hitr repository and records the response fingerprint. It does not replay a cached answer. The GitHub arm therefore measures a restricted subset rather than the entire vendor catalog. Grafana used an identical local simulation of a dashboard search on both paths. No live Grafana credential was available. Neither arm had an exported dashboard file in its workspace.

- **Cold** starts before launching OpenCode and, where applicable, HITR. Both common upstream adapters and the upstream GitHub session are provisioned beforehand. End time is CLI exit.
- **Warm** begins with a successful GitHub branch read on a fresh isolated server for each arm. Timing starts at the next CLI invocation in a new conversation on that server. The warm-up is listed in the CSV and excluded from the measured distributions. This warms the client and tool discovery, without measuring a long-running shared process.
- Each prompt asks for one read through the available namespace, using one execute call, with no other tools or commentary. GitHub asks for the first tag with perPage=1. Grafana asks for the UID of Checkout errors using the query Checkout. The command text is in repro/run.py. Results are checked against the corresponding observed response. Unsupported guesses and missing reads fail. The stricter score also requires one OpenCode call and one provider request.
- The schedule has four cold and three warm pairs. Two live GitHub pairs were cold and two warm. The three synthetic Grafana pairs were two cold and one warm. Direct ran first in three pairs and HITR first in four. A local build overlapped the first pair. The order was counterbalanced within repeated task and temperature cells, not randomized. Live latency, caching across model requests and model sampling were uncontrolled.
- Each cell below shows **minimum / median / nearest-rank p90 / maximum**. Here p90 equals the maximum. The change column subtracts direct from HITR inside each pair before summarizing. Counts come from OpenCode tool_use events and separate provider-side tools/call receipts. Tool discovery inside execute, retries or failed code can increase the first count without reaching a provider. Provider ms is the time spent in the adapter serving tool calls. A missing request contributes zero provider time.
- Reported token sum adds input, cache reads, cache writes, output and reasoning across step_finish events. Different cache rates make this an unsuitable proxy for price. No billing or statistical significance claim is supported. Repeating the same small tasks provides evidence for this configuration only.

## Failed attempts and limits

The initial two-read GitHub plus Grafana pilot finished directly in 40.96 seconds and timed out through HITR at 60 seconds. The pilot had no usable final HITR token count. To keep the workload bounded, the main comparison used single reads. A separate warm-up attempt using MCP list was abandoned after the direct arm failed to establish discovery. Its unpaired HITR result was excluded. The original first cold pair remains in the main sample. The abandoned run and pilots are outside the main distributions. There were no retries to replace failed measured answers.

The performance comparison applies to the restricted topology above. It does not establish production throughput, real Grafana behavior, large catalog effects, OAuth recovery, or an advantage over an optimized direct setup. The earlier JSON-export benchmark used a different baseline and must not be combined with these pairs.

## All attempts

Exact answers (direct vs HITR) 7/7 vs 6/7. Exact answers with one agent call and one provider call 7/7 vs 4/7. HITR finished sooner in 2 of 7 pairs.

| Metric | Direct | HITR | Change within pair |
|---|---|---|---|
| Elapsed s | 3.73 / 8.37 / 24.5 / 24.5 | 7.67 / 13.24 / 19.95 / 19.95 | -9.23 / 1.88 / 10.57 / 10.57 |
| CLI s | 3.42 / 8.08 / 24.5 / 24.5 | 7.67 / 12.89 / 19.64 / 19.64 | -9.23 / 1.84 / 10.74 / 10.74 |
| Token sum | 13,488 / 13,783 / 14,897 / 14,897 | 13,727 / 14,661 / 28,403 / 28,403 | -1,046 / 743 / 14,629 / 14,629 |
| Uncached input | 5,672 / 7,083 / 8,582 / 8,582 | 2,115 / 7,560 / 10,090 / 10,090 | -4,203 / -777 / 3,349 / 3,349 |
| Cache read | 4,992 / 6,912 / 8,448 / 8,448 | 3,456 / 6,912 / 21,760 / 21,760 | -3,456 / 1,152 / 15,872 / 15,872 |
| Cache write | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |
| Output | 63 / 142 / 163 / 163 | 118 / 185 / 276 / 276 | -32 / 42 / 213 / 213 |
| Reasoning | 0 / 107 / 634 / 634 | 62 / 224 / 990 / 990 | -565 / 126 / 883 / 883 |
| Agent calls | 1 / 1 / 1 / 1 | 1 / 1 / 3 / 3 | 0 / 0 / 2 / 2 |
| Provider calls | 1 / 1 / 1 / 1 | 0 / 1 / 1 / 1 | -1 / 0 / 0 / 0 |
| Provider ms | 0 / 1,646 / 1,984 / 1,984 | 0 / 1 / 1,768 / 1,768 | -1,658 / -2 / 122 / 122 |

## Matching successful reads

Exact answers (direct vs HITR) 6/6 vs 6/6. Exact answers with one agent call and one provider call 6/6 vs 4/6. HITR finished sooner in 2 of 6 pairs.

| Metric | Direct | HITR | Change within pair |
|---|---|---|---|
| Elapsed s | 3.73 / 7.75 / 24.5 / 24.5 | 7.67 / 11.74 / 17.47 / 17.47 | -9.23 / 1.39 / 9.5 / 9.5 |
| CLI s | 3.42 / 7.42 / 24.5 / 24.5 | 7.67 / 11.41 / 17.47 / 17.47 | -9.23 / 1.37 / 9.47 / 9.47 |
| Token sum | 13,488 / 13,778.5 / 14,897 / 14,897 | 13,727 / 14,446 / 28,403 / 28,403 | -1,046 / 469.5 / 14,629 / 14,629 |
| Uncached input | 5,672 / 7,249.5 / 8,582 / 8,582 | 2,115 / 7,350 / 10,090 / 10,090 | -4,203 / -1,157.5 / 3,349 / 3,349 |
| Cache read | 4,992 / 6,528 / 8,448 / 8,448 | 3,456 / 8,064 / 21,760 / 21,760 | -3,456 / 2,496 / 15,872 / 15,872 |
| Cache write | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |
| Output | 63 / 132.5 / 151 / 151 | 118 / 157.5 / 276 / 276 | -32 / 18.5 / 213 / 213 |
| Reasoning | 0 / 109 / 634 / 634 | 62 / 199 / 463 / 463 | -565 / 109.5 / 178 / 178 |
| Agent calls | 1 / 1 / 1 / 1 | 1 / 1 / 3 / 3 | 0 / 0 / 2 / 2 |
| Provider calls | 1 / 1 / 1 / 1 | 1 / 1 / 1 / 1 | 0 / 0 / 0 / 0 |
| Provider ms | 0 / 824.5 / 1,984 / 1,984 | 0 / 672 / 1,768 / 1,768 | -641 / -1 / 122 / 122 |

## GitHub

Exact answers (direct vs HITR) 4/4 vs 3/4. Exact answers with one agent call and one provider call 4/4 vs 3/4. HITR finished sooner in 2 of 4 pairs.

| Metric | Direct | HITR | Change within pair |
|---|---|---|---|
| Elapsed s | 8.37 / 13.3 / 24.5 / 24.5 | 7.99 / 13.86 / 19.95 / 19.95 | -9.23 / -2.57 / 10.57 / 10.57 |
| CLI s | 8.08 / 13.06 / 24.5 / 24.5 | 7.99 / 13.69 / 19.64 / 19.64 | -9.23 / -2.59 / 10.74 / 10.74 |
| Token sum | 13,783 / 14,322 / 14,897 / 14,897 | 13,727 / 14,320 / 15,737 / 15,737 | -1,046 / -20 / 1,866 / 1,866 |
| Uncached input | 5,672 / 6,694 / 7,416 / 7,416 | 3,691 / 8,290.5 / 10,090 / 10,090 | -3,725 / 2,131 / 3,349 / 3,349 |
| Cache read | 6,144 / 7,104 / 8,448 / 8,448 | 3,456 / 5,952 / 9,984 / 9,984 | -3,456 / -1,920 / 3,840 / 3,840 |
| Cache write | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |
| Output | 142 / 147 / 163 / 163 | 119 / 157.5 / 275 / 275 | -32 / 15 / 112 / 112 |
| Reasoning | 81 / 367 / 634 / 634 | 62 / 318.5 / 990 / 990 | -565 / -39 / 883 / 883 |
| Agent calls | 1 / 1 / 1 / 1 | 1 / 1 / 1 / 1 | 0 / 0 / 0 / 0 |
| Provider calls | 1 / 1 / 1 / 1 | 0 / 1 / 1 / 1 | -1 / 0 / 0 / 0 |
| Provider ms | 1,646 / 1,711 / 1,984 / 1,984 | 0 / 1,421 / 1,768 / 1,768 | -1,658 / -453 / 122 / 122 |

## Grafana fixture

Exact answers (direct vs HITR) 3/3 vs 3/3. Exact answers with one agent call and one provider call 3/3 vs 1/3. HITR finished sooner in 0 of 3 pairs.

| Metric | Direct | HITR | Change within pair |
|---|---|---|---|
| Elapsed s | 3.73 / 6.77 / 7.13 / 7.13 | 7.67 / 13.24 / 15.61 / 15.61 | 0.9 / 8.47 / 9.5 / 9.5 |
| CLI s | 3.42 / 6.75 / 6.77 / 6.77 | 7.67 / 12.89 / 15.31 / 15.31 | 0.9 / 8.56 / 9.47 / 9.47 |
| Token sum | 13,488 / 13,655 / 13,774 / 13,774 | 14,231 / 24,217 / 28,403 / 28,403 | 743 / 10,562 / 14,629 / 14,629 |
| Uncached input | 6,318 / 8,433 / 8,582 / 8,582 | 2,115 / 7,044 / 7,656 / 7,656 | -4,203 / -1,538 / -777 / -777 |
| Cache read | 4,992 / 4,992 / 7,168 / 7,168 | 6,144 / 20,864 / 21,760 / 21,760 | 1,152 / 14,592 / 15,872 / 15,872 |
| Cache write | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |
| Output | 63 / 63 / 123 / 123 | 118 / 232 / 276 / 276 | -5 / 169 / 213 / 213 |
| Reasoning | 0 / 46 / 137 / 137 | 155 / 224 / 263 / 263 | 126 / 155 / 178 / 178 |
| Agent calls | 1 / 1 / 1 / 1 | 1 / 2 / 3 / 3 | 0 / 1 / 2 / 2 |
| Provider calls | 1 / 1 / 1 / 1 | 1 / 1 / 1 / 1 | 0 / 0 / 0 / 0 |
| Provider ms | 0 / 0 / 3 / 3 | 0 / 0 / 1 / 1 | -2 / 0 / 0 / 0 |

## Cold

Exact answers (direct vs HITR) 4/4 vs 3/4. Exact answers with one agent call and one provider call 4/4 vs 2/4. HITR finished sooner in 0 of 4 pairs.

| Metric | Direct | HITR | Change within pair |
|---|---|---|---|
| Elapsed s | 3.73 / 7.75 / 9.38 / 9.38 | 10.25 / 14.42 / 19.95 / 19.95 | 1.88 / 8.99 / 10.57 / 10.57 |
| CLI s | 3.42 / 7.41 / 8.9 / 8.9 | 9.92 / 14.1 / 19.64 / 19.64 | 1.84 / 9.02 / 10.74 / 10.74 |
| Token sum | 13,488 / 13,778.5 / 13,871 / 13,871 | 13,979 / 14,984 / 28,403 / 28,403 | 196 / 1,304.5 / 14,629 / 14,629 |
| Uncached input | 6,305 / 7,924.5 / 8,582 / 8,582 | 3,691 / 7,302 / 7,656 / 7,656 | -3,725 / -1,157.5 / 1,255 / 1,255 |
| Cache read | 4,992 / 5,568 / 7,296 / 7,296 | 6,144 / 8,448 / 20,864 / 20,864 | -384 / 2,496 / 15,872 / 15,872 |
| Cache write | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |
| Output | 63 / 102.5 / 163 / 163 | 130 / 253.5 / 276 / 276 | -12 / 140.5 / 213 / 213 |
| Reasoning | 0 / 94 / 137 / 137 | 155 / 218.5 / 990 / 990 | 93 / 140.5 / 883 / 883 |
| Agent calls | 1 / 1 / 1 / 1 | 1 / 1 / 3 / 3 | 0 / 0 / 2 / 2 |
| Provider calls | 1 / 1 / 1 / 1 | 0 / 1 / 1 / 1 | -1 / 0 / 0 / 0 |
| Provider ms | 0 / 829 / 1,984 / 1,984 | 0 / 0 / 1,343 / 1,343 | -1,658 / -320.5 / 0 / 0 |

## Warm

Exact answers (direct vs HITR) 3/3 vs 3/3. Exact answers with one agent call and one provider call 3/3 vs 2/3. HITR finished sooner in 2 of 3 pairs.

| Metric | Direct | HITR | Change within pair |
|---|---|---|---|
| Elapsed s | 6.77 / 17.22 / 24.5 / 24.5 | 7.67 / 7.99 / 17.47 / 17.47 | -9.23 / -7.03 / 0.9 / 0.9 |
| CLI s | 6.77 / 17.22 / 24.5 / 24.5 | 7.67 / 7.99 / 17.47 / 17.47 | -9.23 / -7.03 / 0.9 / 0.9 |
| Token sum | 13,655 / 14,773 / 14,897 / 14,897 | 13,727 / 14,661 / 24,217 / 24,217 | -1,046 / -236 / 10,562 / 10,562 |
| Uncached input | 5,672 / 6,318 / 7,083 / 7,083 | 2,115 / 9,021 / 10,090 / 10,090 | -4,203 / 3,007 / 3,349 / 3,349 |
| Cache read | 6,912 / 7,168 / 8,448 / 8,448 | 3,456 / 4,992 / 21,760 / 21,760 | -3,456 / -3,456 / 14,592 / 14,592 |
| Cache write | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |
| Output | 123 / 143 / 151 / 151 | 118 / 119 / 185 / 185 | -32 / -5 / 42 / 42 |
| Reasoning | 46 / 627 / 634 / 634 | 62 / 224 / 463 / 463 | -565 / -171 / 178 / 178 |
| Agent calls | 1 / 1 / 1 / 1 | 1 / 1 / 2 / 2 | 0 / 0 / 1 / 1 |
| Provider calls | 1 / 1 / 1 / 1 | 1 / 1 / 1 / 1 | 0 / 0 / 0 / 0 |
| Provider ms | 3 / 1,646 / 1,764 / 1,764 | 1 / 1,499 / 1,768 / 1,768 | -265 / -2 / 122 / 122 |
