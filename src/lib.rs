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

pub mod additive;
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
pub use tribology::{TribologyKey, TribologyMatrix, TribologyPair};
