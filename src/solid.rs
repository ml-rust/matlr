//! Solid engineering materials, constitutive laws, AEC/BIM properties, machinability, and PBR appearance.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::additive::PrintProcessSpec;
use crate::elastic::ElasticLaw;
use crate::error::{
    MatrError, Result, check_finite, check_non_negative, check_positive, check_unit_range,
};

/// Canonical lowercase slug identifying a material or fluid (e.g. `al_6061_t6`, `water_20c`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MaterialId(String);

impl MaterialId {
    /// Creates a validated canonical lowercase `MaterialId`.
    ///
    /// Rules: non-empty, starts with ASCII lowercase letter or digit, contains only
    /// ASCII lowercase letters, digits, `_`, or `-`.
    pub fn new(slug: impl AsRef<str>) -> Result<Self> {
        let s = slug.as_ref();
        Self::validate_str(s)?;
        Ok(Self(s.to_owned()))
    }

    /// Creates a `MaterialId` from a trusted internal constant; validated via `validate()`.
    pub(crate) fn from_trusted(slug: &str) -> Self {
        Self(slug.to_owned())
    }

    /// Validates that this identifier obeys canonical slug rules.
    pub fn validate(&self) -> Result<()> {
        Self::validate_str(&self.0)
    }

    /// Returns the underlying string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn validate_str(s: &str) -> Result<()> {
        if s.is_empty() {
            return Err(MatrError::InvalidMaterialId {
                input: s.to_owned(),
                reason: "identifier must not be empty".to_owned(),
            });
        }
        let mut chars = s.chars();
        if let Some(first) = chars.next()
            && !(first.is_ascii_lowercase() || first.is_ascii_digit())
        {
            return Err(MatrError::InvalidMaterialId {
                input: s.to_owned(),
                reason: "must start with ASCII lowercase letter or digit".to_owned(),
            });
        }
        for ch in chars {
            if !(ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-') {
                return Err(MatrError::InvalidMaterialId {
                    input: s.to_owned(),
                    reason: format!("disallowed character `{ch}`"),
                });
            }
        }
        Ok(())
    }
}

impl fmt::Display for MaterialId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for MaterialId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for MaterialId {
    type Error = MatrError;

    fn try_from(value: &str) -> Result<Self> {
        Self::new(value)
    }
}

impl TryFrom<String> for MaterialId {
    type Error = MatrError;

    fn try_from(value: String) -> Result<Self> {
        Self::validate_str(&value)?;
        Ok(Self(value))
    }
}

/// High-level engineering classification for solid materials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialCategory {
    /// Metallic alloys (aluminum, steel, titanium, copper, brass).
    Metal,
    /// Additive manufacturing polymers and fiber-filled filaments.
    PolymerAdditive,
    /// Cross-linked rubbers and elastomers.
    Elastomer,
    /// Architecture, engineering, and construction (AEC/BIM) materials.
    AecBim,
    /// Fiber-reinforced composites.
    Composite,
    /// Technical ceramics and glass.
    Ceramic,
    /// Other solid material classes.
    Other,
}

/// Plasticity constitutive laws for nonlinear solid mechanics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PlasticLaw {
    /// J2 von Mises plasticity with combined Voce isotropic and Chaboche kinematic hardening.
    J2VoceChaboche {
        /// Initial yield stress in Pascals (`> 0`).
        yield_stress_pa: f64,
        /// Voce isotropic saturation stress increment `Q_inf` in Pascals (`>= 0`).
        saturation_stress_pa: f64,
        /// Voce isotropic hardening rate `b` (`>= 0`).
        voce_rate: f64,
        /// Linear isotropic hardening modulus `H_iso` in Pascals (`>= 0`).
        linear_hardening_pa: f64,
        /// Chaboche kinematic hardening modulus `C` in Pascals (`>= 0`).
        kinematic_c_pa: f64,
        /// Chaboche kinematic recall parameter `gamma` (`>= 0`).
        kinematic_gamma: f64,
    },
    /// Hill 1948 quadratic anisotropic yield criterion.
    Hill48 {
        /// Reference yield stress in Pascals (`> 0`).
        yield_stress_pa: f64,
        /// Anisotropy constant `F`.
        f: f64,
        /// Anisotropy constant `G`.
        g: f64,
        /// Anisotropy constant `H`.
        h: f64,
        /// Shear anisotropy constant `L` (`> 0`).
        l: f64,
        /// Shear anisotropy constant `M` (`> 0`).
        m: f64,
        /// Shear anisotropy constant `N` (`> 0`).
        n: f64,
    },
    /// Drucker-Prager pressure-dependent plasticity for soils, rock, and concrete.
    DruckerPrager {
        /// Cohesion in Pascals (`>= 0`).
        cohesion_pa: f64,
        /// Internal friction angle in radians (`0 <= phi < pi/2`).
        friction_angle_rad: f64,
        /// Dilation angle in radians (`0 <= psi <= phi`).
        dilation_angle_rad: f64,
    },
}

impl PlasticLaw {
    /// Validates physical bounds of the plasticity parameters.
    pub fn validate(&self) -> Result<()> {
        match *self {
            Self::J2VoceChaboche {
                yield_stress_pa,
                saturation_stress_pa,
                voce_rate,
                linear_hardening_pa,
                kinematic_c_pa,
                kinematic_gamma,
            } => {
                check_positive("yield_stress_pa", yield_stress_pa)?;
                check_non_negative("saturation_stress_pa", saturation_stress_pa)?;
                check_non_negative("voce_rate", voce_rate)?;
                check_non_negative("linear_hardening_pa", linear_hardening_pa)?;
                check_non_negative("kinematic_c_pa", kinematic_c_pa)?;
                check_non_negative("kinematic_gamma", kinematic_gamma)?;
                Ok(())
            }
            Self::Hill48 {
                yield_stress_pa,
                f,
                g,
                h,
                l,
                m,
                n,
            } => {
                check_positive("yield_stress_pa", yield_stress_pa)?;
                check_finite("f", f)?;
                check_finite("g", g)?;
                check_finite("h", h)?;
                check_positive("l", l)?;
                check_positive("m", m)?;
                check_positive("n", n)?;
                if f + g <= 0.0 || g + h <= 0.0 || h + f <= 0.0 {
                    return Err(MatrError::InvalidSpecification {
                        reason: "Hill48 requires F+G > 0, G+H > 0, and H+F > 0".to_owned(),
                    });
                }
                Ok(())
            }
            Self::DruckerPrager {
                cohesion_pa,
                friction_angle_rad,
                dilation_angle_rad,
            } => {
                check_non_negative("cohesion_pa", cohesion_pa)?;
                check_finite("friction_angle_rad", friction_angle_rad)?;
                check_finite("dilation_angle_rad", dilation_angle_rad)?;
                if friction_angle_rad < 0.0 || friction_angle_rad >= std::f64::consts::FRAC_PI_2 {
                    return Err(MatrError::OutOfRange {
                        name: "friction_angle_rad",
                        value: friction_angle_rad,
                        expected: "0.0 <= phi < pi/2",
                    });
                }
                if dilation_angle_rad < 0.0 || dilation_angle_rad > friction_angle_rad {
                    return Err(MatrError::OutOfRange {
                        name: "dilation_angle_rad",
                        value: dilation_angle_rad,
                        expected: "0.0 <= psi <= phi",
                    });
                }
                Ok(())
            }
        }
    }
}

/// Single term in an Ogden hyperelastic strain-energy series.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OgdenTerm {
    /// Shear-like modulus coefficient `mu_i` in Pascals.
    pub mu_pa: f64,
    /// Stretch exponent `alpha_i`.
    pub alpha: f64,
}

/// Hyperelastic strain-energy laws for elastomers and soft solids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HyperelasticLaw {
    /// Compressible Neo-Hookean model.
    NeoHookean {
        /// Initial shear modulus `mu` in Pascals (`> 0`).
        mu_pa: f64,
        /// Initial bulk modulus `K` in Pascals (`> 0`).
        bulk_modulus_pa: f64,
    },
    /// Compressible two-parameter Mooney-Rivlin model.
    MooneyRivlin {
        /// First invariant coefficient `C10` in Pascals.
        c10_pa: f64,
        /// Second invariant coefficient `C01` in Pascals.
        c01_pa: f64,
        /// Initial bulk modulus `K` in Pascals (`> 0`).
        bulk_modulus_pa: f64,
    },
    /// Compressible N-term Ogden model.
    Ogden {
        /// Series terms `(mu_i, alpha_i)`.
        terms: Vec<OgdenTerm>,
        /// Initial bulk modulus `K` in Pascals (`> 0`).
        bulk_modulus_pa: f64,
    },
}

impl HyperelasticLaw {
    /// Validates stability and parameter ranges of the hyperelastic law.
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::NeoHookean {
                mu_pa,
                bulk_modulus_pa,
            } => {
                check_positive("mu_pa", *mu_pa)?;
                check_positive("bulk_modulus_pa", *bulk_modulus_pa)?;
                Ok(())
            }
            Self::MooneyRivlin {
                c10_pa,
                c01_pa,
                bulk_modulus_pa,
            } => {
                check_finite("c10_pa", *c10_pa)?;
                check_finite("c01_pa", *c01_pa)?;
                check_positive("bulk_modulus_pa", *bulk_modulus_pa)?;
                if *c10_pa + *c01_pa <= 0.0 {
                    return Err(MatrError::InvalidSpecification {
                        reason: "Mooney-Rivlin requires c10_pa + c01_pa > 0".to_owned(),
                    });
                }
                Ok(())
            }
            Self::Ogden {
                terms,
                bulk_modulus_pa,
            } => {
                check_positive("bulk_modulus_pa", *bulk_modulus_pa)?;
                if terms.is_empty() {
                    return Err(MatrError::InvalidSpecification {
                        reason: "Ogden model requires at least one term".to_owned(),
                    });
                }
                let mut mu_sum = 0.0;
                for term in terms {
                    check_finite("ogden.mu_pa", term.mu_pa)?;
                    check_finite("ogden.alpha", term.alpha)?;
                    mu_sum += term.mu_pa * term.alpha;
                }
                if mu_sum <= 0.0 {
                    return Err(MatrError::InvalidSpecification {
                        reason: "Ogden initial shear modulus sum(mu_i * alpha_i) / 2 must be > 0"
                            .to_owned(),
                    });
                }
                Ok(())
            }
        }
    }
}

/// Strength and fatigue failure criteria.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FailureCriterion {
    /// Isotropic von Mises yield and ultimate strength.
    VonMises {
        /// Yield strength in Pascals (`> 0`).
        yield_strength_pa: f64,
        /// Ultimate tensile strength in Pascals (`>= yield_strength_pa`).
        ultimate_strength_pa: f64,
    },
    /// Tsai-Wu quadratic orthotropic failure envelope.
    TsaiWu {
        /// Tensile strength along X in Pascals (`> 0`).
        xt_pa: f64,
        /// Compressive strength magnitude along X in Pascals (`> 0`).
        xc_pa: f64,
        /// Tensile strength along Y in Pascals (`> 0`).
        yt_pa: f64,
        /// Compressive strength magnitude along Y in Pascals (`> 0`).
        yc_pa: f64,
        /// Tensile strength along Z in Pascals (`> 0`).
        zt_pa: f64,
        /// Compressive strength magnitude along Z in Pascals (`> 0`).
        zc_pa: f64,
        /// Shear strength `S_xy` in Pascals (`> 0`).
        s_xy_pa: f64,
        /// Shear strength `S_yz` in Pascals (`> 0`).
        s_yz_pa: f64,
        /// Shear strength `S_xz` in Pascals (`> 0`).
        s_xz_pa: f64,
    },
    /// Hashin fiber/matrix failure criterion for unidirectional composites.
    Hashin {
        /// Longitudinal tensile strength in Pascals (`> 0`).
        xt_pa: f64,
        /// Longitudinal compressive strength magnitude in Pascals (`> 0`).
        xc_pa: f64,
        /// Transverse tensile strength in Pascals (`> 0`).
        yt_pa: f64,
        /// Transverse compressive strength magnitude in Pascals (`> 0`).
        yc_pa: f64,
        /// Longitudinal shear strength in Pascals (`> 0`).
        s_l_pa: f64,
        /// Transverse shear strength in Pascals (`> 0`).
        s_t_pa: f64,
    },
    /// Basquin S-N high-cycle fatigue curve.
    FatigueSN {
        /// Endurance limit in Pascals (`> 0`).
        endurance_limit_pa: f64,
        /// Fatigue strength coefficient `sigma_f'` in Pascals (`> 0`).
        fatigue_strength_coeff_pa: f64,
        /// Basquin exponent `b` (`< 0`).
        basquin_exponent: f64,
        /// Endurance knee cycle count (`> 0`).
        knee_cycles: f64,
    },
}

impl FailureCriterion {
    /// Validates strength and fatigue parameters.
    pub fn validate(&self) -> Result<()> {
        match *self {
            Self::VonMises {
                yield_strength_pa,
                ultimate_strength_pa,
            } => {
                check_positive("yield_strength_pa", yield_strength_pa)?;
                check_positive("ultimate_strength_pa", ultimate_strength_pa)?;
                if ultimate_strength_pa < yield_strength_pa {
                    return Err(MatrError::InvalidSpecification {
                        reason: "ultimate_strength_pa must be >= yield_strength_pa".to_owned(),
                    });
                }
                Ok(())
            }
            Self::TsaiWu {
                xt_pa,
                xc_pa,
                yt_pa,
                yc_pa,
                zt_pa,
                zc_pa,
                s_xy_pa,
                s_yz_pa,
                s_xz_pa,
            } => {
                check_positive("xt_pa", xt_pa)?;
                check_positive("xc_pa", xc_pa)?;
                check_positive("yt_pa", yt_pa)?;
                check_positive("yc_pa", yc_pa)?;
                check_positive("zt_pa", zt_pa)?;
                check_positive("zc_pa", zc_pa)?;
                check_positive("s_xy_pa", s_xy_pa)?;
                check_positive("s_yz_pa", s_yz_pa)?;
                check_positive("s_xz_pa", s_xz_pa)?;
                Ok(())
            }
            Self::Hashin {
                xt_pa,
                xc_pa,
                yt_pa,
                yc_pa,
                s_l_pa,
                s_t_pa,
            } => {
                check_positive("xt_pa", xt_pa)?;
                check_positive("xc_pa", xc_pa)?;
                check_positive("yt_pa", yt_pa)?;
                check_positive("yc_pa", yc_pa)?;
                check_positive("s_l_pa", s_l_pa)?;
                check_positive("s_t_pa", s_t_pa)?;
                Ok(())
            }
            Self::FatigueSN {
                endurance_limit_pa,
                fatigue_strength_coeff_pa,
                basquin_exponent,
                knee_cycles,
            } => {
                check_positive("endurance_limit_pa", endurance_limit_pa)?;
                check_positive("fatigue_strength_coeff_pa", fatigue_strength_coeff_pa)?;
                check_finite("basquin_exponent", basquin_exponent)?;
                if basquin_exponent >= 0.0 {
                    return Err(MatrError::OutOfRange {
                        name: "basquin_exponent",
                        value: basquin_exponent,
                        expected: "< 0",
                    });
                }
                check_positive("knee_cycles", knee_cycles)?;
                Ok(())
            }
        }
    }
}

/// Thermal transport and expansion properties of a solid.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ThermalProperties {
    /// Thermal conductivity in `W/(m*K)` (`> 0`).
    pub conductivity_w_mk: f64,
    /// Specific heat capacity at constant pressure in `J/(kg*K)` (`> 0`).
    pub specific_heat_j_kgk: f64,
    /// Linear coefficient of thermal expansion in `1/K`.
    pub thermal_expansion_1_k: f64,
    /// Maximum continuous service temperature in Kelvin (`> 0`).
    pub max_service_temp_k: f64,
}

impl ThermalProperties {
    /// Validates thermal properties.
    pub fn validate(&self) -> Result<()> {
        check_positive("conductivity_w_mk", self.conductivity_w_mk)?;
        check_positive("specific_heat_j_kgk", self.specific_heat_j_kgk)?;
        check_finite("thermal_expansion_1_k", self.thermal_expansion_1_k)?;
        check_positive("max_service_temp_k", self.max_service_temp_k)?;
        Ok(())
    }
}

/// Optional AEC/BIM architectural, structural, and sustainability properties.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AecProperties {
    /// Concrete strength grade designation (e.g. `C30/37`).
    pub concrete_grade: Option<String>,
    /// Structural timber strength class (e.g. `C24`).
    pub timber_class: Option<String>,
    /// Thermal transmittance U-value in `W/(m^2*K)` (`> 0` when present).
    pub u_value_w_m2k: Option<f64>,
    /// Solar heat gain coefficient in `[0.0, 1.0]`.
    pub shgc: Option<f64>,
    /// Cradle-to-gate embodied carbon in `kg CO2e / kg` (`>= 0`).
    pub embodied_carbon_kg_co2e_per_kg: f64,
}

impl AecProperties {
    /// Validates AEC/BIM properties.
    pub fn validate(&self) -> Result<()> {
        if let Some(u) = self.u_value_w_m2k {
            check_positive("u_value_w_m2k", u)?;
        }
        if let Some(shgc) = self.shgc {
            check_unit_range("shgc", shgc)?;
        }
        check_non_negative(
            "embodied_carbon_kg_co2e_per_kg",
            self.embodied_carbon_kg_co2e_per_kg,
        )?;
        Ok(())
    }
}

/// Kienzle cutting-force and CAM machinability parameters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MachinabilitySpec {
    /// Kienzle specific cutting force `kc1.1` in Pascals (`> 0`).
    pub kc1_1_pa: f64,
    /// Kienzle chip-thickness exponent `mc` (`0.0 <= mc < 1.0`).
    pub mc: f64,
    /// Recommended surface cutting speed `vc` in `m/min` (`> 0`).
    pub vc_m_min: f64,
}

impl MachinabilitySpec {
    /// Validates machinability parameters.
    pub fn validate(&self) -> Result<()> {
        check_positive("kc1_1_pa", self.kc1_1_pa)?;
        check_finite("mc", self.mc)?;
        if !(0.0..1.0).contains(&self.mc) {
            return Err(MatrError::OutOfRange {
                name: "mc",
                value: self.mc,
                expected: "0.0 <= mc < 1.0",
            });
        }
        check_positive("vc_m_min", self.vc_m_min)?;
        Ok(())
    }
}

const fn default_ior() -> f32 {
    1.5
}

const fn default_clearcoat_roughness() -> f32 {
    0.1
}

/// Physically based rendering (PBR) surface appearance parameters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PbrAppearance {
    /// Linear sRGB base albedo in `[0.0, 1.0]^3`.
    pub base_color_rgb: [f32; 3],
    /// Metallic factor in `[0.0, 1.0]`.
    pub metallic: f32,
    /// Surface roughness factor in `[0.0, 1.0]`.
    pub roughness: f32,
    /// Index of refraction in `[1.0, 4.0]` (default `1.5`).
    #[serde(default = "default_ior")]
    pub ior: f32,
    /// Dielectric transmission weight in `[0.0, 1.0]` (default `0.0`).
    #[serde(default)]
    pub transmission: f32,
    /// Clearcoat layer weight in `[0.0, 1.0]` (default `0.0`).
    #[serde(default)]
    pub clearcoat: f32,
    /// Clearcoat microfacet roughness in `[0.0, 1.0]` (default `0.1`).
    #[serde(default = "default_clearcoat_roughness")]
    pub clearcoat_roughness: f32,
    /// Brushed or anisotropic highlight strength in `[-1.0, 1.0]` (default `0.0`).
    #[serde(default)]
    pub anisotropy: f32,
}

impl Default for PbrAppearance {
    fn default() -> Self {
        Self {
            base_color_rgb: [0.8, 0.8, 0.8],
            metallic: 0.0,
            roughness: 0.5,
            ior: default_ior(),
            transmission: 0.0,
            clearcoat: 0.0,
            clearcoat_roughness: default_clearcoat_roughness(),
            anisotropy: 0.0,
        }
    }
}

impl PbrAppearance {
    /// Computes the Schlick normal-incidence dielectric reflectance `F0 = ((ior - 1) / (ior + 1))^2`.
    ///
    /// Assumes `ior` is validated in `[1.0, 4.0]`. Non-finite `ior` yields `NaN`.
    pub fn dielectric_f0(&self) -> f32 {
        ((self.ior - 1.0) / (self.ior + 1.0)).powi(2)
    }

    /// Validates PBR channel and optical parameter bounds.
    pub fn validate(&self) -> Result<()> {
        for &c in &self.base_color_rgb {
            check_unit_range("base_color_rgb", f64::from(c))?;
        }
        check_unit_range("metallic", f64::from(self.metallic))?;
        check_unit_range("roughness", f64::from(self.roughness))?;
        let ior = f64::from(self.ior);
        check_finite("ior", ior)?;
        if !(1.0..=4.0).contains(&ior) {
            return Err(MatrError::OutOfRange {
                name: "ior",
                value: ior,
                expected: "1.0..=4.0",
            });
        }
        check_unit_range("transmission", f64::from(self.transmission))?;
        check_unit_range("clearcoat", f64::from(self.clearcoat))?;
        check_unit_range("clearcoat_roughness", f64::from(self.clearcoat_roughness))?;
        let anisotropy = f64::from(self.anisotropy);
        check_finite("anisotropy", anisotropy)?;
        if !(-1.0..=1.0).contains(&anisotropy) {
            return Err(MatrError::OutOfRange {
                name: "anisotropy",
                value: anisotropy,
                expected: "-1.0..=1.0",
            });
        }
        Ok(())
    }
}

/// Complete engineering solid material definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolidMaterial {
    /// Canonical lowercase identifier.
    pub id: MaterialId,
    /// Human-readable material name.
    pub name: String,
    /// Material classification.
    pub category: MaterialCategory,
    /// Mass density in `kg/m^3` (`> 0`).
    pub density_kg_m3: f64,
    /// Linear elastic constitutive law.
    pub elastic: ElasticLaw,
    /// Optional plasticity law.
    pub plastic: Option<PlasticLaw>,
    /// Optional hyperelastic law.
    pub hyperelastic: Option<HyperelasticLaw>,
    /// Optional failure or fatigue criterion.
    pub failure: Option<FailureCriterion>,
    /// Thermal transport and expansion properties.
    pub thermal: ThermalProperties,
    /// Optional additive manufacturing specification.
    pub print_spec: Option<PrintProcessSpec>,
    /// Optional AEC/BIM properties.
    pub aec: Option<AecProperties>,
    /// Optional CAM machinability specification.
    pub machinability: Option<MachinabilitySpec>,
    /// PBR visual appearance.
    pub appearance: PbrAppearance,
}

impl SolidMaterial {
    /// Validates the material identifier, density, constitutive laws, and optional specs.
    pub fn validate(&self) -> Result<()> {
        self.id.validate()?;
        if self.name.trim().is_empty() {
            return Err(MatrError::InvalidSpecification {
                reason: format!("material `{}` name must not be empty", self.id),
            });
        }
        check_positive("density_kg_m3", self.density_kg_m3)?;
        self.elastic.validate_positive_definite()?;
        if let Some(ref plastic) = self.plastic {
            plastic.validate()?;
        }
        if let Some(ref hyper) = self.hyperelastic {
            hyper.validate()?;
        }
        if let Some(ref failure) = self.failure {
            failure.validate()?;
        }
        self.thermal.validate()?;
        if let Some(ref print_spec) = self.print_spec {
            print_spec.validate()?;
        }
        if let Some(ref aec) = self.aec {
            aec.validate()?;
        }
        if let Some(ref mach) = self.machinability {
            mach.validate()?;
        }
        self.appearance.validate()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbr_appearance_default_and_dielectric_f0() -> Result<()> {
        let default = PbrAppearance::default();
        default.validate()?;
        assert_eq!(default.base_color_rgb, [0.8, 0.8, 0.8]);
        assert_eq!(default.metallic, 0.0);
        assert_eq!(default.roughness, 0.5);
        assert_eq!(default.ior, 1.5);
        assert_eq!(default.transmission, 0.0);
        assert_eq!(default.clearcoat, 0.0);
        assert_eq!(default.clearcoat_roughness, 0.1);
        assert_eq!(default.anisotropy, 0.0);

        assert!((default.dielectric_f0() - 0.04).abs() < 1e-6);

        let air = PbrAppearance {
            ior: 1.0,
            ..PbrAppearance::default()
        };
        air.validate()?;
        assert_eq!(air.dielectric_f0(), 0.0);
        Ok(())
    }

    #[test]
    fn pbr_appearance_validate_rejects_out_of_range_and_nan() {
        let cases = [
            PbrAppearance {
                base_color_rgb: [-0.01, 0.5, 0.5],
                ..PbrAppearance::default()
            },
            PbrAppearance {
                base_color_rgb: [0.5, 1.01, 0.5],
                ..PbrAppearance::default()
            },
            PbrAppearance {
                metallic: -0.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                metallic: 1.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                roughness: -0.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                roughness: 1.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                ior: 0.99,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                ior: 4.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                transmission: -0.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                transmission: 1.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                clearcoat: -0.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                clearcoat: 1.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                clearcoat_roughness: -0.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                clearcoat_roughness: 1.05,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                anisotropy: 1.01,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                anisotropy: -1.01,
                ..PbrAppearance::default()
            },
        ];
        for appearance in cases {
            assert!(matches!(
                appearance.validate(),
                Err(MatrError::OutOfRange { .. })
            ));
        }

        let non_finite_cases = [
            PbrAppearance {
                base_color_rgb: [f32::NAN, 0.5, 0.5],
                ..PbrAppearance::default()
            },
            PbrAppearance {
                base_color_rgb: [0.5, 0.5, f32::INFINITY],
                ..PbrAppearance::default()
            },
            PbrAppearance {
                metallic: f32::NAN,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                roughness: f32::NEG_INFINITY,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                ior: f32::NAN,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                ior: f32::INFINITY,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                ior: f32::NEG_INFINITY,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                transmission: f32::NAN,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                transmission: f32::INFINITY,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                clearcoat: f32::NAN,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                clearcoat_roughness: f32::NAN,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                anisotropy: f32::NAN,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                anisotropy: f32::INFINITY,
                ..PbrAppearance::default()
            },
            PbrAppearance {
                anisotropy: f32::NEG_INFINITY,
                ..PbrAppearance::default()
            },
        ];
        for appearance in non_finite_cases {
            assert!(matches!(
                appearance.validate(),
                Err(MatrError::NonFiniteParameter { .. })
            ));
        }
    }

    #[cfg(feature = "json")]
    #[test]
    fn pbr_appearance_serde_legacy_three_field_defaults()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let legacy_json = r#"{"base_color_rgb":[0.8,0.82,0.85],"metallic":0.95,"roughness":0.28}"#;
        let parsed: PbrAppearance = serde_json::from_str(legacy_json)?;
        parsed.validate()?;
        assert_eq!(parsed.base_color_rgb, [0.8, 0.82, 0.85]);
        assert_eq!(parsed.metallic, 0.95);
        assert_eq!(parsed.roughness, 0.28);
        assert_eq!(parsed.ior, 1.5);
        assert_eq!(parsed.transmission, 0.0);
        assert_eq!(parsed.clearcoat, 0.0);
        assert_eq!(parsed.clearcoat_roughness, 0.1);
        assert_eq!(parsed.anisotropy, 0.0);
        Ok(())
    }
}
