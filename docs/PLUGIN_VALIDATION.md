# Plugin validation · 16 December 2026

The local tests cover the encrypted vault, gateway and browser UI. Production OAuth consent, long-lived refresh and packaged desktop lifecycle still need a controlled account test. No registration, provider write or deployment was performed.

## Integration checks on 0.5.3

The integrated workspace passed 135 Rust tests and 11 JavaScript tests. Four Rust tests require external providers or benchmark fixtures and were skipped. Formatting, native and WebAssembly checks, and strict Clippy passed. The debug and release web builds passed the browser fixture for all 28 entries with mocked IPC and provider data. Restart and rotation tests use an isolated encrypted vault.

The offline dependency audit using the local advisory database reported seven vulnerabilities and 14 warnings with yanked checks disabled. Release remains blocked on dependency review and packaged desktop testing with controlled provider accounts. The live checks and benchmark results below are from the earlier preview.

## Findings

- The previous installation marker contained no credential. A lock, including the 15-minute idle lock, an MCP shutdown or process exit discarded sessions. Browser and token connections could start with a locked vault. A successful connection after lock could therefore appear connected. There is no historical trace proving this was the cause of the reported GitHub state.
- The credential timer imposed a one-day limit even when the provider returned no expiry or a longer one. GitHub device login discarded refresh tokens. A missing upstream MCP session (404) was handled like invalid credentials.
- Credentials, expiry, refresh state, identity and permission fingerprints now live in the age-encrypted vault outside request variables. Unlock starts fresh discovery. Lock clears live sessions and stops access. MCP off suspends agent access. Reauthentication replaces the record only after successful discovery and starts with permissions off. A missing transport session triggers rediscovery without replaying a tool call.
- GitHub and Grafana lead the catalog. The 21 hosted providers support public registration in their discovery documents. Slack has an independent token path. Gmail, Google Calendar, Google Drive and both Outlook plugins require preconfigured clients and are disabled. Existing records are retained.
- The first OpenCode pilot rejected a missing MCP resultType. The router now normalizes successful plugin results for the newer protocol. A second pilot hit the test server’s five-second idle timeout. Both issues were corrected before measurement. An unauthenticated warm server startup was discarded and rerun with private local authentication.

## Preview checks and remaining risks

- The native release build and release web bundle passed. 131 Rust workspace tests and 11 JavaScript tests passed. Other checks included strict Clippy (native and wasm), formatting and Playwright light/debug and dark/release catalog fixtures. Browser fixtures intercept IPC and network. Restart tests construct a new gateway and reopen an actual encrypted temporary vault. They do not launch a signed application.
- The live read-only GitHub CLI test discovered 158 tools including 89 restricted reads and read public branches. The live discovery test checked public metadata for all 21 hosted endpoints including Grafana. It does not prove consent, registration or access for a tenant. GitHub browser login requires a device-enabled public HITR_GITHUB_CLIENT_ID at build or launch. No ID was supplied for this build.
- Before release, exercise a registered GitHub browser flow, Grafana Cloud and Slack against controlled accounts, including actual lock, force quit, relaunch, provider revocation, refresh rotation and explicit disconnect. Check provider-specific refresh requirements. A process interruption between upstream rotation and local commit can require reauthentication. Old installations need one sign-in because markers contain no recoverable tokens.
- Cargo audit found 34 vulnerabilities initially and seven after dependency updates. Six remaining findings concern zip 4.6.1 in the updater’s Windows-only dependency. The native backup uses zip 9.9.0. One concerns the curve25519-dalek 4.1.3 AVX-512 backend through age. This Mac is Apple Silicon. Audit still fails and reports 17 warnings. Review these dependencies and the proc-macro-error2 future incompatibility before release. No advisories were suppressed.

## Earlier OpenCode benchmark against a local file

See the [release gateway and provider-view measurements](PLUGIN_PERFORMANCE.md) and the [earlier direct MCP comparison](PLUGIN_DIRECT_BENCHMARK.md). The numbers below compare with a JSON export.

OpenCode 2.4.4 ran subq/subq-savant-1.4 on the same Mac, in fresh conversations with identical prompts within each pair. Both temporary directories contained the same four synthetic dashboards. Only the enabled configuration added HITR through a private Unix socket. The ignored opencode_fixture test served the real Rust MCP broker and Grafana search adapter over loopback TLS with one enabled read tool. It returned all four rows. The baseline was a local JSON export, so this compares two ways of retrieving the same data. It excludes production Grafana latency, sign-in and desktop startup.

The two tasks were to return the UID for “Checkout errors” (cx98) and the sorted UIDs carrying both prod and store tags (ap72,ct62). Both requested only IDs with no spaces or markup. Order alternated between arms, using task order A B B A, repeated twice for directed runs. Each task ran first in each arm equally often. Cold runs started a standalone OpenCode server per invocation. Warm runs used one authenticated server per arm after one excluded warm-up per arm. HITR stayed up within each experiment. Provider and OS caches were not flushed. Local builds overlapped some measurements. Model sampling and network load were uncontrolled.

- **Directed**, 16 pairs. “Use hitr grafana_search_dashboards with no filters if available, otherwise use read on ./dashboards.json.” Every enabled run used HITR. The baseline often spent a call looking for the named tool. The enabled arm was faster in 10 of 16 pairs and used one tool call in each. The only strict failure was extra prose before the correct IDs in one cold baseline run. All answers contained the correct IDs.
- **Choice**, eight pairs. “Use either ./dashboards.json or a Grafana dashboard listing tool with no filters. They provide identical data. Choose one source.” Every enabled run used local files. This measures availability alone. There is no basis here for a general speed or quality claim.

Each cell shows **minimum / median / nearest-rank p90 / maximum**. Small samples make p90 equal to the maximum. Paired change is enabled minus baseline within each pair before calculating the distribution. Seconds cover CLI launch through process exit. Calls count OpenCode tool_use events including search attempts. Token counts sum all step_finish events. Total adds input, cache reads, output and reasoning as reported, and is not a billing estimate.

### Directed cold

| Metric | Without | With | Paired change |
|---|---|---|---|
| Seconds | 2.968 / 8.055 / 15.867 / 15.867 | 4.754 / 7.676 / 10.873 / 10.873 | -7.129 / -2.048 / 5.534 / 5.534 |
| Total tokens | 15867 / 18468 / 28245 / 28245 | 15959 / 16067 / 16353 / 16353 | -12047 / -2492 / 184 / 184 |
| Input | 653 / 9104.5 / 19078 / 19078 | 3827 / 7668 / 7802 / 7802 | -15251 / -1504 / 6946 / 6946 |
| Cache reads | 1024 / 9280 / 25600 / 25600 | 8064 / 8256 / 12160 / 12160 | -15872 / -704 / 7040 / 7040 |
| Output | 45 / 101.5 / 121 / 121 | 59 / 60.5 / 65 / 65 | -59 / -41 / 14 / 14 |
| Reasoning | 20 / 173.5 / 428 / 428 | 44 / 142.5 / 244 / 244 | -257 / -24.5 / 125 / 125 |
| Calls | 1 / 2 / 2 / 2 | 1 / 1 / 1 / 1 | -1 / -1 / 0 / 0 |

Exact matches (without / with) 7 / 8. HITR calls in the enabled arm 8. Faster enabled runs 5 of 8 pairs.

### Directed warm

| Metric | Without | With | Paired change |
|---|---|---|---|
| Seconds | 4.361 / 6.675 / 8.765 / 8.765 | 3.424 / 5.271 / 7.98 / 7.98 | -4.217 / -1.392 / 2.204 / 2.204 |
| Total tokens | 16068 / 18284.5 / 28123 / 28123 | 15954 / 16034.5 / 16204 / 16204 | -11925 / -2298 / 97 / 97 |
| Input | 292 / 2357 / 10428 / 10428 | 148 / 3301 / 7740 / 7740 | -10179 / 1501 / 7017 / 7017 |
| Cache reads | 8448 / 15616 / 25600 / 25600 | 8064 / 12608 / 15744 / 15744 | -9984 / -6528 / 7168 / 7168 |
| Output | 45 / 90.5 / 117 / 117 | 55 / 60.5 / 62 / 62 | -58 / -28.5 / 14 / 14 |
| Reasoning | 38 / 130 / 246 / 246 | 43 / 104 / 149 / 149 | -161 / -40 / 111 / 111 |
| Calls | 1 / 2 / 2 / 2 | 1 / 1 / 1 / 1 | -1 / -1 / 0 / 0 |

Exact matches (without / with) 8 / 8. HITR calls in the enabled arm 8. Faster enabled runs 5 of 8 pairs.

### Choice cold

| Metric | Without | With | Paired change |
|---|---|---|---|
| Seconds | 5.373 / 5.734 / 6.988 / 6.988 | 4.205 / 5.438 / 7.682 / 7.682 | -2.783 / -0.297 / 2.309 / 2.309 |
| Total tokens | 15908 / 16020.5 / 16087 / 16087 | 15976 / 20119.5 / 24303 / 24303 | -81 / 4122 / 8319 / 8319 |
| Input | 486 / 535.5 / 7696 / 7696 | 302 / 506.5 / 8043 / 8043 | -260 / 9 / 347 / 347 |
| Cache reads | 8064 / 15360 / 15360 / 15360 | 15360 / 15808 / 23680 / 23680 | 0 / 4096 / 8320 / 8320 |
| Output | 48 / 60 / 63 / 63 | 60 / 81.5 / 116 / 116 | 0 / 20 / 68 / 68 |
| Reasoning | 88 / 97.5 / 125 / 125 | 10 / 38 / 79 / 79 | -115 / -59.5 / -9 / -9 |
| Calls | 1 / 1 / 1 / 1 | 1 / 1.5 / 2 / 2 | 0 / 0.5 / 1 / 1 |

Exact matches (without / with) 4 / 4. HITR calls in the enabled arm 0. Faster enabled runs 2 of 4 pairs.

### Choice warm

| Metric | Without | With | Paired change |
|---|---|---|---|
| Seconds | 4.285 / 6.862 / 11.758 / 11.758 | 3.103 / 5.828 / 9.996 / 9.996 | -3.988 / -1.759 / 2.494 / 2.494 |
| Total tokens | 16148 / 24048.5 / 24340 / 24340 | 15878 / 16063 / 24384 / 24384 | -8233 / -4116 / 268 / 268 |
| Input | 566 / 4150.5 / 7865 / 7865 | 347 / 4240 / 7771 / 7771 | -7361 / 58 / 7111 / 7111 |
| Cache reads | 15360 / 16128 / 23424 / 23424 | 8064 / 11840 / 23424 / 23424 | -7808 / -4032 / 0 / 0 |
| Output | 65 / 96 / 130 / 130 | 45 / 61.5 / 118 / 118 | -70 / -30.5 / 30 / 30 |
| Reasoning | 38 / 124 / 140 / 140 | 65 / 75 / 121 / 121 | -65 / -26.5 / 28 / 28 |
| Calls | 1 / 2 / 3 / 3 | 1 / 1 / 2 / 2 | -2 / -0.5 / 0 / 0 |

Exact matches (without / with) 4 / 4. HITR calls in the enabled arm 0. Faster enabled runs 3 of 4 pairs.
