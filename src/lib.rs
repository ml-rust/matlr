//! Pure-Rust engineering material, fluid, and tribology library shared across
//! `femr`, `cfdr`, `calibr`, and `aecr`.
//!
//! Provides:
//! - Linear isotropic and orthotropic elasticity with Sylvester positive-definiteness
//!   checks, 6x6 Voigt compliance/stiffness matrices, and exact 3D Bond rotations.
//! - Plasticity (`J2VoceChaboche`, `Hill48`, `DruckerPrager`), hyperelasticity
//!   (`NeoHookean`, `MooneyRivlin`, `Ogden`), and failure criteria (`VonMises`,
//!   `TsaiWu`, `Hashin`, `FatigueSN`).
//! - Additive manufacturing (`PrintProcessSpec`) orthotropic homogenization.
//! - AEC/BIM properties, Kienzle machinability, PBR appearance, fluids, and
//!   symmetric contact tribology matrices.
//! - Deterministic `BTreeMap`-backed `MaterialRegistry` with built-in engineering presets.
//!
//! ## Physical Validation vs. Source Verification
//!
//! Built-in presets are generic engineering reference cards. They are not code-certified
//! standard tables. `MaterialRegistry::validate_all` checks positive density,
//! positive-definite stiffness matrices, and valid parameter bounds. Supply mill
//! certificates or ASTM, ISO, and EN tables for certified design work.
//!
//! # Examples
//!
//! ```
//! use matlr::{MaterialId, MaterialRegistry};
//!
//! let registry = MaterialRegistry::with_builtin_presets();
//! let aluminum = registry
//!     .solid_by_str("al_6061_t6")
//!     .ok_or("missing al_6061_t6 preset")?;
//! let brass_on_pla = registry.tribology(
//!     &MaterialId::new("brass_c360")?,
//!     &MaterialId::new("pla_fdm")?,
//!     false,
//! );
//! assert!(aluminum.density_kg_m3 > 0.0);
//! assert!(brass_on_pla.is_some());
//! Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod additive;
pub mod catalog;
pub mod elastic;
pub mod error;
pub mod fluid;
pub mod registry;
pub mod solid;
pub mod tribology;

pub use additive::{BuildDirection, PrintProcessSpec};
pub use elastic::{ElasticLaw, bond_stress_matrix};
pub use error::{MatrError, Result};
pub use fluid::FluidMaterial;
pub use registry::MaterialRegistry;
pub use solid::{
    AecProperties, FailureCriterion, HyperelasticLaw, MachinabilitySpec, MaterialCategory,
    MaterialId, OgdenTerm, PbrAppearance, PlasticLaw, SolidMaterial, ThermalProperties,
};
pub use tribology::{TribologyEntry, TribologyKey, TribologyMatrix, TribologyPair};
