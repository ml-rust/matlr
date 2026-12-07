<div align="center">

# matr

<h3>Pure-Rust engineering material, fluid, and tribology database for CAD, FEA, CFD, and BIM.</h3>

<p>
  Zero <code>unsafe</code>, deterministic <code>BTreeMap</code> registry, Sylvester positive-definite orthotropic elasticity, 3D Bond stiffness rotation, and additive-manufacturing filament homogenization.
</p>

</div>

## What It Provides

- **20 built-in solid presets**: Metals (`al_6061_t6`, `steel_1045`, `ss_304`, `ti_6al_4v`, `brass_c360`, `copper_c110`), orthotropic 3D-printed filaments (`pla_fdm`, `petg_fdm`, `abs_fdm`, `pa12_sls`, `pa12_cf_fdm`, `tpu_95a`), hyperelastic elastomers (`silicone_60a`, `nbr_70a`), and AEC/BIM materials (`concrete_c30_37`, `steel_s355`, `timber_c24`, `clt_spruce`, `glazing_double_lowe`, `mineral_wool`).
- **4 fluid presets**: `water_20c`, `air_20c`, `oil_iso_vg46`, `glycol_50_50`.
- **12 symmetric tribology pairs**: Static, kinetic, and rolling friction plus restitution for rigid-body contact dynamics.
- **Leaf dependency footprint**: Depends only on `serde` and `thiserror` so `femr`, `cfdr`, `calibr`, and `aecr` share one `MaterialId` with zero cycles.

## License

Apache-2.0.
