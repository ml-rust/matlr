//! Additive manufacturing (3D printing) process specifications and orthotropic homogenization.

use serde::{Deserialize, Serialize};

use crate::elastic::ElasticLaw;
use crate::error::{MatrError, Result, check_finite, check_positive};

/// Principal build direction along which layers are stacked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BuildDirection {
    /// Layers stacked along global X; raster plane is Y-Z.
    X,
    /// Layers stacked along global Y; raster plane is X-Z.
    Y,
    /// Layers stacked along global Z; raster plane is X-Y (standard).
    #[default]
    Z,
}

/// Additive manufacturing process specification for printed polymers and composites.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PrintProcessSpec {
    /// In-plane raster Young's modulus at 100% infill in Pascals (`> 0`).
    pub e_xy_pa: f64,
    /// Interlayer (build-direction) Young's modulus at 100% infill in Pascals (`> 0`).
    pub e_z_pa: f64,
    /// In-plane Poisson's ratio `nu_xy`.
    pub nu_xy: f64,
    /// Out-of-plane Poisson's ratio `nu_xz` (build-axis strain per raster-axis strain).
    pub nu_xz: f64,
    /// In-plane shear modulus `G_xy` at 100% infill in Pascals (`> 0`).
    pub g_xy_pa: f64,
    /// Interlayer shear modulus `G_xz` at 100% infill in Pascals (`> 0`).
    pub g_xz_pa: f64,
    /// In-plane raster tensile strength at 100% infill in Pascals (`> 0`).
    pub tensile_strength_xy_pa: f64,
    /// Interlayer (Z) tensile strength at 100% infill in Pascals (`> 0`).
    pub tensile_strength_z_pa: f64,
    /// Relative infill density in `(0.0, 1.0]`.
    pub infill_density: f64,
    /// Build axis orientation.
    pub build_direction: BuildDirection,
    /// Nominal layer height in millimeters (`> 0`).
    pub layer_height_mm: f64,
    /// Nominal extrusion or sintering temperature in degrees Celsius (`> 0`).
    pub nozzle_temp_c: f64,
}

impl PrintProcessSpec {
    /// Validates all process parameters and checks homogenized elastic positive-definiteness.
    pub fn validate(&self) -> Result<()> {
        check_positive("e_xy_pa", self.e_xy_pa)?;
        check_positive("e_z_pa", self.e_z_pa)?;
        check_finite("nu_xy", self.nu_xy)?;
        check_finite("nu_xz", self.nu_xz)?;
        check_positive("g_xy_pa", self.g_xy_pa)?;
        check_positive("g_xz_pa", self.g_xz_pa)?;
        check_positive("tensile_strength_xy_pa", self.tensile_strength_xy_pa)?;
        check_positive("tensile_strength_z_pa", self.tensile_strength_z_pa)?;
        check_finite("infill_density", self.infill_density)?;
        if self.infill_density <= 0.0 || self.infill_density > 1.0 {
            return Err(MatrError::OutOfRange {
                name: "infill_density",
                value: self.infill_density,
                expected: "0.0 < infill_density <= 1.0",
            });
        }
        check_positive("layer_height_mm", self.layer_height_mm)?;
        check_positive("nozzle_temp_c", self.nozzle_temp_c)?;
        let _ = self.homogenized_elastic_law()?;
        Ok(())
    }

    /// Computes the homogenized `ElasticLaw::Orthotropic` for the configured infill density
    /// and `build_direction`.
    ///
    /// Moduli scale by the Gibson-Ashby cellular factor `infill_density^2` (identity at 1.0),
    /// preserving Poisson ratios and Sylvester positive-definiteness across all infill fractions.
    pub fn homogenized_elastic_law(&self) -> Result<ElasticLaw> {
        let scale = self.infill_density * self.infill_density;
        let e_xy = self.e_xy_pa * scale;
        let e_z = self.e_z_pa * scale;
        let g_xy = self.g_xy_pa * scale;
        let g_xz = self.g_xz_pa * scale;
        let nu_zx = self.nu_xz * (e_z / e_xy);

        let law = match self.build_direction {
            BuildDirection::Z => ElasticLaw::Orthotropic {
                ex_pa: e_xy,
                ey_pa: e_xy,
                ez_pa: e_z,
                nu_xy: self.nu_xy,
                nu_yz: self.nu_xz,
                nu_xz: self.nu_xz,
                g_xy_pa: g_xy,
                g_yz_pa: g_xz,
                g_xz_pa: g_xz,
            },
            BuildDirection::X => ElasticLaw::Orthotropic {
                ex_pa: e_z,
                ey_pa: e_xy,
                ez_pa: e_xy,
                nu_xy: nu_zx,
                nu_yz: self.nu_xy,
                nu_xz: nu_zx,
                g_xy_pa: g_xz,
                g_yz_pa: g_xy,
                g_xz_pa: g_xz,
            },
            BuildDirection::Y => ElasticLaw::Orthotropic {
                ex_pa: e_xy,
                ey_pa: e_z,
                ez_pa: e_xy,
                nu_xy: self.nu_xz,
                nu_yz: nu_zx,
                nu_xz: self.nu_xy,
                g_xy_pa: g_xz,
                g_yz_pa: g_xz,
                g_xz_pa: g_xy,
            },
        };

        law.validate_positive_definite()?;
        Ok(law)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_direction_matches_90_degree_bond_rotation() -> Result<()> {
        let spec_z = PrintProcessSpec {
            e_xy_pa: 3.5e9,
            e_z_pa: 2.6e9,
            nu_xy: 0.35,
            nu_xz: 0.32,
            g_xy_pa: 1.3e9,
            g_xz_pa: 0.95e9,
            tensile_strength_xy_pa: 55e6,
            tensile_strength_z_pa: 32e6,
            infill_density: 0.8,
            build_direction: BuildDirection::Z,
            layer_height_mm: 0.2,
            nozzle_temp_c: 210.0,
        };
        let mut spec_x = spec_z;
        spec_x.build_direction = BuildDirection::X;

        let c_x = spec_x.homogenized_elastic_law()?.stiffness_voigt()?;
        // Rotation mapping Z -> X, X -> -Z, Y -> Y: +90 deg around Y
        let q_y90 = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
        let c_rot = spec_z
            .homogenized_elastic_law()?
            .rotated_stiffness_voigt(q_y90)?;

        for i in 0..6 {
            for j in 0..6 {
                let err = (c_x[i][j] - c_rot[i][j]).abs() / c_x[0][0].max(1.0);
                assert!(err < 1e-13, "mismatch at ({i},{j}): err={err:.3e}");
            }
        }
        Ok(())
    }
}
