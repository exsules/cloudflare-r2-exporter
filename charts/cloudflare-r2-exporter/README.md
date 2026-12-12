# cloudflare-r2-exporter chart

Create a Secret in the release namespace containing an `api-token` key with an Account Analytics Read token. Never put it in Helm values. From the repository root, with the two environment variables set:

```nu
kubectl create secret generic cloudflare-r2-exporter $"--from-file=api-token=($env.CLOUDFLARE_API_TOKEN_FILE)"
helm upgrade --install r2 ./charts/cloudflare-r2-exporter --set-string $"accountId=($env.CLOUDFLARE_ACCOUNT_ID)"
```

The image must be available to your cluster. After publication you can substitute `oci://ghcr.io/exsules/charts/cloudflare-r2-exporter --version 0.1.0` for the local path. Restart the Deployment after secret rotation. One replica and Recreate avoid duplicate collection. The chart creates no RBAC or service account. Keep the container listener at `0.0.0.0:10492`; `service.port` changes only the ClusterIP port.

See [values.yaml](values.yaml) for all defaults. Supply `existingSecret.name` and `.key`, `image.repository`, `.tag`, `.pullPolicy`, `imagePullSecrets`, `resources`, `securityContext`, `podSecurityContext`, `podAnnotations`, `podLabels`, `nodeSelector`, `affinity`, `tolerations`, `args` (string array) and `env` (Kubernetes EnvVar list) as needed. Example values:

```yaml
env:
  - name: R2_EXPORTER_COLLECT_DELAY
    value: "600"
args: ["--log-format=json"]
serviceMonitor:
  enabled: true
  labels: {release: monitoring}
prometheusRule:
  enabled: true
  labels: {release: monitoring}
  overrides:
    R2AnalyticsStale:
      for: 20m
      expr: 'time() - cloudflare_r2_window_end_timestamp_seconds{job="cloudflare-r2-exporter"} > 1800'
dashboard:
  enabled: true
```

The Operator CRDs are only required for their respective resources. Set labels to match your Prometheus selectors. Rule selectors assume the supplied ServiceMonitor (`job=cloudflare-r2-exporter`, `namespace` and `r2_exporter` release label); reproduce them when scraping manually. Keep the job matcher in overrides; the chart adds namespace and release. Adjust thresholds before paging. Dashboard provisioning requires an external sidecar watching `dashboard.labels` or manual import. Enable once per Grafana organization (stable dashboard UID).
