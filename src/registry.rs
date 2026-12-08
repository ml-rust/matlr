//! Deterministic material, fluid, and tribology registry with built-in engineering presets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::additive::{BuildDirection, PrintProcessSpec};
use crate::elastic::ElasticLaw;
use crate::error::{MatrError, Result};
use crate::fluid::FluidMaterial;
use crate::solid::{
    AecProperties, FailureCriterion, HyperelasticLaw, MachinabilitySpec, MaterialCategory,
    MaterialId, PbrAppearance, PlasticLaw, SolidMaterial, ThermalProperties,
};
use crate::tribology::{TribologyMatrix, TribologyPair};

/// Deterministic registry storing solid materials, fluids, and contact tribology pairs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MaterialRegistry {
    solids: BTreeMap<MaterialId, SolidMaterial>,
    fluids: BTreeMap<MaterialId, FluidMaterial>,
    tribology: TribologyMatrix,
}

impl MaterialRegistry {
    /// Creates an empty material registry.
    pub fn new() -> Self {
        Self {
            solids: BTreeMap::new(),
            fluids: BTreeMap::new(),
            tribology: TribologyMatrix::new(),
        }
    }

    /// Creates a registry preloaded with standard metals, 3D-printed orthotropic filaments,
    /// elastomers, AEC/BIM materials, fluids, and tribology contact pairs.
    pub fn with_builtin_presets() -> Self {
        let mut reg = Self::new();
        reg.load_builtin_metals();
        reg.load_builtin_filaments();
        reg.load_builtin_elastomers();
        reg.load_builtin_aec();
        reg.load_builtin_fluids();
        reg.load_builtin_tribology();
        reg
    }

    /// Validates and registers a solid material. Rejects duplicate identifiers.
    pub fn register_solid(&mut self, material: SolidMaterial) -> Result<()> {
        material.validate()?;
        if self.solids.contains_key(&material.id) {
            return Err(MatrError::DuplicateId {
                id: material.id.as_str().to_owned(),
            });
        }
        let _ = self.solids.insert(material.id.clone(), material);
        Ok(())
    }

    /// Validates and registers a fluid material. Rejects duplicate identifiers.
    pub fn register_fluid(&mut self, fluid: FluidMaterial) -> Result<()> {
        fluid.validate()?;
        if self.fluids.contains_key(&fluid.id) {
            return Err(MatrError::DuplicateId {
                id: fluid.id.as_str().to_owned(),
            });
        }
        let _ = self.fluids.insert(fluid.id.clone(), fluid);
        Ok(())
    }

    /// Validates and inserts a symmetric tribology contact pair.
    pub fn register_tribology(
        &mut self,
        a: MaterialId,
        b: MaterialId,
        lubricated: bool,
        pair: TribologyPair,
    ) -> Result<()> {
        let _ = self.tribology.insert(a, b, lubricated, pair)?;
        Ok(())
    }

    /// Looks up a solid material by `MaterialId`.
    pub fn solid(&self, id: &MaterialId) -> Option<&SolidMaterial> {
        self.solids.get(id)
    }

    /// Looks up a solid material by raw slug string.
    pub fn solid_by_str(&self, id: &str) -> Option<&SolidMaterial> {
        let key = MaterialId::new(id).ok()?;
        self.solids.get(&key)
    }

    /// Looks up a fluid material by `MaterialId`.
    pub fn fluid(&self, id: &MaterialId) -> Option<&FluidMaterial> {
        self.fluids.get(id)
    }

    /// Looks up a fluid material by raw slug string.
    pub fn fluid_by_str(&self, id: &str) -> Option<&FluidMaterial> {
        let key = MaterialId::new(id).ok()?;
        self.fluids.get(&key)
    }

    /// Looks up a tribology contact pair symmetrically for `(a, b, lubricated)`.
    pub fn tribology(
        &self,
        a: &MaterialId,
        b: &MaterialId,
        lubricated: bool,
    ) -> Option<&TribologyPair> {
        self.tribology.get(a, b, lubricated)
    }

    /// Returns a reference to the solid materials map.
    pub fn solids(&self) -> &BTreeMap<MaterialId, SolidMaterial> {
        &self.solids
    }

    /// Returns a reference to the fluid materials map.
    pub fn fluids(&self) -> &BTreeMap<MaterialId, FluidMaterial> {
        &self.fluids
    }

    /// Returns a reference to the tribology matrix.
    pub fn tribology_matrix(&self) -> &TribologyMatrix {
        &self.tribology
    }

    /// Validates every solid material, fluid material, and tribology pair in the registry.
    pub fn validate_all(&self) -> Result<()> {
        for (id, solid) in &self.solids {
            id.validate()?;
            if &solid.id != id {
                return Err(MatrError::InvalidSpecification {
                    reason: format!("solid map key `{id}` mismatches material.id `{}`", solid.id),
                });
            }
            solid.validate()?;
        }
        for (id, fluid) in &self.fluids {
            id.validate()?;
            if &fluid.id != id {
                return Err(MatrError::InvalidSpecification {
                    reason: format!("fluid map key `{id}` mismatches fluid.id `{}`", fluid.id),
                });
            }
            fluid.validate()?;
        }
        self.tribology.validate_all()?;
        Ok(())
    }

    fn insert_solid_trusted(&mut self, solid: SolidMaterial) {
        let _ = self.solids.insert(solid.id.clone(), solid);
    }

    fn insert_fluid_trusted(&mut self, fluid: FluidMaterial) {
        let _ = self.fluids.insert(fluid.id.clone(), fluid);
    }

    fn load_builtin_metals(&mut self) {
        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("al_6061_t6"),
            name: "Aluminum 6061-T6".to_owned(),
            category: MaterialCategory::Metal,
            density_kg_m3: 2_700.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 68.9e9,
                nu: 0.33,
            },
            plastic: Some(PlasticLaw::J2VoceChaboche {
                yield_stress_pa: 276e6,
                saturation_stress_pa: 55e6,
                voce_rate: 16.0,
                linear_hardening_pa: 120e6,
                kinematic_c_pa: 1.5e9,
                kinematic_gamma: 25.0,
            }),
            hyperelastic: None,
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 276e6,
                ultimate_strength_pa: 310e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 167.0,
                specific_heat_j_kgk: 896.0,
                thermal_expansion_1_k: 23.6e-6,
                max_service_temp_k: 450.0,
            },
            print_spec: None,
            aec: Some(AecProperties {
                concrete_grade: None,
                timber_class: None,
                u_value_w_m2k: None,
                shgc: None,
                embodied_carbon_kg_co2e_per_kg: 6.67,
            }),
            machinability: Some(MachinabilitySpec {
                kc1_1_pa: 700e6,
                mc: 0.25,
                vc_m_min: 300.0,
            }),
            appearance: PbrAppearance {
                base_color_rgb: [0.80, 0.82, 0.85],
                metallic: 0.95,
                roughness: 0.28,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.35,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("steel_1045"),
            name: "AISI 1045 Medium Carbon Steel".to_owned(),
            category: MaterialCategory::Metal,
            density_kg_m3: 7_850.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 205e9,
                nu: 0.29,
            },
            plastic: Some(PlasticLaw::J2VoceChaboche {
                yield_stress_pa: 310e6,
                saturation_stress_pa: 260e6,
                voce_rate: 12.0,
                linear_hardening_pa: 450e6,
                kinematic_c_pa: 4.0e9,
                kinematic_gamma: 30.0,
            }),
            hyperelastic: None,
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 310e6,
                ultimate_strength_pa: 565e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 49.8,
                specific_heat_j_kgk: 486.0,
                thermal_expansion_1_k: 11.5e-6,
                max_service_temp_k: 700.0,
            },
            print_spec: None,
            aec: None,
            machinability: Some(MachinabilitySpec {
                kc1_1_pa: 1_950e6,
                mc: 0.26,
                vc_m_min: 140.0,
            }),
            appearance: PbrAppearance {
                base_color_rgb: [0.56, 0.58, 0.60],
                metallic: 0.92,
                roughness: 0.35,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.30,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("ss_304"),
            name: "AISI 304 Stainless Steel".to_owned(),
            category: MaterialCategory::Metal,
            density_kg_m3: 8_000.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 193e9,
                nu: 0.29,
            },
            plastic: Some(PlasticLaw::J2VoceChaboche {
                yield_stress_pa: 215e6,
                saturation_stress_pa: 300e6,
                voce_rate: 8.5,
                linear_hardening_pa: 600e6,
                kinematic_c_pa: 3.5e9,
                kinematic_gamma: 20.0,
            }),
            hyperelastic: None,
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 215e6,
                ultimate_strength_pa: 505e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 16.2,
                specific_heat_j_kgk: 500.0,
                thermal_expansion_1_k: 17.2e-6,
                max_service_temp_k: 1_073.0,
            },
            print_spec: None,
            aec: None,
            machinability: Some(MachinabilitySpec {
                kc1_1_pa: 2_150e6,
                mc: 0.21,
                vc_m_min: 95.0,
            }),
            appearance: PbrAppearance {
                base_color_rgb: [0.76, 0.77, 0.78],
                metallic: 0.96,
                roughness: 0.22,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.45,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("ti_6al_4v"),
            name: "Ti-6Al-4V Grade 5 Titanium".to_owned(),
            category: MaterialCategory::Metal,
            density_kg_m3: 4_430.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 113.8e9,
                nu: 0.342,
            },
            plastic: Some(PlasticLaw::J2VoceChaboche {
                yield_stress_pa: 880e6,
                saturation_stress_pa: 110e6,
                voce_rate: 14.0,
                linear_hardening_pa: 350e6,
                kinematic_c_pa: 2.5e9,
                kinematic_gamma: 25.0,
            }),
            hyperelastic: None,
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 880e6,
                ultimate_strength_pa: 950e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 6.7,
                specific_heat_j_kgk: 526.3,
                thermal_expansion_1_k: 8.6e-6,
                max_service_temp_k: 673.0,
            },
            print_spec: None,
            aec: None,
            machinability: Some(MachinabilitySpec {
                kc1_1_pa: 1_550e6,
                mc: 0.23,
                vc_m_min: 55.0,
            }),
            appearance: PbrAppearance {
                base_color_rgb: [0.64, 0.62, 0.59],
                metallic: 0.90,
                roughness: 0.32,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.35,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("brass_c360"),
            name: "C36000 Free-Machining Brass".to_owned(),
            category: MaterialCategory::Metal,
            density_kg_m3: 8_500.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 97e9,
                nu: 0.31,
            },
            plastic: Some(PlasticLaw::J2VoceChaboche {
                yield_stress_pa: 310e6,
                saturation_stress_pa: 95e6,
                voce_rate: 15.0,
                linear_hardening_pa: 200e6,
                kinematic_c_pa: 1.8e9,
                kinematic_gamma: 22.0,
            }),
            hyperelastic: None,
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 310e6,
                ultimate_strength_pa: 400e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 115.0,
                specific_heat_j_kgk: 380.0,
                thermal_expansion_1_k: 20.5e-6,
                max_service_temp_k: 473.0,
            },
            print_spec: None,
            aec: None,
            machinability: Some(MachinabilitySpec {
                kc1_1_pa: 780e6,
                mc: 0.18,
                vc_m_min: 240.0,
            }),
            appearance: PbrAppearance {
                base_color_rgb: [0.85, 0.72, 0.34],
                metallic: 0.95,
                roughness: 0.24,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.40,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("copper_c110"),
            name: "C11000 Electrolytic Tough Pitch Copper".to_owned(),
            category: MaterialCategory::Metal,
            density_kg_m3: 8_940.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 117e9,
                nu: 0.34,
            },
            plastic: Some(PlasticLaw::J2VoceChaboche {
                yield_stress_pa: 69e6,
                saturation_stress_pa: 160e6,
                voce_rate: 10.0,
                linear_hardening_pa: 250e6,
                kinematic_c_pa: 1.4e9,
                kinematic_gamma: 18.0,
            }),
            hyperelastic: None,
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 69e6,
                ultimate_strength_pa: 220e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 391.0,
                specific_heat_j_kgk: 385.0,
                thermal_expansion_1_k: 16.5e-6,
                max_service_temp_k: 473.0,
            },
            print_spec: None,
            aec: None,
            machinability: Some(MachinabilitySpec {
                kc1_1_pa: 1_100e6,
                mc: 0.22,
                vc_m_min: 180.0,
            }),
            appearance: PbrAppearance {
                base_color_rgb: [0.92, 0.56, 0.41],
                metallic: 0.97,
                roughness: 0.20,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.35,
            },
        });
    }

    fn load_builtin_filaments(&mut self) {
        let pla_spec = PrintProcessSpec {
            e_xy_pa: 3.5e9,
            e_z_pa: 2.6e9,
            nu_xy: 0.35,
            nu_xz: 0.32,
            g_xy_pa: 1.30e9,
            g_xz_pa: 0.95e9,
            tensile_strength_xy_pa: 55e6,
            tensile_strength_z_pa: 32e6,
            infill_density: 1.0,
            build_direction: BuildDirection::Z,
            layer_height_mm: 0.2,
            nozzle_temp_c: 210.0,
        };
        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("pla_fdm"),
            name: "PLA (FDM Printed)".to_owned(),
            category: MaterialCategory::PolymerAdditive,
            density_kg_m3: 1_240.0,
            elastic: ElasticLaw::Orthotropic {
                ex_pa: pla_spec.e_xy_pa,
                ey_pa: pla_spec.e_xy_pa,
                ez_pa: pla_spec.e_z_pa,
                nu_xy: pla_spec.nu_xy,
                nu_yz: pla_spec.nu_xz,
                nu_xz: pla_spec.nu_xz,
                g_xy_pa: pla_spec.g_xy_pa,
                g_yz_pa: pla_spec.g_xz_pa,
                g_xz_pa: pla_spec.g_xz_pa,
            },
            plastic: None,
            hyperelastic: None,
            failure: Some(FailureCriterion::TsaiWu {
                xt_pa: 55e6,
                xc_pa: 75e6,
                yt_pa: 55e6,
                yc_pa: 75e6,
                zt_pa: 32e6,
                zc_pa: 60e6,
                s_xy_pa: 34e6,
                s_yz_pa: 22e6,
                s_xz_pa: 22e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.13,
                specific_heat_j_kgk: 1_800.0,
                thermal_expansion_1_k: 68.0e-6,
                max_service_temp_k: 328.0,
            },
            print_spec: Some(pla_spec),
            aec: None,
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.90, 0.90, 0.88],
                metallic: 0.0,
                roughness: 0.45,
                ior: 1.46,
                transmission: 0.0,
                clearcoat: 0.25,
                clearcoat_roughness: 0.20,
                anisotropy: 0.0,
            },
        });

        let petg_spec = PrintProcessSpec {
            e_xy_pa: 2.1e9,
            e_z_pa: 1.6e9,
            nu_xy: 0.38,
            nu_xz: 0.34,
            g_xy_pa: 0.76e9,
            g_xz_pa: 0.58e9,
            tensile_strength_xy_pa: 48e6,
            tensile_strength_z_pa: 31e6,
            infill_density: 1.0,
            build_direction: BuildDirection::Z,
            layer_height_mm: 0.2,
            nozzle_temp_c: 240.0,
        };
        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("petg_fdm"),
            name: "PETG (FDM Printed)".to_owned(),
            category: MaterialCategory::PolymerAdditive,
            density_kg_m3: 1_270.0,
            elastic: ElasticLaw::Orthotropic {
                ex_pa: petg_spec.e_xy_pa,
                ey_pa: petg_spec.e_xy_pa,
                ez_pa: petg_spec.e_z_pa,
                nu_xy: petg_spec.nu_xy,
                nu_yz: petg_spec.nu_xz,
                nu_xz: petg_spec.nu_xz,
                g_xy_pa: petg_spec.g_xy_pa,
                g_yz_pa: petg_spec.g_xz_pa,
                g_xz_pa: petg_spec.g_xz_pa,
            },
            plastic: None,
            hyperelastic: None,
            failure: Some(FailureCriterion::TsaiWu {
                xt_pa: 48e6,
                xc_pa: 55e6,
                yt_pa: 48e6,
                yc_pa: 55e6,
                zt_pa: 31e6,
                zc_pa: 48e6,
                s_xy_pa: 28e6,
                s_yz_pa: 20e6,
                s_xz_pa: 20e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.19,
                specific_heat_j_kgk: 1_200.0,
                thermal_expansion_1_k: 60.0e-6,
                max_service_temp_k: 348.0,
            },
            print_spec: Some(petg_spec),
            aec: None,
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.22, 0.48, 0.72],
                metallic: 0.0,
                roughness: 0.30,
                ior: 1.57,
                transmission: 0.0,
                clearcoat: 0.35,
                clearcoat_roughness: 0.15,
                anisotropy: 0.0,
            },
        });

        let abs_spec = PrintProcessSpec {
            e_xy_pa: 2.3e9,
            e_z_pa: 1.7e9,
            nu_xy: 0.35,
            nu_xz: 0.32,
            g_xy_pa: 0.85e9,
            g_xz_pa: 0.62e9,
            tensile_strength_xy_pa: 42e6,
            tensile_strength_z_pa: 26e6,
            infill_density: 1.0,
            build_direction: BuildDirection::Z,
            layer_height_mm: 0.2,
            nozzle_temp_c: 250.0,
        };
        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("abs_fdm"),
            name: "ABS (FDM Printed)".to_owned(),
            category: MaterialCategory::PolymerAdditive,
            density_kg_m3: 1_040.0,
            elastic: ElasticLaw::Orthotropic {
                ex_pa: abs_spec.e_xy_pa,
                ey_pa: abs_spec.e_xy_pa,
                ez_pa: abs_spec.e_z_pa,
                nu_xy: abs_spec.nu_xy,
                nu_yz: abs_spec.nu_xz,
                nu_xz: abs_spec.nu_xz,
                g_xy_pa: abs_spec.g_xy_pa,
                g_yz_pa: abs_spec.g_xz_pa,
                g_xz_pa: abs_spec.g_xz_pa,
            },
            plastic: None,
            hyperelastic: None,
            failure: Some(FailureCriterion::TsaiWu {
                xt_pa: 42e6,
                xc_pa: 52e6,
                yt_pa: 42e6,
                yc_pa: 52e6,
                zt_pa: 26e6,
                zc_pa: 44e6,
                s_xy_pa: 25e6,
                s_yz_pa: 18e6,
                s_xz_pa: 18e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.17,
                specific_heat_j_kgk: 1_400.0,
                thermal_expansion_1_k: 90.0e-6,
                max_service_temp_k: 368.0,
            },
            print_spec: Some(abs_spec),
            aec: None,
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.16, 0.16, 0.18],
                metallic: 0.0,
                roughness: 0.42,
                ior: 1.54,
                transmission: 0.0,
                clearcoat: 0.20,
                clearcoat_roughness: 0.25,
                anisotropy: 0.0,
            },
        });

        let pa12_sls_spec = PrintProcessSpec {
            e_xy_pa: 1.7e9,
            e_z_pa: 1.55e9,
            nu_xy: 0.39,
            nu_xz: 0.37,
            g_xy_pa: 0.61e9,
            g_xz_pa: 0.55e9,
            tensile_strength_xy_pa: 48e6,
            tensile_strength_z_pa: 44e6,
            infill_density: 1.0,
            build_direction: BuildDirection::Z,
            layer_height_mm: 0.1,
            nozzle_temp_c: 176.0,
        };
        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("pa12_sls"),
            name: "PA12 Nylon (SLS Sintered)".to_owned(),
            category: MaterialCategory::PolymerAdditive,
            density_kg_m3: 1_010.0,
            elastic: ElasticLaw::Orthotropic {
                ex_pa: pa12_sls_spec.e_xy_pa,
                ey_pa: pa12_sls_spec.e_xy_pa,
                ez_pa: pa12_sls_spec.e_z_pa,
                nu_xy: pa12_sls_spec.nu_xy,
                nu_yz: pa12_sls_spec.nu_xz,
                nu_xz: pa12_sls_spec.nu_xz,
                g_xy_pa: pa12_sls_spec.g_xy_pa,
                g_yz_pa: pa12_sls_spec.g_xz_pa,
                g_xz_pa: pa12_sls_spec.g_xz_pa,
            },
            plastic: None,
            hyperelastic: None,
            failure: Some(FailureCriterion::TsaiWu {
                xt_pa: 48e6,
                xc_pa: 58e6,
                yt_pa: 48e6,
                yc_pa: 58e6,
                zt_pa: 44e6,
                zc_pa: 54e6,
                s_xy_pa: 30e6,
                s_yz_pa: 27e6,
                s_xz_pa: 27e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.24,
                specific_heat_j_kgk: 1_700.0,
                thermal_expansion_1_k: 100.0e-6,
                max_service_temp_k: 383.0,
            },
            print_spec: Some(pa12_sls_spec),
            aec: None,
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.35, 0.36, 0.38],
                metallic: 0.0,
                roughness: 0.65,
                ior: 1.53,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.0,
            },
        });

        let pa12_cf_spec = PrintProcessSpec {
            e_xy_pa: 6.2e9,
            e_z_pa: 2.4e9,
            nu_xy: 0.33,
            nu_xz: 0.30,
            g_xy_pa: 2.3e9,
            g_xz_pa: 0.95e9,
            tensile_strength_xy_pa: 76e6,
            tensile_strength_z_pa: 36e6,
            infill_density: 1.0,
            build_direction: BuildDirection::Z,
            layer_height_mm: 0.2,
            nozzle_temp_c: 280.0,
        };
        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("pa12_cf_fdm"),
            name: "PA12-CF15 Carbon-Fiber Nylon (FDM)".to_owned(),
            category: MaterialCategory::PolymerAdditive,
            density_kg_m3: 1_150.0,
            elastic: ElasticLaw::Orthotropic {
                ex_pa: pa12_cf_spec.e_xy_pa,
                ey_pa: pa12_cf_spec.e_xy_pa,
                ez_pa: pa12_cf_spec.e_z_pa,
                nu_xy: pa12_cf_spec.nu_xy,
                nu_yz: pa12_cf_spec.nu_xz,
                nu_xz: pa12_cf_spec.nu_xz,
                g_xy_pa: pa12_cf_spec.g_xy_pa,
                g_yz_pa: pa12_cf_spec.g_xz_pa,
                g_xz_pa: pa12_cf_spec.g_xz_pa,
            },
            plastic: None,
            hyperelastic: None,
            failure: Some(FailureCriterion::TsaiWu {
                xt_pa: 76e6,
                xc_pa: 95e6,
                yt_pa: 76e6,
                yc_pa: 95e6,
                zt_pa: 36e6,
                zc_pa: 65e6,
                s_xy_pa: 45e6,
                s_yz_pa: 24e6,
                s_xz_pa: 24e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.45,
                specific_heat_j_kgk: 1_550.0,
                thermal_expansion_1_k: 45.0e-6,
                max_service_temp_k: 423.0,
            },
            print_spec: Some(pa12_cf_spec),
            aec: None,
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.12, 0.12, 0.13],
                metallic: 0.05,
                roughness: 0.55,
                ior: 1.53,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.15,
            },
        });

        let tpu_spec = PrintProcessSpec {
            e_xy_pa: 26e6,
            e_z_pa: 22e6,
            nu_xy: 0.45,
            nu_xz: 0.43,
            g_xy_pa: 9.0e6,
            g_xz_pa: 7.5e6,
            tensile_strength_xy_pa: 38e6,
            tensile_strength_z_pa: 28e6,
            infill_density: 1.0,
            build_direction: BuildDirection::Z,
            layer_height_mm: 0.2,
            nozzle_temp_c: 225.0,
        };
        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("tpu_95a"),
            name: "TPU 95A (FDM Printed)".to_owned(),
            category: MaterialCategory::PolymerAdditive,
            density_kg_m3: 1_210.0,
            elastic: ElasticLaw::Orthotropic {
                ex_pa: tpu_spec.e_xy_pa,
                ey_pa: tpu_spec.e_xy_pa,
                ez_pa: tpu_spec.e_z_pa,
                nu_xy: tpu_spec.nu_xy,
                nu_yz: tpu_spec.nu_xz,
                nu_xz: tpu_spec.nu_xz,
                g_xy_pa: tpu_spec.g_xy_pa,
                g_yz_pa: tpu_spec.g_xz_pa,
                g_xz_pa: tpu_spec.g_xz_pa,
            },
            plastic: None,
            hyperelastic: Some(HyperelasticLaw::NeoHookean {
                mu_pa: 8.8e6,
                bulk_modulus_pa: 1.5e9,
            }),
            failure: Some(FailureCriterion::TsaiWu {
                xt_pa: 38e6,
                xc_pa: 45e6,
                yt_pa: 38e6,
                yc_pa: 45e6,
                zt_pa: 28e6,
                zc_pa: 40e6,
                s_xy_pa: 18e6,
                s_yz_pa: 14e6,
                s_xz_pa: 14e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.19,
                specific_heat_j_kgk: 1_650.0,
                thermal_expansion_1_k: 130.0e-6,
                max_service_temp_k: 353.0,
            },
            print_spec: Some(tpu_spec),
            aec: None,
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.18, 0.18, 0.20],
                metallic: 0.0,
                roughness: 0.50,
                ior: 1.50,
                transmission: 0.0,
                clearcoat: 0.10,
                clearcoat_roughness: 0.30,
                anisotropy: 0.0,
            },
        });
    }

    fn load_builtin_elastomers(&mut self) {
        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("silicone_60a"),
            name: "Silicone Rubber Shore 60A".to_owned(),
            category: MaterialCategory::Elastomer,
            density_kg_m3: 1_180.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 3.6e6,
                nu: 0.49,
            },
            plastic: None,
            hyperelastic: Some(HyperelasticLaw::MooneyRivlin {
                c10_pa: 0.48e6,
                c01_pa: 0.12e6,
                bulk_modulus_pa: 1.2e9,
            }),
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 6.5e6,
                ultimate_strength_pa: 8.5e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.20,
                specific_heat_j_kgk: 1_300.0,
                thermal_expansion_1_k: 250.0e-6,
                max_service_temp_k: 473.0,
            },
            print_spec: None,
            aec: None,
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.85, 0.22, 0.18],
                metallic: 0.0,
                roughness: 0.55,
                ior: 1.43,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.0,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("nbr_70a"),
            name: "Nitrile Rubber (NBR) Shore 70A".to_owned(),
            category: MaterialCategory::Elastomer,
            density_kg_m3: 1_250.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 6.2e6,
                nu: 0.49,
            },
            plastic: None,
            hyperelastic: Some(HyperelasticLaw::MooneyRivlin {
                c10_pa: 0.82e6,
                c01_pa: 0.22e6,
                bulk_modulus_pa: 1.8e9,
            }),
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 12.0e6,
                ultimate_strength_pa: 16.0e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.25,
                specific_heat_j_kgk: 1_450.0,
                thermal_expansion_1_k: 180.0e-6,
                max_service_temp_k: 383.0,
            },
            print_spec: None,
            aec: None,
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.08, 0.08, 0.09],
                metallic: 0.0,
                roughness: 0.60,
                ior: 1.52,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.0,
            },
        });
    }

    fn load_builtin_aec(&mut self) {
        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("concrete_c30_37"),
            name: "Normal-Weight Concrete C30/37".to_owned(),
            category: MaterialCategory::AecBim,
            density_kg_m3: 2_400.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 33.0e9,
                nu: 0.20,
            },
            plastic: Some(PlasticLaw::DruckerPrager {
                cohesion_pa: 5.5e6,
                friction_angle_rad: 36.0_f64.to_radians(),
                dilation_angle_rad: 15.0_f64.to_radians(),
            }),
            hyperelastic: None,
            failure: None,
            thermal: ThermalProperties {
                conductivity_w_mk: 1.65,
                specific_heat_j_kgk: 880.0,
                thermal_expansion_1_k: 10.0e-6,
                max_service_temp_k: 573.0,
            },
            print_spec: None,
            aec: Some(AecProperties {
                concrete_grade: Some("C30/37".to_owned()),
                timber_class: None,
                u_value_w_m2k: None,
                shgc: None,
                embodied_carbon_kg_co2e_per_kg: 0.13,
            }),
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.62, 0.62, 0.60],
                metallic: 0.0,
                roughness: 0.85,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.0,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("steel_s355"),
            name: "Structural Steel S355 (EN 10025)".to_owned(),
            category: MaterialCategory::AecBim,
            density_kg_m3: 7_850.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 210.0e9,
                nu: 0.30,
            },
            plastic: Some(PlasticLaw::J2VoceChaboche {
                yield_stress_pa: 355e6,
                saturation_stress_pa: 180e6,
                voce_rate: 10.0,
                linear_hardening_pa: 350e6,
                kinematic_c_pa: 2.5e9,
                kinematic_gamma: 20.0,
            }),
            hyperelastic: None,
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 355e6,
                ultimate_strength_pa: 510e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 45.0,
                specific_heat_j_kgk: 470.0,
                thermal_expansion_1_k: 12.0e-6,
                max_service_temp_k: 723.0,
            },
            print_spec: None,
            aec: Some(AecProperties {
                concrete_grade: None,
                timber_class: None,
                u_value_w_m2k: None,
                shgc: None,
                embodied_carbon_kg_co2e_per_kg: 1.55,
            }),
            machinability: Some(MachinabilitySpec {
                kc1_1_pa: 1_850e6,
                mc: 0.25,
                vc_m_min: 150.0,
            }),
            appearance: PbrAppearance {
                base_color_rgb: [0.42, 0.44, 0.46],
                metallic: 0.88,
                roughness: 0.42,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.25,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("timber_c24"),
            name: "Structural Softwood Timber C24 (EN 338)".to_owned(),
            category: MaterialCategory::AecBim,
            density_kg_m3: 420.0,
            elastic: ElasticLaw::Orthotropic {
                ex_pa: 11.0e9,
                ey_pa: 0.37e9,
                ez_pa: 0.37e9,
                nu_xy: 0.42,
                nu_yz: 0.35,
                nu_xz: 0.42,
                g_xy_pa: 0.69e9,
                g_yz_pa: 0.07e9,
                g_xz_pa: 0.69e9,
            },
            plastic: None,
            hyperelastic: None,
            failure: Some(FailureCriterion::TsaiWu {
                xt_pa: 14.5e6,
                xc_pa: 21.0e6,
                yt_pa: 0.4e6,
                yc_pa: 2.5e6,
                zt_pa: 0.4e6,
                zc_pa: 2.5e6,
                s_xy_pa: 4.0e6,
                s_yz_pa: 1.5e6,
                s_xz_pa: 4.0e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.13,
                specific_heat_j_kgk: 1_600.0,
                thermal_expansion_1_k: 5.0e-6,
                max_service_temp_k: 343.0,
            },
            print_spec: None,
            aec: Some(AecProperties {
                concrete_grade: None,
                timber_class: Some("C24".to_owned()),
                u_value_w_m2k: None,
                shgc: None,
                embodied_carbon_kg_co2e_per_kg: 0.26,
            }),
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.76, 0.60, 0.40],
                metallic: 0.0,
                roughness: 0.72,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.0,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("clt_spruce"),
            name: "Cross-Laminated Timber (CLT Spruce)".to_owned(),
            category: MaterialCategory::AecBim,
            density_kg_m3: 470.0,
            elastic: ElasticLaw::Orthotropic {
                ex_pa: 7.5e9,
                ey_pa: 4.0e9,
                ez_pa: 0.45e9,
                nu_xy: 0.08,
                nu_yz: 0.35,
                nu_xz: 0.35,
                g_xy_pa: 0.69e9,
                g_yz_pa: 0.14e9,
                g_xz_pa: 0.18e9,
            },
            plastic: None,
            hyperelastic: None,
            failure: Some(FailureCriterion::TsaiWu {
                xt_pa: 16.5e6,
                xc_pa: 21.0e6,
                yt_pa: 10.0e6,
                yc_pa: 14.0e6,
                zt_pa: 0.5e6,
                zc_pa: 2.7e6,
                s_xy_pa: 4.0e6,
                s_yz_pa: 1.2e6,
                s_xz_pa: 1.4e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 0.12,
                specific_heat_j_kgk: 1_600.0,
                thermal_expansion_1_k: 6.0e-6,
                max_service_temp_k: 343.0,
            },
            print_spec: None,
            aec: Some(AecProperties {
                concrete_grade: None,
                timber_class: Some("CL24h".to_owned()),
                u_value_w_m2k: None,
                shgc: None,
                embodied_carbon_kg_co2e_per_kg: 0.44,
            }),
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.80, 0.67, 0.48],
                metallic: 0.0,
                roughness: 0.68,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.0,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("glazing_double_lowe"),
            name: "Double Low-E Insulated Glazing Unit".to_owned(),
            category: MaterialCategory::AecBim,
            density_kg_m3: 2_500.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 70.0e9,
                nu: 0.23,
            },
            plastic: None,
            hyperelastic: None,
            failure: Some(FailureCriterion::VonMises {
                yield_strength_pa: 45e6,
                ultimate_strength_pa: 45e6,
            }),
            thermal: ThermalProperties {
                conductivity_w_mk: 1.0,
                specific_heat_j_kgk: 840.0,
                thermal_expansion_1_k: 9.0e-6,
                max_service_temp_k: 473.0,
            },
            print_spec: None,
            aec: Some(AecProperties {
                concrete_grade: None,
                timber_class: None,
                u_value_w_m2k: Some(1.1),
                shgc: Some(0.38),
                embodied_carbon_kg_co2e_per_kg: 1.63,
            }),
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.75, 0.88, 0.90],
                metallic: 0.1,
                roughness: 0.05,
                ior: 1.52,
                transmission: 0.85,
                clearcoat: 0.2,
                clearcoat_roughness: 0.05,
                anisotropy: 0.0,
            },
        });

        self.insert_solid_trusted(SolidMaterial {
            id: MaterialId::from_trusted("mineral_wool"),
            name: "Mineral Wool Thermal Insulation".to_owned(),
            category: MaterialCategory::AecBim,
            density_kg_m3: 80.0,
            elastic: ElasticLaw::Isotropic {
                e_pa: 2.0e6,
                nu: 0.10,
            },
            plastic: None,
            hyperelastic: None,
            failure: None,
            thermal: ThermalProperties {
                conductivity_w_mk: 0.036,
                specific_heat_j_kgk: 840.0,
                thermal_expansion_1_k: 8.0e-6,
                max_service_temp_k: 923.0,
            },
            print_spec: None,
            aec: Some(AecProperties {
                concrete_grade: None,
                timber_class: None,
                u_value_w_m2k: Some(0.36),
                shgc: None,
                embodied_carbon_kg_co2e_per_kg: 1.28,
            }),
            machinability: None,
            appearance: PbrAppearance {
                base_color_rgb: [0.78, 0.72, 0.45],
                metallic: 0.0,
                roughness: 0.95,
                ior: 1.5,
                transmission: 0.0,
                clearcoat: 0.0,
                clearcoat_roughness: 0.1,
                anisotropy: 0.0,
            },
        });
    }

    fn load_builtin_fluids(&mut self) {
        self.insert_fluid_trusted(FluidMaterial {
            id: MaterialId::from_trusted("water_20c"),
            name: "Water (20 C, 1 atm)".to_owned(),
            density_kg_m3: 998.2,
            dynamic_viscosity_pa_s: 1.002e-3,
            bulk_modulus_pa: 2.18e9,
            vapor_pressure_pa: 2_339.0,
            thermal_conductivity_w_mk: 0.598,
            specific_heat_j_kgk: 4_182.0,
            reference_temp_k: 293.15,
        });

        self.insert_fluid_trusted(FluidMaterial {
            id: MaterialId::from_trusted("air_20c"),
            name: "Dry Air (20 C, 1 atm)".to_owned(),
            density_kg_m3: 1.204,
            dynamic_viscosity_pa_s: 1.825e-5,
            bulk_modulus_pa: 1.42e5,
            vapor_pressure_pa: 0.0,
            thermal_conductivity_w_mk: 0.0257,
            specific_heat_j_kgk: 1_005.0,
            reference_temp_k: 293.15,
        });

        self.insert_fluid_trusted(FluidMaterial {
            id: MaterialId::from_trusted("oil_iso_vg46"),
            name: "Hydraulic Oil ISO VG 46 (40 C)".to_owned(),
            density_kg_m3: 872.0,
            dynamic_viscosity_pa_s: 4.01e-2,
            bulk_modulus_pa: 1.50e9,
            vapor_pressure_pa: 1.0,
            thermal_conductivity_w_mk: 0.135,
            specific_heat_j_kgk: 1_960.0,
            reference_temp_k: 313.15,
        });

        self.insert_fluid_trusted(FluidMaterial {
            id: MaterialId::from_trusted("glycol_50_50"),
            name: "50/50 Ethylene Glycol-Water (20 C)".to_owned(),
            density_kg_m3: 1_073.0,
            dynamic_viscosity_pa_s: 4.10e-3,
            bulk_modulus_pa: 2.45e9,
            vapor_pressure_pa: 1_550.0,
            thermal_conductivity_w_mk: 0.382,
            specific_heat_j_kgk: 3_280.0,
            reference_temp_k: 293.15,
        });
    }

    fn load_builtin_tribology(&mut self) {
        let brass = MaterialId::from_trusted("brass_c360");
        let pla = MaterialId::from_trusted("pla_fdm");
        let abs = MaterialId::from_trusted("abs_fdm");
        let steel = MaterialId::from_trusted("steel_1045");
        let al = MaterialId::from_trusted("al_6061_t6");
        let tpu = MaterialId::from_trusted("tpu_95a");

        // brass_c360 on pla_fdm
        self.tribology.insert_trusted(
            brass.clone(),
            pla.clone(),
            false,
            TribologyPair {
                mu_static: 0.35,
                mu_kinetic: 0.28,
                mu_rolling: 0.015,
                restitution: 0.45,
            },
        );
        self.tribology.insert_trusted(
            brass.clone(),
            pla,
            true,
            TribologyPair {
                mu_static: 0.14,
                mu_kinetic: 0.10,
                mu_rolling: 0.010,
                restitution: 0.40,
            },
        );

        // brass_c360 on abs_fdm
        self.tribology.insert_trusted(
            brass.clone(),
            abs.clone(),
            false,
            TribologyPair {
                mu_static: 0.38,
                mu_kinetic: 0.30,
                mu_rolling: 0.016,
                restitution: 0.42,
            },
        );
        self.tribology.insert_trusted(
            brass.clone(),
            abs,
            true,
            TribologyPair {
                mu_static: 0.15,
                mu_kinetic: 0.11,
                mu_rolling: 0.011,
                restitution: 0.38,
            },
        );

        // brass_c360 on steel_1045
        self.tribology.insert_trusted(
            brass.clone(),
            steel.clone(),
            false,
            TribologyPair {
                mu_static: 0.51,
                mu_kinetic: 0.44,
                mu_rolling: 0.002,
                restitution: 0.65,
            },
        );
        self.tribology.insert_trusted(
            brass.clone(),
            steel.clone(),
            true,
            TribologyPair {
                mu_static: 0.19,
                mu_kinetic: 0.12,
                mu_rolling: 0.001,
                restitution: 0.58,
            },
        );

        // brass_c360 on al_6061_t6
        self.tribology.insert_trusted(
            brass.clone(),
            al.clone(),
            false,
            TribologyPair {
                mu_static: 0.46,
                mu_kinetic: 0.38,
                mu_rolling: 0.003,
                restitution: 0.62,
            },
        );
        self.tribology.insert_trusted(
            brass,
            al.clone(),
            true,
            TribologyPair {
                mu_static: 0.17,
                mu_kinetic: 0.11,
                mu_rolling: 0.002,
                restitution: 0.55,
            },
        );

        // steel_1045 on steel_1045
        self.tribology.insert_trusted(
            steel.clone(),
            steel.clone(),
            false,
            TribologyPair {
                mu_static: 0.74,
                mu_kinetic: 0.57,
                mu_rolling: 0.0015,
                restitution: 0.78,
            },
        );
        self.tribology.insert_trusted(
            steel.clone(),
            steel,
            true,
            TribologyPair {
                mu_static: 0.16,
                mu_kinetic: 0.09,
                mu_rolling: 0.001,
                restitution: 0.70,
            },
        );

        // tpu_95a on al_6061_t6
        self.tribology.insert_trusted(
            tpu.clone(),
            al.clone(),
            false,
            TribologyPair {
                mu_static: 0.85,
                mu_kinetic: 0.72,
                mu_rolling: 0.035,
                restitution: 0.32,
            },
        );
        self.tribology.insert_trusted(
            tpu,
            al,
            true,
            TribologyPair {
                mu_static: 0.30,
                mu_kinetic: 0.22,
                mu_rolling: 0.025,
                restitution: 0.28,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_registry_validates_all_solids_fluids_and_tribology_symmetry() -> Result<()> {
        let reg = MaterialRegistry::with_builtin_presets();
        reg.validate_all()?;

        let expected_solids = [
            "al_6061_t6",
            "steel_1045",
            "ss_304",
            "ti_6al_4v",
            "brass_c360",
            "copper_c110",
            "pla_fdm",
            "petg_fdm",
            "abs_fdm",
            "pa12_sls",
            "pa12_cf_fdm",
            "tpu_95a",
            "silicone_60a",
            "nbr_70a",
            "concrete_c30_37",
            "steel_s355",
            "timber_c24",
            "clt_spruce",
            "glazing_double_lowe",
            "mineral_wool",
        ];
        for id in expected_solids {
            assert!(
                reg.solid_by_str(id).is_some(),
                "missing builtin solid preset `{id}`"
            );
        }

        let expected_fluids = ["water_20c", "air_20c", "oil_iso_vg46", "glycol_50_50"];
        for id in expected_fluids {
            assert!(
                reg.fluid_by_str(id).is_some(),
                "missing builtin fluid preset `{id}`"
            );
        }

        let expected_pairs = [
            ("brass_c360", "pla_fdm"),
            ("brass_c360", "abs_fdm"),
            ("brass_c360", "steel_1045"),
            ("brass_c360", "al_6061_t6"),
            ("steel_1045", "steel_1045"),
            ("tpu_95a", "al_6061_t6"),
        ];
        for (a_str, b_str) in expected_pairs {
            let a = MaterialId::new(a_str)?;
            let b = MaterialId::new(b_str)?;
            for lubricated in [false, true] {
                let ab = reg.tribology(&a, &b, lubricated);
                let ba = reg.tribology(&b, &a, lubricated);
                assert!(
                    ab.is_some(),
                    "missing tribology pair ({a_str}, {b_str}, lubricated={lubricated})"
                );
                assert_eq!(ab, ba, "tribology lookup must be symmetric");
            }
        }

        Ok(())
    }
}
