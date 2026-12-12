# cloudflare-r2-exporter

A standalone Rust Prometheus exporter for **one Cloudflare R2 account**. Track bucket growth, operation rates, errors and bandwidth without S3 credentials, object access or a database.

Cloudflare returns historical windows, not lifetime counters. Re-querying the latest few minutes on every scrape can double-count traffic. This exporter advances independent delayed windows in the background. Prometheus reads cached results, even during API failures.

| Area | Metrics |
|---|---|
| Storage | Payload and metadata bytes, objects, pending multipart uploads, observation time by bucket and available storage class |
| Operations | Requests by action, available storage class, Cloudflare status, HTTP status code and documented A/B/free/unknown classification |
| Bandwidth | Reported upload and download bytes per bucket; transfers under 100 KiB excluded |
| Health | Collection success, lag, failures, skipped windows, request counts, throttling, build and Linux process metrics |

[Metric reference](docs/metrics.md) · [Collection guarantees](docs/architecture.md) · [Dashboard](charts/cloudflare-r2-exporter/files/cloudflare-r2.json) · [Cost assumptions](docs/costs.md) · [Troubleshooting](docs/troubleshooting.md)

## 1. Create a read-only token

1. Copy your 32-character **Account ID** from the Cloudflare dashboard. Open **Account API tokens → Create Token → Custom token → Get started**. See [Cloudflare's Analytics token guide](https://developers.cloudflare.com/analytics/graphql-api/getting-started/authentication/api-token-auth/).
2. Select **Account → Account Analytics → Read** only. Scope resources to the one account. No Account Settings, zone, DNS, firewall or R2 object permissions. This account-level grant is broader than R2; dedicate the token to monitoring. Do **not** create an S3 access key.
3. Save just the token in a protected file readable by the exporter. It is read once on startup. Never commit it.

## 2. Run locally

From the repository root with stable Rust, Cargo, a C compiler and build tools (examples use Nushell):

```nu
$env.CLOUDFLARE_ACCOUNT_ID = 'your-32-hex-account-id'
$env.CLOUDFLARE_API_TOKEN_FILE = '/secure/cloudflare.token'
cargo run --release --locked -- --listen-address 127.0.0.1:10492
```

In another terminal:

```nu
http get http://127.0.0.1:10492/readyz
http get http://127.0.0.1:10492/metrics
```

Check for `cloudflare_r2_collection_success` equal to `1` for all three datasets. Analytics discovers buckets from reported rows, not a bucket listing. Some may have no recent observations. Allow at least two observations before graphing rates.

**Standalone:** after publication, download the matching Linux or macOS archive and `SHA256SUMS` from [Releases](https://github.com/exsules/cloudflare-r2-exporter/releases). Check the digest, extract it, and run `./cloudflare-r2-exporter` with the same environment. See [verification](docs/releasing.md).

### Docker

[Compose](compose.yaml) builds from source and binds to loopback. With the two variables above, ensure the mounted file is readable by container UID/GID 65532 (use a dedicated group or ACL, not world-readable permissions):

```nu
docker compose up --build -d
```

After publication, to use the versioned GHCR image directly:

```nu
docker run --rm --read-only --cap-drop=ALL -p 127.0.0.1:10492:10492 -e CLOUDFLARE_ACCOUNT_ID -e CLOUDFLARE_API_TOKEN_FILE=/run/token -v $"($env.CLOUDFLARE_API_TOKEN_FILE):/run/token:ro" ghcr.io/exsules/cloudflare-r2-exporter:0.1.0
```

### Kubernetes / Helm

Use one replica per account. The chart uses an existing Secret, no Kubernetes API token, a read-only root filesystem and a ClusterIP Service. Ensure the image is available first; override `image.repository` and `image.tag` for local builds.

```nu
kubectl create secret generic cloudflare-r2-exporter $"--from-file=api-token=($env.CLOUDFLARE_API_TOKEN_FILE)"
helm upgrade --install r2 ./charts/cloudflare-r2-exporter --set-string $"accountId=($env.CLOUDFLARE_ACCOUNT_ID)"
```

After publication the chart is also available at `oci://ghcr.io/exsules/charts/cloudflare-r2-exporter`. See [chart configuration](charts/cloudflare-r2-exporter/README.md) for ServiceMonitor, PrometheusRule, dashboard ConfigMap and scheduling options. All three integrations are opt-in.

## 3. Scrape and visualize

Add [this scrape job](examples/prometheus.yaml) to Prometheus, adjusting the target for its network. A 30-second scrape interval is fine: it never changes the Cloudflare query rate. Load [example alerts](charts/cloudflare-r2-exporter/files/alerts.yaml) with `rule_files` or use the Operator integration. Match the job name and tune thresholds to your interval, delay and expected traffic.

In Grafana choose **Dashboards → New → Import**, upload [cloudflare-r2.json](charts/cloudflare-r2-exporter/files/cloudflare-r2.json), then select the Prometheus datasource, job and instance. Use a rate window several times the collection interval. Storage class filters storage and operations, not bandwidth. Cost scenarios intentionally ignore dashboard bucket/class selections. Check **Exporter health** first: flat counters can mean stale data. No data is not zero.

## Configuration

CLI takes precedence over the corresponding environment variable. Provide exactly one token source. Times are integer **seconds**.

| Flag | Environment | Default / range |
|---|---|---|
| `--account-id` | `CLOUDFLARE_ACCOUNT_ID` | Required, 32 hex characters |
| `--api-token-file` | `CLOUDFLARE_API_TOKEN_FILE` | Preferred, one line |
| `--api-token` | `CLOUDFLARE_API_TOKEN` | Alternative; avoid command-line secrets |
| `--listen-address` | `R2_EXPORTER_LISTEN_ADDRESS` | `0.0.0.0:10492` (IP:port) |
| `--collect-interval` | `R2_EXPORTER_COLLECT_INTERVAL` | 60 (60–3600) |
| `--collect-delay` | `R2_EXPORTER_COLLECT_DELAY` | 300 (0–86400) |
| `--request-timeout` | `R2_EXPORTER_REQUEST_TIMEOUT` | 15 (1–120 per attempt) |
| `--bucket-include` | `R2_EXPORTER_BUCKET_INCLUDE` | All; comma-separated exact IDs |
| `--bucket-exclude` | `R2_EXPORTER_BUCKET_EXCLUDE` | None; exclusions win |
| `--log-level` | `R2_EXPORTER_LOG_LEVEL` | `info`; trace/debug/info/warn/error |
| `--log-format` | `R2_EXPORTER_LOG_FORMAT` | `text` or `json` |

Use the jurisdiction-prefixed analytics ID in filters (`logs,eu_logs,fedramp_logs,us_logs`). The four names are distinct. Filters don't reduce API access. `10492` was unlisted in the [Prometheus port registry](https://github.com/prometheus/prometheus/wiki/Default-port-allocations) at review; it is not reserved.

| HTTP GET | Behavior |
|---|---|
| `/` | Links to metrics and documentation |
| `/metrics` | Prometheus text 0.0.4, including self-monitoring during startup/failure |
| `/healthz` | Liveness, independent of upstream |
| `/readyz` | 503 until one dataset commits (even an empty window), then 200 while serving the cache |

HTTP is unauthenticated. Restrict network access. Use `/healthz`, never analytics freshness, for restart decisions. SIGINT/SIGTERM drain HTTP and stop workers.

## Limits and accuracy

Cloudflare may sample and delay analytics; a successful window need not be complete. Only observed data is exported. Full pages split by time or fail visibly. Recovery is bounded by dataset retention and the last 12 intervals, with at most three committed per cycle. Counters start with one completed interval and reset on process restart or series expiry. No downtime backfill, durable deduplication or exactly-once billing ledger. Storage rechecks up to six hours of snapshots each cycle to pick up late observations. Missing class support is labeled `unavailable`, not Standard. The dashboard models **scenarios**, not invoices or calendar month-to-date costs.

See [architecture and research](docs/architecture.md), [contributing](CONTRIBUTING.md), [security](SECURITY.md), [release procedure](docs/releasing.md) and [Apache-2.0 license](LICENSE). Independent project, not affiliated with Cloudflare.
