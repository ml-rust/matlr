# Changelog

All notable changes to `matlr` are documented in this file.

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
`matlr` uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `catalog`: add `matlr::catalog` standards data model with `QualifiedId`, SI `UnitValue` conversions, interval-based `Applicability`, `EvidenceRecord` provenance, BCP 47 localization, SHA-256 pack digests, readiness profiles, and `ProjectSnapshot` pinning. Enable the `json` feature to read or write `CatalogPack` and `ProjectSnapshot` JSON files.
- `schema`: add JSON Schema Draft 2020-12 definition at `schemas/matlr-pack.v1.schema.json`. Check custom packs against this schema before calling `CatalogPack::load_json_file`.
- `packs`: add independent CC0-1.0 P0 packs in `packs/international-p0/pack.json` (27 records across `EN 10025-2`, `ASTM A36/A36M`, `EN 206`, `ASTM B209/B209M`, `ASTM B221`, and `ASTM A240/A240M`) and `packs/malaysia-p0/pack.json` (4 records across `MS 146:2014` and `MS EN 206:2016` with `ms-MY` localization and `MY` jurisdiction profile). Load both packs with `MaterialCatalog::load_packs`.
- `docs`: add pack authoring and contribution guide in `CONTRIBUTING.md`.

## [0.1.0] - 2026-12-07

### Added

- `matlr`: initial pure-Rust engineering material, fluid, and surface-friction library (`20` solid presets across metals, 3D-printed plastics, rubbers, and building materials; `4` fluid presets; `12` dry/lubricated tribology pairs; positive-definite orthotropic validation and 3D stiffness rotation).

[Unreleased]: https://github.com/ml-rust/matlr/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/ml-rust/matlr/releases/tag/v0.1.0
