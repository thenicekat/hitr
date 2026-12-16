# HITR plugin performance after provider views

> These measurements cover the plugin preview before integration with the 0.5.3 workspace tabs and the final response filter changes. The OpenCode study has not been repeated on the integrated build.

16 December 2026 · macOS on Apple Silicon · 24 scored OpenCode tasks · 720 matched local gateway measurements

**Recommendation. Offer provider views as an opt-in for GitHub and Grafana. Keep the combined bridge as the default.** In these eight matched cases, the provider view finished sooner and used fewer reported tokens than the original HITR layout every time. It also matched the direct setup’s eight correct answers in eight agent calls. Results against direct plugins varied with the start condition. The study does not establish a general speed or cost advantage.

## End-to-end results

Each comparison uses the same model and task across all three arms. The earlier seven-pair benchmark used a different broker build and warm-up protocol. Its results are kept separate.

| OpenCode measure | Direct | Original HITR combined | Updated HITR provider views |
| --- | ---: | ---: | ---: |
| Median elapsed | 12.17 s | 24.18 s | 8.37 s |
| Mean elapsed | 12.09 s | 22.63 s | 11.31 s |
| Slowest attempt, also nearest-rank p90 | 17.46 s | 41.46 s | 26.31 s |
| Median time from CLI start to first provider call | 9.32 s | 21.33 s | 6.41 s |
| Median reasoning tokens | 222.5 | 663.5 | 145.5 |
| Median reported tokens including cache reads | 14,099 | 16,272.5 | 13,865 |
| Total reported tokens including cache reads | 113,458 | 142,890 | 112,008 |
| OpenCode tool calls / provider reads | 8 / 8 | 11 / 8 | 8 / 8 |
| Correct with provider evidence | 8/8 | 8/8 | 8/8 |
| Correct in one agent call and one provider read | 8/8 | 5/8 | 8/8 |

**Paired comparisons.** Subtract each baseline from scoped HITR on the same task and start condition, then take the median. The difference between two separate medians can look much larger.

| Comparison | Completed sooner | Median elapsed change |
| --- | ---: | ---: |
| Versus original HITR | 8/8 | −5.38 s |
| Versus direct, overall | 5/8 | −0.76 s |
| Versus direct, cold | 1/4 | +2.20 s |
| Versus direct, warm | 4/4 | −4.45 s |
| Versus direct, live GitHub | 2/4 | +1.32 s |
| Versus direct, simulated Grafana | 3/4 | −1.57 s |

The median paired change in reported tokens was −2,344 versus original HITR and −9.5 versus direct. Scoped used slightly more tokens on every cold task and fewer on every warm task than direct. Cache reads accounted for 54,784 scoped, 50,560 direct and 74,624 original tokens. The difference from direct is too small and cache-dependent to support a savings claim.

## Where time went

- The strongest pattern was **before the provider read**. Relative to original HITR, scoped reached the provider earlier in all eight matches, with a median paired reduction of 6.69 s from CLI invocation. Time after the provider completed changed by a median +0.006 s. Phase medians do not add up to total medians.
- The original layout used two agent calls in three of four Grafana tasks. The scoped and direct arms needed one each. Every scored task made exactly one provider read. These extra executions were agent steps. There is no evidence of a duplicate provider request or an automatic gateway retry. The original HITR layout also took longer than scoped in all five cases where all three used one call. Extra steps explain only part of the difference.
- The longest original call took 41.46 s. GitHub first saw the request at 37.58 s and spent 2.68 s serving it. The slowest scoped call took 26.31 s versus direct at 17.46 s. In that pair, local setup added 0.67 s, the interval from CLI invocation to provider arrival added 7.74 s, and provider service added 1.77 s. Some time was recovered after the read.
- Median cold local setup was 0.36 s direct, 0.49 s original and 0.46 s scoped. The test broker reached socket readiness in a median 24 ms original and 32 ms scoped. These figures exclude CLI tool discovery that happens later.
- Provider layouts plausibly affect model selection and generated execution code. This test also changes the number of bridges and hides two saved-request tools. It cannot tell which change contributed how much. Network and model delays remain uncontrolled.

## Gateway in isolation

With 286 simulated provider tools, a 123-byte read took a median 0.244 ms direct, 0.243 ms original and 0.234 ms through the updated combined path. Differences this small may reflect client overhead and noise. A 58,281-byte read took 0.450 ms direct, 1.687 ms original and 1.107 ms updated. The combined path improved in 298 of 300 large-response comparisons across the five catalogs. The direct path remained faster on every large response. For the two read sizes, the largest measured median incremental cost for updated HITR at any catalog size was 0.71 ms.

Repeated catalog listing with 20 simulated providers took 3.43 ms direct and 0.37 ms through the updated combined bridge. The direct client issued 20 sequential HTTP requests. HITR answered from its already populated router. This is a discovery result for this harness. It cannot predict an agent's latency or token usage with 20 live providers.

## Verification and open questions

The optimized release backend passed 118 tests, with four manual or live cases excluded from that test command. Separate bridge checks exercised the benchmark fixture, combined and scoped dispatch, old desktop compatibility failure, invalid providers, blocked Gmail, cross-provider calls and saved-request exclusion. Formatting, strict backend Clippy, release build, diff checks and desktop/mobile report controls passed. The existing future compatibility warning for proc-macro-error2 remains. The dependency audit findings in PLUGIN_VALIDATION.md still require release review.

The initial direct attempt exposed a recording error when summing nested cache usage. The result was lost before a record was written, so its outcome and token count are unknown. It is excluded and the parser was corrected before restarting the full study. The 24 scored turns used 368,356 reported tokens. Total quota use including that first attempt is unknown. All 12 scored private run directories were removed and all 36 ports were unique. Response fingerprints agreed across all successful reads per task.

Before a production claim, repeat with an independent Grafana test grant, more varied prompts without namespace hints, more models, and a larger randomized sample. Trace MCP initialization and tool listing separately from model first-token latency and generated-code execution. Compare the updated combined router against a single filtered router and separate provider entries to isolate the effect of names and built-ins. Include full real catalogs, multi-step tasks, long-lived sessions and contention. Test grant revocation with multiple simultaneous clients on the packaged desktop. The optimized build has not replaced the running preview.

## What changed

The old bridge offered GitHub and Grafana under one server. An OpenCode function looked like `tools.hitr.github_list_tags`. It also offered two saved-request functions. In the earlier study, the two largest Grafana delays happened with very different traces. One had three execute calls and an `eval` reference error. The other used one call and still took 9.50 seconds longer. Both reached the provider once. The largest GitHub delay was a failed answer before any upstream read. Those traces suggest an agent-side issue but cannot identify a single cause.

1. **Provider views.** Use `hitr mcp --provider github` and `hitr mcp --provider grafana` with server names `github` and `grafana`. OpenCode sees the provider's familiar function names. Each view excludes unrelated and saved-request tools. The desktop builds each view on first use and invalidates it when that provider changes. A private handshake requires a matching desktop. A missing acknowledgement closes the bridge.
2. **Access control.** The router maps each short name back to its full original grant key. Lock, disconnect, tool revocation, cancellation, scope, argument validation and activity checks stay in place. No automatically repeated provider calls, caching of answers or relaxed credential checks were added. Views are a convenience for clients. Any local client can still use the combined bridge under the existing access rules.
3. **Response checks.** Previously each field triggered URL encoding for each secret. Plugin data were also converted back into JSON and parsed again during filtering. The new code prepares encoded patterns once per scan and reuses already parsed values. The serialized text, decoded keys, strings, nested JSON in tool content and encoded credential matches are still checked. The default combined path gets this change too.

The optional provider layout costs one local process and socket per provider. The desktop accepts eight simultaneous clients and up to four simultaneous requests. Use the combined layout for larger deployments. Existing configurations are unchanged.

## Protocol

### Gateway only

The experiment uses Cargo release test binaries built against the same lockfile, opt level 3, and the same isolated Rust fixture. A private test broker holds synthetic unlocked accounts, read-only grants, the real router, activity recording, credential filtering and HTTP client. A Python driver connects directly to each loopback HTTP server or goes through the HITR Unix socket to that same server. It checks every response. The local servers close HTTP connections after each response on both paths. Timings exclude CLI process startup, desktop UI, sign-in, network TLS, model inference and tool selection. Python HTTP client work and HITR transport work differ, so the difference is an incremental path cost in this harness.

Each simulated plugin exposes ten simple tools. A separate two-plugin case mirrors the observed 158 and 128 enabled plugin counts with synthetic names and schemas. No production schemas, dashboard contents or credentials enter this test. Requests alternate between the first two providers. Other providers add catalog entries, without traffic. Two initial observations per condition warm each route. Order rotates across paths within each matched repetition. There are 60 measured repetitions per call size and 24 for listing per catalog. Each discovery measurement reads all direct providers serially. Real clients may parallelize, cache or defer discovery. HITR has already fetched and built its catalogs. The list timings measure repeated client discovery only.

### OpenCode

Each matched block has three independent arms. Direct has two remote entries. Before uses the original combined release broker. Scoped uses the optimized broker with two local provider entries. The two broker arms use the same new release CLI with the corresponding flags. Each arm gets a fresh temporary home, XDG directories, workspace, password, server process and loopback ports. The first CLI turn includes startup of the broker where relevant and OpenCode. A second CLI turn uses a new conversation on the same server and tests the other provider. The warm label means reused client and tool discovery. It does not mean a repeated response or a long-lived provider cache.

All arms use OpenCode 2.4.4, SubQ Savant 1.4, the same prompt per task and the same provider definitions. The prompt explicitly gives both name conventions, asks for one execute call and requires an exact answer. The model sees three available provider operations. The original broker also lists the two built-ins. The read-only GitHub adapter connects to GitHub MCP before timing, restricts reads to the public thenicekat/hitr repository and requests one tag. Grafana uses the same local dashboard search fixture in all arms. There was no independent direct Grafana grant. The desktop vault stayed private. Exact success requires the correct string and a corresponding successful upstream response. Strict success also requires one OpenCode tool event and one upstream call.

Four planned blocks alternate cold GitHub and cold Grafana. Arm sequences are direct / before / scoped, scoped / before / direct, before / scoped / direct, direct / scoped / before. Each comparison of scoped against direct or before has both orders. There is only one active arm. Limits are 24 model tasks, a 400,000 reported-token threshold and an 11-minute study budget checked before turns, with a 45-second CLI timeout. A threshold can be exceeded by the last task. The harness checks CPU headroom between turns and stops on timeout or missing usage. Local competition caused delays before measurement. No normal client settings changed.

### Interpreting the numbers

The first-read interval starts at CLI invocation and ends at the first provider call. It includes agent startup, model reasoning, tool discovery, argument construction, scheduling and forwarding to the adapter. The post-read interval covers everything after the adapter completes a single request through CLI exit. Tool event time comes from OpenCode and can overlap provider time. Do not add the two. The residual after subtracting startup and tool time includes client work, inference and network delays. It cannot isolate model inference. Missing events remain missing. Token counts sum input, output, reasoning, cache reads and cache writes as reported by OpenCode across all steps. Cache reads are not equivalent to uncached input in cost.

This is a small sequential study with uncontrolled model sampling, load, response caching and network variation. The nearest-rank p90 is the maximum for eight tasks. The two observations per provider and start condition are insufficient for stable tail estimates. The larger catalogs were not sent to an LLM. The scoped end-to-end arm changes the namespace, built-ins and number of bridges together. A separate combined-after comparison at the gateway isolates native changes more closely. No claim about universal speed, billing, large-catalog agent behavior or live Grafana parity follows from these numbers.

### Live checks, excluded from comparisons

The running preview advertised 158 GitHub and 128 Grafana tools plus two saved-request tools. A single read-only search for a random nonexistent dashboard string completed through the existing preview in 0.769 s. A public GitHub tag lookup completed in 1.618 s. These probes used the already running build, before the optimization. They establish reachability only. No private dashboard results were sent to the benchmark model.

## Gateway distributions

Cells show median / nearest-rank p90 in milliseconds. Tool counts exclude the two saved-request built-ins.

### 123-byte result

| Plugins / tools | Direct | Combined before | Combined after | Scoped after | After − direct¹ | After − before¹ |
| --- | --- | --- | --- | --- | --- | --- |
| 2 / 20 | 0.292 / 0.439 | 0.277 / 0.389 | 0.261 / 0.367 | 0.260 / 0.361 | -0.022 / 0.021 | -0.017 / 0.017 |
| 2 / 286 | 0.244 / 0.351 | 0.243 / 0.437 | 0.234 / 0.381 | 0.227 / 0.349 | -0.010 / 0.030 | -0.015 / 0.010 |
| 5 / 50 | 0.275 / 0.424 | 0.266 / 0.477 | 0.260 / 0.413 | 0.253 / 0.388 | -0.011 / 0.053 | -0.013 / 0.018 |
| 10 / 100 | 0.294 / 0.430 | 0.302 / 0.517 | 0.270 / 0.404 | 0.266 / 0.383 | -0.014 / 0.029 | -0.032 / 0.014 |
| 20 / 200 | 0.257 / 0.383 | 0.256 / 0.436 | 0.238 / 0.379 | 0.243 / 0.363 | -0.013 / 0.022 | -0.015 / 0.008 |

### 58,281-byte result

| Plugins / tools | Direct | Combined before | Combined after | Scoped after | After − direct¹ | After − before¹ |
| --- | --- | --- | --- | --- | --- | --- |
| 2 / 20 | 0.451 / 0.711 | 1.692 / 2.380 | 1.126 / 1.543 | 1.100 / 1.627 | 0.691 / 0.950 | -0.600 / -0.512 |
| 2 / 286 | 0.450 / 0.661 | 1.687 / 2.351 | 1.107 / 1.629 | 1.102 / 1.588 | 0.671 / 1.040 | -0.597 / -0.490 |
| 5 / 50 | 0.452 / 0.655 | 1.706 / 2.550 | 1.120 / 1.568 | 1.124 / 1.578 | 0.689 / 1.042 | -0.566 / -0.469 |
| 10 / 100 | 0.429 / 0.613 | 1.582 / 2.100 | 1.072 / 1.429 | 1.067 / 1.445 | 0.646 / 0.850 | -0.531 / -0.462 |
| 20 / 200 | 0.455 / 0.646 | 1.716 / 2.372 | 1.160 / 1.601 | 1.106 / 1.525 | 0.707 / 0.953 | -0.589 / -0.484 |

### List every tool

| Plugins / tools | Direct | Combined before | Combined after | Scoped after | After − direct¹ | After − before¹ |
| --- | --- | --- | --- | --- | --- | --- |
| 2 / 20 | 0.486 / 0.604 | 0.074 / 0.106 | 0.074 / 0.099 | 0.079 / 0.092 | -0.405 / -0.350 | -0.002 / 0.007 |
| 2 / 286 | 0.946 / 1.474 | 0.543 / 0.914 | 0.517 / 0.774 | 0.461 / 0.741 | -0.430 / -0.326 | -0.024 / 0.017 |
| 5 / 50 | 1.478 / 2.276 | 0.174 / 0.315 | 0.177 / 0.304 | — | -1.302 / -1.057 | -0.009 / 0.034 |
| 10 / 100 | 2.008 / 3.153 | 0.225 / 0.415 | 0.224 / 0.407 | — | -1.797 / -1.474 | 0.004 / 0.027 |
| 20 / 200 | 3.428 / 5.495 | 0.381 / 0.560 | 0.366 / 0.576 | — | -3.075 / -2.773 | -0.009 / 0.031 |

¹ Deltas use the combined endpoint. Scoped call timings target only GitHub or Grafana with the other plugins loaded. Scoped list timings use two bridges. The desktop supports eight simultaneous clients, so we did not simulate a bridge per provider at larger sizes.

## OpenCode distributions

In the tables below, “before” means combined HITR and “scoped” means the updated provider views. “Pre” measures time to the first provider request. “Post” measures the interval from the end of that read to CLI exit. “Other” subtracts startup and OpenCode tool event durations from elapsed time.

### Individual attempts

| Block | Task | Start | Path | Seconds | First read ms | Tool ms | Provider ms | Tokens | Calls / reads | Exact |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | github | cold | direct | 17.462 | 13262 | 5540 | 1918 | 14495 | 1 / 1 | yes |
| 1 | grafana | warm | direct | 17.334 | 14557 | 2472 | 3 | 15122 | 1 / 1 | yes |
| 1 | github | cold | before | 27.474 | 21360 | 5844 | 2106 | 15767 | 1 / 1 | yes |
| 1 | grafana | warm | before | 11.016 | 9969 | 3549 | 0 | 21180 | 2 / 1 | yes |
| 1 | github | cold | scoped | 26.314 | 21005 | 6850 | 3688 | 14901 | 1 / 1 | yes |
| 1 | grafana | warm | scoped | 8.269 | 7246 | 2059 | 0 | 13879 | 1 / 1 | yes |
| 2 | grafana | cold | scoped | 7.72 | 4119 | 730 | 0 | 13517 | 1 / 1 | yes |
| 2 | github | warm | scoped | 10.364 | 7076 | 5442 | 2313 | 14007 | 1 / 1 | yes |
| 2 | grafana | cold | before | 11.945 | 10636 | 2206 | 0 | 21052 | 2 / 1 | yes |
| 2 | github | warm | before | 14.81 | 11312 | 4817 | 2013 | 14494 | 1 / 1 | yes |
| 2 | grafana | cold | direct | 8.476 | 6631 | 638 | 0 | 13500 | 1 / 1 | yes |
| 2 | github | warm | direct | 16.878 | 12956 | 2740 | 2531 | 14891 | 1 / 1 | yes |
| 3 | github | cold | before | 24.835 | 21307 | 5332 | 2030 | 15115 | 1 / 1 | yes |
| 3 | grafana | warm | before | 25.981 | 25404 | 8474 | 0 | 23003 | 2 / 1 | yes |
| 3 | github | cold | scoped | 18.515 | 14437 | 5037 | 2443 | 14537 | 1 / 1 | yes |
| 3 | grafana | warm | scoped | 3.762 | 3148 | 1234 | 0 | 13576 | 1 / 1 | yes |
| 3 | github | cold | direct | 15.113 | 11686 | 4950 | 1960 | 14223 | 1 / 1 | yes |
| 3 | grafana | warm | direct | 6.146 | 4056 | 912 | 0 | 13612 | 1 / 1 | yes |
| 4 | grafana | cold | direct | 6.044 | 5178 | 1027 | 0 | 13640 | 1 / 1 | yes |
| 4 | github | warm | direct | 9.229 | 6956 | 4629 | 1645 | 13975 | 1 / 1 | yes |
| 4 | grafana | cold | scoped | 7.045 | 5488 | 821 | 0 | 13740 | 1 / 1 | yes |
| 4 | github | warm | scoped | 8.465 | 5748 | 4293 | 1954 | 13851 | 1 / 1 | yes |
| 4 | grafana | cold | before | 23.525 | 22666 | 3858 | 0 | 15501 | 1 / 1 | yes |
| 4 | github | warm | before | 41.459 | 37584 | 8011 | 2682 | 16778 | 1 / 1 | yes |

### Matched attempts

Complete comparisons 8 of 8. Times in seconds unless labeled ms. Deltas are calculated within each block and start condition. Four values denote min / median / p90 / max.

| Measure | direct | before | scoped | Scoped − direct | Scoped − before |
| --- | --- | --- | --- | --- | --- |
| sec (n=8) | 6.044 / 12.171 / 17.462 / 17.462 | 11.016 / 24.180 / 41.459 / 41.459 | 3.762 / 8.367 / 26.314 / 26.314 | -9.064 / -0.760 / 8.853 / 8.853 | -32.994 / -5.383 / -1.160 / -1.160 |
| setup (n=8) | 0.000 / 0.169 / 0.452 / 0.452 | 0.000 / 0.176 / 0.751 / 0.751 | 0.000 / 0.176 / 1.044 / 1.044 | 0.000 / 0.003 / 0.667 / 0.667 | -0.187 / 0.000 / 0.573 / 0.573 |
| pre (n=8) | 4.056 / 9.321 / 14.557 / 14.557 | 9.969 / 21.334 / 37.584 / 37.584 | 3.148 / 6.412 / 21.005 / 21.005 | -7.311 / -1.058 / 7.743 / 7.743 | -31.836 / -6.693 / -0.355 / -0.355 |
| post (n=8) | 0.520 / 1.449 / 2.774 / 2.774 | 0.506 / 0.920 / 3.537 / 3.537 | 0.577 / 0.999 / 3.245 / 3.245 | -1.750 / -0.180 / 1.738 / 1.738 | -2.960 / 0.006 / 2.453 / 2.453 |
| tool_ms (n=8) | 638.0 / 2,606.0 / 5,540.0 / 5,540.0 | 2,206.0 / 5,074.5 / 8,474.0 / 8,474.0 | 730.0 / 3,176.0 / 6,850.0 / 6,850.0 | -413.0 / 89.5 / 2,702.0 / 2,702.0 | -7,240.0 / -1,483.0 / 1,006.0 / 1,006.0 |
| provider_ms (n=8) | 0.0 / 824.0 / 2,531.0 / 2,531.0 | 0.0 / 1,006.5 / 2,682.0 / 2,682.0 | 0.0 / 977.0 / 3,688.0 / 3,688.0 | -218.0 / 0.0 / 1,770.0 / 1,770.0 | -728.0 / 0.0 / 1,582.0 / 1,582.0 |
| other (n=8) | 4.601 / 8.605 / 14.862 / 14.862 | 7.467 / 18.130 / 33.448 / 33.448 | 2.528 / 6.041 / 18.420 / 18.420 | -9.216 / -0.647 / 6.876 / 6.876 | -29.276 / -5.454 / -1.256 / -1.256 |
| tokens (n=8) | 13,500.0 / 14,099.0 / 15,122.0 / 15,122.0 | 14,494.0 / 16,272.5 / 23,003.0 / 23,003.0 | 13,517.0 / 13,865.0 / 14,901.0 / 14,901.0 | -1,243.0 / -9.5 / 406.0 / 406.0 | -9,427.0 / -2,344.0 / -487.0 / -487.0 |
| input (n=8) | 6,221.0 / 7,193.0 / 10,045.0 / 10,045.0 | 3,668.0 / 7,518.5 / 11,942.0 / 11,942.0 | 3,697.0 / 7,367.5 / 7,975.0 / 7,975.0 | -3,939.0 / -38.5 / 1,107.0 / 1,107.0 | -5,049.0 / -185.0 / 3,779.0 / 3,779.0 |
| output (n=8) | 63.0 / 149.0 / 245.0 / 245.0 | 150.0 / 219.0 / 454.0 / 454.0 | 63.0 / 122.0 / 167.0 / 167.0 | -121.0 / 0.0 / 19.0 / 19.0 | -391.0 / -102.5 / 1.0 / 1.0 |
| reasoning (n=8) | 60.0 / 222.5 / 724.0 / 724.0 | 187.0 / 663.5 / 1,445.0 / 1,445.0 | 41.0 / 145.5 / 616.0 / 616.0 | -573.0 / 15.0 / 178.0 / 178.0 | -1,305.0 / -321.5 / -78.0 / -78.0 |
| cache (n=8) | 3,456.0 / 6,912.0 / 7,168.0 / 7,168.0 | 6,144.0 / 9,600.0 / 13,312.0 / 13,312.0 | 6,144.0 / 6,144.0 / 10,240.0 / 10,240.0 | -1,024.0 / 0.0 / 4,096.0 / 4,096.0 | -6,400.0 / -3,072.0 / 4,096.0 / 4,096.0 |
| cachewrite (n=8) | 0.0 / 0.0 / 0.0 / 0.0 | 0.0 / 0.0 / 0.0 / 0.0 | 0.0 / 0.0 / 0.0 / 0.0 | 0.0 / 0.0 / 0.0 / 0.0 | 0.0 / 0.0 / 0.0 / 0.0 |
| calls (n=8) | 1.0 / 1.0 / 1.0 / 1.0 | 1.0 / 1.0 / 2.0 / 2.0 | 1.0 / 1.0 / 1.0 / 1.0 | 0.0 / 0.0 / 0.0 / 0.0 | -1.0 / 0.0 / 0.0 / 0.0 |
| provider (n=8) | 1.0 / 1.0 / 1.0 / 1.0 | 1.0 / 1.0 / 1.0 / 1.0 | 1.0 / 1.0 / 1.0 / 1.0 | 0.0 / 0.0 / 0.0 / 0.0 | 0.0 / 0.0 / 0.0 / 0.0 |
| steps (n=8) | 2.0 / 2.0 / 2.0 / 2.0 | 2.0 / 2.0 / 3.0 / 3.0 | 2.0 / 2.0 / 2.0 / 2.0 | 0.0 / 0.0 / 0.0 / 0.0 | -1.0 / 0.0 / 0.0 / 0.0 |

### By task and start condition

| Subset | n | Direct s | Before s | Scoped s | Δ direct s | Δ before s | Wins vs direct | Wins vs before |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| all | 8 | 12.171 | 24.18 | 8.367 | -0.76 | -5.383 | 5 | 8 |
| github | 4 | 15.995 | 26.155 | 14.439 | 1.319 | -5.383 | 2 | 4 |
| grafana | 4 | 7.311 | 17.735 | 7.383 | -1.57 | -10.352 | 3 | 4 |
| warm | 4 | 13.054 | 20.395 | 8.367 | -4.449 | -13.333 | 4 | 4 |
| cold | 4 | 11.794 | 24.18 | 13.117 | 2.202 | -5.272 | 1 | 4 |
| exact | 8 | 12.171 | 24.18 | 8.367 | -0.76 | -5.383 | 5 | 8 |
| strict | 5 | 15.113 | 24.835 | 10.364 | 1.001 | -6.32 | 2 | 5 |

### Totals

| Arm | n | exact | strict | calls | provider | tokens | input | output | reasoning | cache | cachewrite |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| direct | 8 | 8 | 8 | 8 | 8 | 113458 | 59203 | 1116 | 2579 | 50560 | 0 |
| before | 8 | 8 | 5 | 11 | 8 | 142890 | 60848 | 1959 | 5459 | 74624 | 0 |
| scoped | 8 | 8 | 8 | 8 | 8 | 112008 | 54524 | 925 | 1775 | 54784 | 0 |
