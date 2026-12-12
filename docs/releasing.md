# Release runbook

No push or pull request publishes a release. `version.yaml` runs **release-plz release-pr** on main in `git_only` mode. It uses Conventional Commits and `vX.Y.Z` tags to propose a Cargo version, lockfile and changelog without crates.io. The first release starts at the manifest version. We use a separate manually dispatched distribution workflow instead of automatic release-plz publication to put approval between verification and GHCR/GitHub writes. It packages the chart with both version and appVersion set from Cargo, irrespective of the development chart defaults.

## Repository setup

- Protect `main`, review workflow changes, require CI and use squash merges with Conventional Commit PR titles. Allow Actions to create pull requests; the version job requests contents and PR write. A PR made by `GITHUB_TOKEN` may not trigger ordinary PR workflows automatically: dispatch CI on its branch or close/reopen as a maintainer and verify required checks before merge.
- **Before dispatch**, create the `release` environment, restrict deployments to protected `main`, add required reviewers and prohibit self-approval where supported. The workflow checks the branch, repository, version format, Cargo version and absence of an existing tag. The environment is the human approval gate, not a substitute for branch protection.
- Allow Actions to write packages, releases and release tags and use OIDC for signing. Authorize the repository on existing GHCR packages. No PAT, signing key, crates.io token or Cloudflare secret is needed. Ensure GitHub-hosted Linux ARM and macOS runners are available. Enable private security reports and install Renovate.

## First release checklist

1. Review the initial version and changelog. Reconcile pricing, the [port registry](https://github.com/prometheus/prometheus/wiki/Default-port-allocations), upstream API guide and image pins. Request port allocation separately when public. Run [local checks and the opt-in live test](../CONTRIBUTING.md) against an approved account.
2. Confirm Account Analytics Read alone works for settings and all three datasets. Inspect available fields, numeric types, class spelling, real jurisdiction prefixes and `actionStatus`/`actionType` values. Include populated storage classes, known actions and transfers ≥100 KiB. Compare raw aggregates with the dashboard over matching UTC ranges. Measure real ingestion latency, tune delay and verify expired or idle series. No test creates objects.
3. Exercise the chart in staging with one replica and a mounted Secret. Verify probes, Operator selection and alerts, data source variables and actual Grafana rendering. Confirm restart and outage behavior. Add real screenshots only after sanitization.
4. Review and merge the version PR. Dispatch **Publish approved release** from main with the exact merged version, no `v`. Verify the SHA and checks, inspect all four native archive jobs, then approve `release`. Buildx pushes an amd64/arm64 index with SBOM and provenance; Cosign signs the index digest via GitHub OIDC. Helm pushes the OCI chart to `ghcr.io/exsules/charts/cloudflare-r2-exporter`. GitHub gets a `vX.Y.Z` tag, generated release notes, four archives, chart and `SHA256SUMS`.
5. Set **both** packages public in GHCR and verify anonymous pulls, signature, attestation presence and download hashes. The GHCR default can be private. Update published examples for the chosen version. Publication spans several services, not one transaction. If a job fails after a push, inspect existing digests and tags before recovery; do not overwrite a published version.

## Verification example (after approval)

In a clean download directory, substitute the published version. Download all assets for the checksum command, or compare the one archive's SHA-256 entry manually. Checksums detect corruption; the image signature independently authenticates the workflow, not the standalone archives.

```nu
gh release download v0.1.0 --repo exsules/cloudflare-r2-exporter
sha256sum --check SHA256SUMS
docker buildx imagetools inspect ghcr.io/exsules/cloudflare-r2-exporter:0.1.0
cosign verify --certificate-identity https://github.com/exsules/cloudflare-r2-exporter/.github/workflows/release.yaml@refs/heads/main --certificate-oidc-issuer https://token.actions.githubusercontent.com ghcr.io/exsules/cloudflare-r2-exporter:0.1.0
helm show chart oci://ghcr.io/exsules/charts/cloudflare-r2-exporter --version 0.1.0
```
