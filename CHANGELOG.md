# Changelog

All notable changes to `matlr` are documented in this file.

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
`matlr` uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-08

### Added

- `solid`: extend `PbrAppearance` with `ior`, `transmission`, `clearcoat`, `clearcoat_roughness`, `anisotropy`, `Default`, and `dielectric_f0()`. Use `..PbrAppearance::default()` in struct literals; legacy 3-field JSON payloads deserialize with defaults.

## [0.2.0] - 2026-12-07

### Added

- `catalog`: add `matlr::catalog` with qualified IDs, unit conversions, applicability intervals, provenance, BCP 47 localization, SHA-256 digests, readiness profiles, and project snapshots. Enable the `json` feature to read or write pack and snapshot JSON files.
- `schema`: add JSON Schema Draft 2020-12 at `schemas/matlr-pack.v1.schema.json`. Validate custom packs against this schema before calling `CatalogPack::load_json_file`.
- `packs`: add CC0-1.0 packs at `packs/international/pack.json` and `packs/malaysia/pack.json`. Load both with `MaterialCatalog::load_packs`.
- `docs`: add pack authoring guide in `CONTRIBUTING.md`. Follow it when adding materials, packs, or translations.

### Changed

- `tribology`: serialize `TribologyMatrix` as an array of `TribologyEntry` instead of structured map keys. Re-serialize any saved `0.1` tribology JSON.
- `error`: add `MatrError::Catalog(CatalogError)` variant. Update exhaustive `MatrError` match arms.

## [0.1.0] - 2026-12-07

### Added

- `matlr`: initial pure-Rust engineering material, fluid, and surface-friction library (`20` solid presets across metals, 3D-printed plastics, rubbers, and building materials; `4` fluid presets; `12` dry/lubricated tribology pairs; positive-definite orthotropic validation and 3D stiffness rotation).

[Unreleased]: https://github.com/ml-rust/matlr/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/ml-rust/matlr/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/ml-rust/matlr/releases/tag/v0.1.0
