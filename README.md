<div align="center">

# matlr

<h3>Engineering materials, fluids, and friction data in pure Rust.</h3>

<p>
  One shared library of metals, 3D-printed plastics, rubbers, building materials, fluids, and surface friction for CAD, structural simulation, fluid simulation, and BIM apps.
</p>

<p>
  <a href="#what-you-can-look-up"><strong>Materials</strong></a>
  ·
  <a href="#standards-catalog-and-data-packs"><strong>Catalog Packs</strong></a>
  ·
  <a href="#quick-start"><strong>Quick Start</strong></a>
  ·
  <a href="#building-from-source"><strong>Build</strong></a>
  ·
  <a href="CONTRIBUTING.md"><strong>Contributing</strong></a>
</p>

<p>
  <a href="https://github.com/ml-rust/matlr/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/ml-rust/matlr/ci.yml?branch=main&label=CI" alt="CI status">
  </a>
  <a href="https://crates.io/crates/matlr">
    <img src="https://img.shields.io/crates/v/matlr.svg" alt="crates.io">
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/ml-rust/matlr" alt="License: Apache-2.0">
  </a>
  <a href="https://discord.gg/jBhFk9kHPg">
    <img src="https://img.shields.io/discord/1453357769720594543?label=Discord&logo=discord&logoColor=white&color=5865F2" alt="Join the Discord">
  </a>
</p>

</div>

`matlr` gives CAD, FEA, CFD, and BIM tools one reliable source of physical properties so mass, stress, friction, cutting speeds, and visual appearance never disagree.

- **Lightweight**: Depends only on `serde` and `thiserror`. Zero GPU or solver dependencies.
- **Safe & deterministic**: Enforces `unsafe_code = "forbid"`, zero-panic Clippy rules, and deterministic `BTreeMap` lookups.
- **Physically checked**: Rejects invalid material constants before they reach a solver.

## What You Can Look Up

| Group | Built-in Presets | What It Covers |
| --- | --- | --- |
| **Metals** | `al_6061_t6`, `steel_1045`, `ss_304`, `ti_6al_4v`, `brass_c360`, `copper_c110` | Stiffness, yield strength, density, heat transfer, cutting speeds, appearance |
| **3D-Printed Plastics** | `pla_fdm`, `petg_fdm`, `abs_fdm`, `pa12_sls`, `pa12_cf_fdm`, `tpu_95a` | Different strength along print layers vs across layers, infill adjustment |
| **Rubbers & Gaskets** | `silicone_60a`, `nbr_70a` | Large-stretch elasticity for O-rings, mounts, and seals |
| **Building Materials** | `concrete_c30_37`, `steel_s355`, `timber_c24`, `clt_spruce`, `glazing_double_lowe`, `mineral_wool` | Structural properties, window heat transfer, embodied carbon |
| **Fluids** | `water_20c`, `air_20c`, `oil_iso_vg46`, `glycol_50_50` | Density, viscosity, compressibility, vapor pressure, heat capacity |
| **Surface Friction** | 12 dry and lubricated pairs | Static, sliding, and rolling friction plus bounce for contact physics |

## Quick Start

```sh
cargo add matlr
```

```rust
use matlr::{MaterialId, MaterialRegistry};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let registry = MaterialRegistry::with_builtin_presets();
    let aluminum = registry
        .solid_by_str("al_6061_t6")
        .ok_or("missing al_6061_t6 preset")?;
    let brass_on_pla = registry.tribology(
        &MaterialId::new("brass_c360")?,
        &MaterialId::new("pla_fdm")?,
        false,
    );
    assert!(aluminum.density_kg_m3 > 0.0);
    assert!(brass_on_pla.is_some());
    Ok(())
}
```

## Physical Checks vs. Source Status

Built-in presets in `MaterialRegistry` are generic reference cards. Supply mill certificates or authorized standard tables for certified design.

- **Physical checks**: `validate()` and `validate_all()` check positive density, positive-definite stiffness matrices, and parameter bounds.
- **Standards catalog**: `matlr::catalog` tracks `EvidenceRecord` provenance, `Applicability` domains, `JurisdictionProfile` rules, and `ProjectSnapshot` pins.
- **Source responsibility**: Supply mill certificates or authorized ASTM, ISO, CEN, BSI, or Standards Malaysia tables for certified design work.

## Standards Catalog and Data Packs

Enable the optional `json` feature to read `CatalogPack` and `ProjectSnapshot` files conforming to [schemas/matlr-pack.v1.schema.json](schemas/matlr-pack.v1.schema.json).

```sh
cargo add matlr --features json
```

Two independent CC0-1.0 packs ship under `packs/` and load in any order via `MaterialCatalog::load_packs`:

| Pack | Namespace | Records | Coverage Summary |
| --- | --- | --- | --- |
| [international](packs/international/pack.json) | `org.mlrust.matlr.intl` | 27 | `EN 10025-2:2019`, `ASTM A36/A36M`, `BS EN 206-1`, `ASTM B209/B209M`, `ASTM B221`, `ASTM A240/A240M` |
| [malaysia](packs/malaysia/pack.json) | `org.mlrust.matlr.my` | 4 | `MS 146:2014` (`B500A`, `B500B`, `B500C`), `MS EN 206:2016` (`C30/37`), `MY` profile, `ms-MY` labels |

- **Solver-ready records**: `en10025_2_s355j2_plate` provides thickness-qualified yield bands (`<= 16 mm`, `(16, 40] mm`) plus isotropic elastic and mass constants. `astm_b221_6061_t6_extrusion` provides isotropic elastic and mass constants.
- **Partial public excerpt**: `concrete_class_c30_37` stays `Indexed` and stores distinct `CompressiveStrengthCylinder` (`30 MPa`) and `CompressiveStrengthCube` (`37 MPa`) observations.
- **Indexed records**: Entries without permitted public numerical tables stay `Indexed` with `RedistributionStatus::Restricted` evidence and `PropertyValue::Unknown`.
- **Adding packs**: Read [CONTRIBUTING.md](CONTRIBUTING.md) to add materials, localized terms, or jurisdiction profiles without modifying Rust source files.

## Building from Source

Requires Rust 1.95 or newer:

```sh
git clone https://github.com/ml-rust/matlr.git
cd matlr
cargo nextest run --all-features
cargo test --doc --all-features
```

## License

Code is licensed under Apache License 2.0. See [LICENSE](LICENSE).
Bundled catalog packs under `packs/` are dedicated under `CC0-1.0` unless individual source evidence specifies restrictions.
