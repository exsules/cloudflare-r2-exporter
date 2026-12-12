# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/exsules/cloudflare-r2-exporter/releases/tag/v0.1.0) - 2026-12-12

### Added

- *(monitoring)* add Grafana dashboards, alerts and cost estimates
- *(exporter)* collect and serve Cloudflare R2 analytics

### Fixed

- *(release)* reserve versions before publishing artifacts
- *(collector)* skip expired windows during catch-up
- *(config)* accept US jurisdiction bucket identifiers
- *(collector)* recover late snapshots and honor request storage class

### Other

- validate PR titles and individual commit subjects
- use the .yaml extension for workflows and examples
- validate builds and gate releases with operator documentation
- package the exporter for standalone and Helm deployments
- Initial commit
