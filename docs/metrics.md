# Metric reference

All rows below use prefix `cloudflare_r2_`. `job` and `instance` come from Prometheus; the exporter never sets them. All families include HELP and TYPE when present. No data family is emitted until rows exist. A reported numeric zero is a value. Counters are process-local, not upstream lifetime totals.

## Bucket analytics

`bucket` is the exact Cloudflare analytics ID, including any jurisdiction prefix. An empty bucket denotes an operation without a bucket when Cloudflare returns an empty string. `storage_class` preserves the API string or `unavailable` if the dimension isn't advertised. Storage and operations negotiate this dimension independently. Bandwidth has no storage class.

| Suffix | Type | Labels | Meaning |
|---|---|---|---|
| `storage_bytes` | gauge | bucket, storage_class | Latest payload bytes, not including metadata |
| `metadata_bytes` | gauge | bucket, storage_class | Latest metadata bytes |
| `objects` | gauge | bucket, storage_class | Latest object count |
| `pending_multipart_uploads` | gauge | bucket, storage_class | Pending count, not upload ages |
| `storage_snapshot_timestamp_seconds` | gauge | bucket, storage_class | Unix seconds of the retained observation |
| `operations_total` | counter | bucket, operation, operation_class, status, status_code, storage_class | Sum of reported requests |
| `upload_bytes_total` | counter | bucket | Uploaded bytes in transfers ≥100 KiB |
| `download_bytes_total` | counter | bucket | Downloaded bytes in transfers ≥100 KiB |

`operation` uses the [documented classification](https://developers.cloudflare.com/r2/pricing/#class-a-operations); `operation_class` is `A`, `B`, `free` or `unknown`. Undocumented actions collapse to `operation="other"`. `status` is `success`, `userError`, `internalError` or `unknown`; `status_code` is the numeric response code. Outcome and HTTP status aren't interchangeable. No key, object name, URL, request ID or error text is used. At most 25,000 retained keys per dataset, with 5 storage, 1 operation or 2 bandwidth samples per key. A budget violation fails the entire window.

## Exporter

Except `build_info`, each has just `dataset` = `storage`, `operations` or `bandwidth`. Timestamps are absent until first success. A cycle includes settings and up to three windows. A later failure in a cycle can coexist with earlier committed windows.

| Suffix | Type | Meaning |
|---|---|---|
| `collection_success` | gauge | 1 after successful cycle, 0 initially or on failure |
| `last_success_timestamp_seconds` | gauge | Unix time when a window last committed |
| `window_end_timestamp_seconds` | gauge | Exclusive Unix end of last committed analytics window |
| `collection_duration_seconds` | gauge | Most recent cycle elapsed time including retries |
| `collected_windows_total` | counter | Successfully processed windows, including valid empties |
| `collection_failures_total` | counter | Failed cycles, including local deferrals |
| `skipped_windows_total` | counter | Intervals dropped beyond the catch-up or dataset retention limit |
| `api_requests_total` | counter | HTTP attempts, including settings, retries and split pages |
| `api_request_failures_total` | counter | Failed attempts, including invalid or partial responses |
| `rate_limits_total` | counter | Recognized rate-limit responses, not deferred calls |
| `build_info` | gauge | Constant 1 with `version` label |

On Linux, where `/proc` is available, the Prometheus process collector additionally supplies `process_cpu_seconds_total` (counter), `process_open_fds`, `process_max_fds`, `process_virtual_memory_bytes`, `process_resident_memory_bytes`, `process_start_time_seconds` and `process_threads` (gauges), without the R2 prefix.

## PromQL

Filter by job and instance in shared environments. Sum **after** rate to handle independent resets. Class A includes listing; use action names for reads/writes. For example:

```promql
sum by (bucket) (rate(cloudflare_r2_operations_total{operation="GetObject",status="success"}[10m]))
sum by (bucket) (rate(cloudflare_r2_operations_total{operation="PutObject",status="success"}[10m]))
sum by (bucket, status) (rate(cloudflare_r2_operations_total{status=~"userError|internalError"}[10m]))
sum by (operation_class) (increase(cloudflare_r2_operations_total[1h]))
time() - cloudflare_r2_window_end_timestamp_seconds
```

Lag normally includes delay plus up to one interval and scrape latency. It does not measure Cloudflare ingestion completeness. Check `collection_success`, `skipped_windows_total` and storage observation time before interpreting changes. See [collection semantics](architecture.md).
