# Troubleshooting

Start with `/healthz`, `/readyz` and `/metrics`. During initial failures the Service may have no ready endpoints; inspect pod logs and port-forward the pod instead. Never paste credentials or unredacted analytics in reports.

| Symptom | Check |
|---|---|
| Process exits at startup | Check 32 hex account characters, exactly one token source, readable single-line token file and free listen port. Kubernetes Secret key defaults to `api-token`. Docker mount must be readable by the non-root UID. |
| 401/403 or `Graphql` | Use an Analytics API token, not R2 keys; verify account scope, expiration and IP constraints. Restart after rotation. Cloudflare also returns errors inside HTTP 200. Bodies are deliberately not logged. |
| Disabled dataset, invalid settings or malformed rows | Inspect the account settings and schema as below. Check the returned numeric types, fields and `datetime_lt` availability. Never add write access to fix analytics. A changed class capability requires restart. |
| Rising lag with failures | Inspect API failure and rate-limit counters, DNS, egress, trust roots, clock and plan limits. A server Retry-After can pause all workers. Avoid repeated restarts that reset the budget and counters. |
| Window outside dataset retention | Reduce delay or interval. The whole latest interval must fit inside `notOlderThan`, including delay and alignment. Older pending intervals outside retention are skipped during recovery. |
| Full page or key budget error | Reduce interval if possible, or narrow local filters for key pressure. Filters cannot shrink upstream pages. A saturated one-second page or repeated split exhaustion requires a query partitioning change, not accepting partial data. Check skipped windows. |
| Healthy but no bucket metrics | Confirm account, filter spelling and jurisdiction. Discovery sees analytics, not inventory. Idle series expire. Compare storage snapshots over several hours. Snapshot times may lag far behind the collector watermark even on a healthy account. Transfers below 100 KiB don't appear. Try more ingestion delay for late activity. |
| Rate graph empty or spiky | Wait for multiple samples, widen the rate window, check restarts and catch-up. Scrape often enough to observe changes. A zero rate from an unchanged cache during failures is not proof of no traffic. |
| Dashboard or rules absent | Check datasource/job/instance, sidecar labels, namespace selection, Operator CRDs and release selectors. Adjust stale thresholds for interval plus delay. A persistent backlog doesn't prove an individual upload is stuck. |

In Cloudflare's authenticated GraphQL explorer, set `$account` to the account ID and inspect the [settings node](https://developers.cloudflare.com/analytics/graphql-api/features/discovery/settings/):

```graphql
query Limits($account: string!) {
  viewer {
    accounts(filter: {accountTag: $account}) {
      settings {
        r2StorageAdaptiveGroups { enabled availableFields maxPageSize maxDuration notOlderThan }
        r2OperationsAdaptiveGroups { enabled availableFields maxPageSize maxDuration notOlderThan }
        r2BandwidthUsageAdaptiveGroups { enabled availableFields maxPageSize maxDuration notOlderThan }
      }
    }
  }
}
```

Check [Cloudflare API errors](https://developers.cloudflare.com/analytics/graphql-api/errors/) and compare to the [queries](../src/api.rs). Report sanitized field names and types, not raw responses.
