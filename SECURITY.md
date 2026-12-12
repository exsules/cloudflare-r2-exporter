# Security policy

Report suspected vulnerabilities privately through [GitHub private vulnerability reporting](https://github.com/exsules/cloudflare-r2-exporter/security/advisories/new), not in issues or pull requests. If unavailable, request a private contact from a maintainer without disclosing details. Include affected versions, impact and sanitized reproduction steps. Security fixes target the latest release and main. Revoke any exposed token immediately.

Use a dedicated single-account Analytics Read token, preferably mounted from a file. The permission covers more account analytics than just R2; filters do not narrow it. No S3, storage, zone or Kubernetes API access is required. Restrict ingress to trusted scrapers: the unauthenticated HTTP endpoint reveals bucket names, traffic, resource usage and build information. Use network policies or an authenticating TLS proxy across trust boundaries. Permit outbound HTTPS to api.cloudflare.com and DNS; protect trusted roots and proxy settings. Keep the host clock synchronized.

Run as non-root with read-only files, protect mounted Secrets, rotate credentials and restart after rotation. Never put tokens in issue reports, Helm values, dashboard variables or command history. Verify releases as described in [the release guide](docs/releasing.md).
