# Contributing

Keep the project focused on account-level R2 analytics. For metric changes, cite the Cloudflare field/aggregation and explain cardinality, resets, missing data and compatibility. Use synthetic fixtures, never customer data. Follow the [Code of Conduct](CODE_OF_CONDUCT.md) and [security policy](SECURITY.md).

Use stable Rust with rustfmt and Clippy, a C compiler and build tools for rustls, cargo-deny, Python 3 with PyYAML, Helm, promtool, actionlint and Docker or Podman. From the repository root:

```nu
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo deny --locked check
promtool check config examples/prometheus.yaml
python3 scripts/check-observability.py
python3 scripts/test-release.py
actionlint
docker build -t r2:test .
docker run --rm --read-only --network=none --cap-drop=ALL r2:test --version
```

Tests run against loopback mocks. Unset exporter environment variables first. For the opt-in live test use a separate read-only account token file (no production secrets in CI):

```nu
$env.R2_LIVE_ACCOUNT_ID = 'your-32-hex-account-id'
$env.R2_LIVE_TOKEN_FILE = '/secure/cloudflare.token'
cargo test --locked live_cloudflare -- --ignored --nocapture
```

This queries settings and one delayed window per dataset; empty results are valid and do not prove row compatibility. See [live checks](docs/releasing.md).

## Pull requests and merging

Keep PRs small and reviewable. CI checks the PR title and the first line of every commit against [Conventional Commits](https://www.conventionalcommits.org/), for example `fix(collector): reject incomplete responses` or `feat(metrics)!: rename snapshot age`. Use `!` for breaking changes. Clean up fixups and replace local JJ task descriptions before pushing.

- **Rebase and merge** when commits are independently useful. Each subject reaches `main` and informs `release-plz`.
- **Squash and merge** when the PR is one logical change. Keep the conventional PR title as the squash subject and make sure it describes the overall release impact.

Include tests and update metric, dashboard, alert and chart documentation together. Contributions are licensed under Apache-2.0.
