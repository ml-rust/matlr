//! Engineering fluid properties for CFD and thermal-fluid simulations.

use serde::{Deserialize, Serialize};

use crate::error::{MatrError, Result, check_non_negative, check_positive};
use crate::solid::MaterialId;

/// Newtonian engineering fluid property set at a reference state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FluidMaterial {
    /// Canonical lowercase identifier.
    pub id: MaterialId,
    /// Human-readable fluid name.
    pub name: String,
    /// Mass density in `kg/m^3` (`> 0`).
    pub density_kg_m3: f64,
    /// Dynamic viscosity `mu` in `Pa*s` (`> 0`).
    pub dynamic_viscosity_pa_s: f64,
    /// Isothermal/isentropic bulk modulus `K` in Pascals (`> 0`).
    pub bulk_modulus_pa: f64,
    /// Saturation vapor pressure in Pascals (`>= 0`).
    pub vapor_pressure_pa: f64,
    /// Thermal conductivity in `W/(m*K)` (`> 0`).
    pub thermal_conductivity_w_mk: f64,
    /// Specific heat capacity `c_p` in `J/(kg*K)` (`> 0`).
    pub specific_heat_j_kgk: f64,
    /// Reference temperature in Kelvin (`> 0`).
    pub reference_temp_k: f64,
}

impl FluidMaterial {
    /// Validates all fluid parameters.
    pub fn validate(&self) -> Result<()> {
        self.id.validate()?;
        if self.name.trim().is_empty() {
            return Err(MatrError::InvalidSpecification {
                reason: format!("fluid `{}` name must not be empty", self.id),
            });
        }
        check_positive("density_kg_m3", self.density_kg_m3)?;
        check_positive("dynamic_viscosity_pa_s", self.dynamic_viscosity_pa_s)?;
        check_positive("bulk_modulus_pa", self.bulk_modulus_pa)?;
        check_non_negative("vapor_pressure_pa", self.vapor_pressure_pa)?;
        check_positive("thermal_conductivity_w_mk", self.thermal_conductivity_w_mk)?;
        check_positive("specific_heat_j_kgk", self.specific_heat_j_kgk)?;
        check_positive("reference_temp_k", self.reference_temp_k)?;
        Ok(())
    }

    /// Computes kinematic viscosity `nu = mu / rho` in `m^2/s`.
    pub fn kinematic_viscosity_m2_s(&self) -> f64 {
        self.dynamic_viscosity_pa_s / self.density_kg_m3
    }

    /// Computes the dimensionless Prandtl number `Pr = c_p * mu / k`.
    pub fn prandtl_number(&self) -> f64 {
        self.specific_heat_j_kgk * self.dynamic_viscosity_pa_s / self.thermal_conductivity_w_mk
    }

    /// Computes acoustic speed of sound `c = sqrt(K / rho)` in `m/s`.
    pub fn speed_of_sound_m_s(&self) -> f64 {
        (self.bulk_modulus_pa / self.density_kg_m3).sqrt()
    }
}
