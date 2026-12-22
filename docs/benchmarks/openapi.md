# OpenAPI import benchmarks

22 December 2026 · [Hitr 9188d3b](https://github.com/thenicekat/hitr/commit/9188d3bfa85679da01d7e4da37c2356f225f9398) · Apple M3 Pro · 36 GiB RAM · macOS 27.0.1

The two tests answer different questions. **Import and save** measures how long it takes to create a collection on disk. **Conversion** measures how long it takes to build requests in memory. Both start before reading the OpenAPI file. Neither includes app startup, desktop rendering, IPC or sending HTTP requests.

Each number is the median of three runs. Each run used a fresh process and an empty output directory. The test shuffled the order within each round, ran one job at a time and left the filesystem cache alone. [Inspect all 72 measurements](openapi.csv).

## Import and save

Hitr’s [release-mode importer](../../backend/src/openapi.rs) checked for credentials, saved requests and an environment as YAML, and waited for one final macOS volume sync. Bruno used `openApiToBruno` from `@usebruno/converters` 0.26.0 followed by `writeCollection` from `@usebruno/io` 0.1.0.

| Operations and input | Hitr import | Bruno import | Hitr peak RSS | Bruno peak RSS | Hitr preview | Hitr reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 · JSON | 385 ms | 900 ms | 45 MiB | 300 MiB | 12 ms | 73 ms |
| 1,000 · YAML | 366 ms | 935 ms | 61 MiB | 301 MiB | 30 ms | 64 ms |
| 5,000 · JSON | 1,359 ms | 4,351 ms | 176 MiB | 492 MiB | 63 ms | 348 ms |
| 1,307 · GitHub JSON | 620 ms | 1,914 ms | 155 MiB | 450 MiB | 53 ms | 90 ms |

Preview and reload are separate from the [import times in the README](../../README.md#openapi-import-benchmarks). Peak RSS is the maximum resident memory of the whole process, measured by macOS `/usr/bin/time -l`. It includes runtime libraries and verification. Hitr also reloaded the collection in that process.

For 5,000 operations, Hitr wrote 3.68 MB of YAML, including typed MCP inputs. Bruno wrote 10.77 MB, including response examples. The timings reflect these differences in output.

## Conversion in memory

| Operations and input | Hitr | Bruno | Postman | Insomnia (legacy) |
| --- | ---: | ---: | ---: | ---: |
| 1,000 · JSON | 23 ms | 537 ms | 482 ms | 313 ms |
| 1,000 · YAML | 43 ms | 535 ms | 497 ms | 523 ms |
| 5,000 · JSON | 113 ms | 2,396 ms | 5,648 ms | 1,255 ms |
| 1,307 · GitHub JSON | 141 ms | 1,188 ms | 1,768 ms | 3,115 ms |

The Hitr benchmark collected requests in a vector in a temporary copy of the importer. It kept credential checks and skipped per-file filesystem operations, environment creation and the final sync. The Node.js runs used the default options of Bruno’s `openApiToBruno`, Postman’s `openapi-to-postmanv2` 6.4.6 (`convertV2`) and the deprecated `insomnia-importers` 3.6.0 (`convert`). Desktop persistence was outside the Postman and Insomnia tests.

## Inputs and verification

- **Generated store API.** Each path has a GET and a POST, an inherited path parameter, a query parameter and a shared header. Each tag groups 50 operations. POST bodies and success responses reference nested component schemas. The 1,000-operation JSON and YAML files describe the same API.
- **[GitHub REST API](https://github.com/github/rest-api-description/blob/60dbd8d9cee2f5525c96fd058bbbbbf0633108d1/descriptions/api.github.com/api.github.com.json).** The 14.69 MB OpenAPI 3.0.3 document contains 1,307 operations across 46 folders grouped by each operation’s first tag. Hitr imported it with the vault locked.
- **Coverage.** The test compared every HTTP method and path against the input, including duplicate counts, after normalizing base URL variables and path parameter syntax. For saved collections it checked Hitr’s reloaded requests and Bruno’s YAML files. All pairs matched.
- **Limitations.** Matching routes does not guarantee equivalent bodies or examples. On the GitHub input, Hitr generated 375 nonempty request bodies, Bruno 381, Postman 380 and legacy Insomnia 379. Postman logged four schema example warnings per run.

The tests used Rust 1.96.1 with an optimized arm64 build and Node.js 24.18.0. Disk load, the complexity of the schemas and how much example data an importer generates can all change the timings.
