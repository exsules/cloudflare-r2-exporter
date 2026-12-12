# Release runbook

No push or pull request publishes a release. `version.yaml` runs **release-plz release-pr** on main in `git_only` mode. It uses Conventional Commits and `vX.Y.Z` tags to propose a Cargo version, lockfile and changelog without crates.io. The first release starts at the manifest version. We use a separate manually dispatched distribution workflow instead of automatic release-plz publication to put approval between verification and GHCR/GitHub writes. It packages the chart with both version and appVersion set from Cargo, irrespective of the development chart defaults.

## Repository setup

- Protect `main`, review workflow changes and require CI. Enable **Rebase and merge** for independently useful commits and **Squash and merge** for single logical changes. Keep merge commits disabled. CI checks both PR titles and individual commit subjects because `release-plz` reads the commits that land on `main`. Allow Actions to create pull requests; the version job requests contents and PR write. A PR made by `GITHUB_TOKEN` may not trigger ordinary PR workflows automatically: dispatch CI on its branch or close/reopen as a maintainer and verify required checks before merge.
- **Before dispatch**, create the `release` environment, restrict deployments to protected `main`, add required reviewers and prohibit self-approval where supported. The workflow checks the branch, repository, version format, Cargo version and absence of an existing tag. The environment is the human approval gate, not a substitute for branch protection.
- Allow Actions to create release tags and releases and use OIDC for signing. Protect `v*` tags from updates and deletion and enable GitHub immutable releases. No PAT, signing key, crates.io token or Cloudflare secret is needed. Ensure GitHub-hosted Linux ARM and macOS runners are available. Enable private security reports and install Renovate.
- **Make this workflow the sole publisher** of both GHCR packages. Grant this repository read/write access, remove other writers and keep the `publish-release` concurrency group. GHCR tag checks and pushes are separate requests; an independent writer could otherwise race the check.

## First release checklist

1. Review the initial version and changelog. Reconcile pricing, the [port registry](https://github.com/prometheus/prometheus/wiki/Default-port-allocations), upstream API guide and image pins. Request port allocation separately when public. Run [local checks and the opt-in live test](../CONTRIBUTING.md) against an approved account.
2. Confirm Account Analytics Read alone works for settings and all three datasets. Inspect available fields, numeric types, class spelling, real jurisdiction prefixes and `actionStatus`/`actionType` values. Include populated storage classes, known actions and transfers ≥100 KiB. Compare raw aggregates with the dashboard over matching UTC ranges. Measure real ingestion latency, tune delay and verify expired or idle series. No test creates objects.
3. Exercise the chart in staging with one replica and a mounted Secret. Verify probes, Operator selection and alerts, data source variables and actual Grafana rendering. Confirm restart and outage behavior. Add real screenshots only after sanitization.
4. Review and merge the version PR. Dispatch **Publish approved release** from main with the exact merged version, no `v`. Verify the SHA and checks, inspect all four native archive jobs, then approve `release`. The publish job checks GitHub releases and both authenticated GHCR manifest lookups, failing on collisions or uncertain results. It then reserves `vX.Y.Z` at the approved SHA with a create-only Git ref request, even on a publish-only rerun.
5. Buildx pushes an amd64/arm64 index with SBOM and provenance; Cosign signs the index digest via GitHub OIDC. Helm pushes the OCI chart to `ghcr.io/exsules/charts/cloudflare-r2-exporter`. GitHub creates a release on the reserved tag with generated notes, four archives, chart and `SHA256SUMS`.
6. Set **both** packages public in GHCR and verify anonymous pulls, signature, attestation presence and download hashes. The GHCR default can be private. Update published examples for the chosen version.

## Failed publication

A reserved version is **permanently consumed**, even if the build, signing or upload failed. Inspect the remote tag, release and both registry tags before retrying. Retry the same version only if none exists. Otherwise leave all refs and artifacts intact and ship a new version through the normal approval process. Do not delete, move or overwrite a tag or replace an asset to unblock a rerun.

## Verification example (after approval)

In a clean download directory, substitute the published version. Download all assets for the checksum command, or compare the one archive's SHA-256 entry manually. Checksums detect corruption; the image signature independently authenticates the workflow, not the standalone archives.

```nu
gh release download v0.1.0 --repo exsules/cloudflare-r2-exporter
sha256sum --check SHA256SUMS
docker buildx imagetools inspect ghcr.io/exsules/cloudflare-r2-exporter:0.1.0
cosign verify --certificate-identity https://github.com/exsules/cloudflare-r2-exporter/.github/workflows/release.yaml@refs/heads/main --certificate-oidc-issuer https://token.actions.githubusercontent.com ghcr.io/exsules/cloudflare-r2-exporter:0.1.0
helm show chart oci://ghcr.io/exsules/charts/cloudflare-r2-exporter --version 0.1.0
```
