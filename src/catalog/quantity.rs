//! Physical dimensions, engineering quantity kinds, SI unit conversion, and mathematical intervals.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::catalog::error::{CatalogError, CatalogResult};

const BASE_SYMBOLS: [&str; 7] = ["m", "kg", "s", "A", "K", "mol", "cd"];

/// Seven-component SI base dimension exponent vector `[m, kg, s, A, K, mol, cd]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Dimension(pub [i8; 7]);

impl Dimension {
    /// Dimensionless quantity (`1`).
    pub const DIMENSIONLESS: Self = Self([0, 0, 0, 0, 0, 0, 0]);
    /// Length (`m`).
    pub const LENGTH: Self = Self([1, 0, 0, 0, 0, 0, 0]);
    /// Mass (`kg`).
    pub const MASS: Self = Self([0, 1, 0, 0, 0, 0, 0]);
    /// Time (`s`).
    pub const TIME: Self = Self([0, 0, 1, 0, 0, 0, 0]);
    /// Thermodynamic temperature or temperature difference (`K`).
    pub const TEMPERATURE: Self = Self([0, 0, 0, 0, 1, 0, 0]);
    /// Stress, pressure, or elastic modulus (`Pa = kg/(m*s^2)`).
    pub const STRESS: Self = Self([-1, 1, -2, 0, 0, 0, 0]);
    /// Mass density (`kg/m^3`).
    pub const DENSITY: Self = Self([-3, 1, 0, 0, 0, 0, 0]);
    /// Thermal conductivity (`W/(m*K) = kg*m/(s^3*K)`).
    pub const THERMAL_CONDUCTIVITY: Self = Self([1, 1, -3, 0, -1, 0, 0]);
    /// Specific heat capacity (`J/(kg*K) = m^2/(s^2*K)`).
    pub const SPECIFIC_HEAT: Self = Self([2, 0, -2, 0, -1, 0, 0]);
    /// Linear thermal expansion coefficient (`1/K`).
    pub const THERMAL_EXPANSION: Self = Self([0, 0, 0, 0, -1, 0, 0]);
    /// Dynamic viscosity (`Pa*s = kg/(m*s)`).
    pub const DYNAMIC_VISCOSITY: Self = Self([-1, 1, -1, 0, 0, 0, 0]);
    /// Kinematic viscosity (`m^2/s`).
    pub const KINEMATIC_VISCOSITY: Self = Self([2, 0, -1, 0, 0, 0, 0]);
    /// Energy or work (`J = kg*m^2/s^2`).
    pub const ENERGY: Self = Self([2, 1, -2, 0, 0, 0, 0]);

    /// Constructs a dimension from `[m, kg, s, A, K, mol, cd]` exponents.
    pub const fn new(exponents: [i8; 7]) -> Self {
        Self(exponents)
    }

    /// Returns the `[m, kg, s, A, K, mol, cd]` exponent array.
    pub const fn exponents(&self) -> [i8; 7] {
        self.0
    }

    /// Multiplies two dimensions by adding their base exponents with overflow checking.
    pub fn checked_mul(self, rhs: Self) -> CatalogResult<Self> {
        let mut out = [0i8; 7];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.0[i]
                .checked_add(rhs.0[i])
                .ok_or_else(|| CatalogError::InvalidUnit {
                    symbol: format!("{self} * {rhs}"),
                    reason: "dimension exponent overflow".to_owned(),
                })?;
        }
        Ok(Self(out))
    }

    /// Divides two dimensions by subtracting their base exponents with overflow checking.
    pub fn checked_div(self, rhs: Self) -> CatalogResult<Self> {
        let mut out = [0i8; 7];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.0[i]
                .checked_sub(rhs.0[i])
                .ok_or_else(|| CatalogError::InvalidUnit {
                    symbol: format!("{self} / {rhs}"),
                    reason: "dimension exponent overflow".to_owned(),
                })?;
        }
        Ok(Self(out))
    }

    /// Raises this dimension to an integer power with overflow checking.
    pub fn checked_pow(self, exp: i8) -> CatalogResult<Self> {
        let mut out = [0i8; 7];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.0[i]
                .checked_mul(exp)
                .ok_or_else(|| CatalogError::InvalidUnit {
                    symbol: format!("({self})^{exp}"),
                    reason: "dimension exponent overflow".to_owned(),
                })?;
        }
        Ok(Self(out))
    }
}

impl fmt::Display for Dimension {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut wrote_any = false;
        for (sym, exp) in BASE_SYMBOLS.iter().zip(self.0.iter()) {
            if *exp == 0 {
                continue;
            }
            if wrote_any {
                f.write_str("*")?;
            }
            wrote_any = true;
            if *exp == 1 {
                f.write_str(sym)?;
            } else {
                write!(f, "{sym}^{exp}")?;
            }
        }
        if !wrote_any {
            f.write_str("1")?;
        }
        Ok(())
    }
}

/// Semantic engineering quantity kind distinguishing quantities that share an SI dimension.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum QuantityKind {
    /// Cylinder compressive strength (e.g. `f_c'` or `f_ck` on 150x300 mm cylinder).
    CompressiveStrengthCylinder,
    /// Cube compressive strength (e.g. `f_ck,cube` on 150 mm cube).
    CompressiveStrengthCube,
    /// Thermodynamic absolute temperature (affine conversions allowed, `< 0 K` rejected).
    AbsoluteTemperature,
    /// Temperature interval or difference (linear scale only, negative differences allowed).
    TemperatureDifference,
    /// Mechanical engineering or logarithmic strain (`1` or `%`).
    Strain,
    /// Poisson's ratio (`1`).
    PoissonRatio,
    /// Static or kinetic coefficient of friction (`1`).
    FrictionCoefficient,
    /// Yield strength (`R_eH` or `R_p0.2`).
    YieldStrength,
    /// Ultimate tensile strength (`R_m`).
    TensileStrength,
    /// Young's elastic modulus (`E`).
    ElasticModulus,
    /// Shear modulus (`G`).
    ShearModulus,
    /// Bulk modulus (`K`).
    BulkModulus,
    /// Hydrostatic or operating pressure (`P`).
    Pressure,
    /// Mass density (`rho`).
    Density,
    /// Plate, wall, or section thickness (`t`).
    Thickness,
    /// Bar, rod, pipe, or cylinder diameter (`d`).
    Diameter,
    /// Thermal conductivity (`k`).
    ThermalConductivity,
    /// Specific heat capacity at constant pressure (`c_p`).
    SpecificHeat,
    /// Linear coefficient of thermal expansion (`alpha`).
    ThermalExpansion,
    /// Dynamic (absolute) viscosity (`mu`).
    DynamicViscosity,
    /// Kinematic viscosity (`nu = mu / rho`).
    KinematicViscosity,
    /// Energy or absorbed impact work (e.g. Charpy V-notch `KV`).
    Energy,
    /// Time duration or reference curing age (`s`, `days`).
    Duration,
    /// Cradle-to-gate embodied carbon intensity (`kg CO2e / kg`).
    EmbodiedCarbon,
    /// Dimensionless mass or moisture fraction (`1`, `%`).
    MassFraction,
    /// Custom domain quantity kind with an explicit SI dimension.
    Custom {
        /// Human-readable quantity name.
        name: String,
        /// Physical SI dimension.
        dimension: Dimension,
    },
}

impl QuantityKind {
    /// Returns the SI base dimension required for this quantity kind.
    pub fn dimension(&self) -> Dimension {
        match self {
            Self::CompressiveStrengthCylinder
            | Self::CompressiveStrengthCube
            | Self::YieldStrength
            | Self::TensileStrength
            | Self::ElasticModulus
            | Self::ShearModulus
            | Self::BulkModulus
            | Self::Pressure => Dimension::STRESS,
            Self::AbsoluteTemperature | Self::TemperatureDifference => Dimension::TEMPERATURE,
            Self::Strain
            | Self::PoissonRatio
            | Self::FrictionCoefficient
            | Self::EmbodiedCarbon
            | Self::MassFraction => Dimension::DIMENSIONLESS,
            Self::Density => Dimension::DENSITY,
            Self::Thickness | Self::Diameter => Dimension::LENGTH,
            Self::ThermalConductivity => Dimension::THERMAL_CONDUCTIVITY,
            Self::SpecificHeat => Dimension::SPECIFIC_HEAT,
            Self::ThermalExpansion => Dimension::THERMAL_EXPANSION,
            Self::DynamicViscosity => Dimension::DYNAMIC_VISCOSITY,
            Self::KinematicViscosity => Dimension::KINEMATIC_VISCOSITY,
            Self::Energy => Dimension::ENERGY,
            Self::Duration => Dimension::TIME,
            Self::Custom { dimension, .. } => *dimension,
        }
    }
}

/// Unit definition specifying how to convert values to and from SI base/coherent units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitSpec {
    /// Canonical unit symbol (e.g. `MPa`, `degC`, `deltaC`).
    pub symbol: Cow<'static, str>,
    /// Physical SI dimension.
    pub dimension: Dimension,
    /// Multiplicative factor applied before `offset_to_si` when converting to SI.
    pub scale_to_si: f64,
    /// Additive offset in SI units applied when converting to SI (`si = value * scale + offset`).
    pub offset_to_si: f64,
    /// Whether this unit has an affine zero offset (e.g. `degC`, `degF`).
    pub is_affine: bool,
}

impl UnitSpec {
    /// Looks up a built-in engineering unit specification by canonical symbol.
    pub fn from_symbol(symbol: &str) -> CatalogResult<Self> {
        let (canonical, dim, scale, offset, affine) = match symbol {
            "m" => ("m", Dimension::LENGTH, 1.0, 0.0, false),
            "mm" => ("mm", Dimension::LENGTH, 1e-3, 0.0, false),
            "in" => ("in", Dimension::LENGTH, 0.0254, 0.0, false),
            "ft" => ("ft", Dimension::LENGTH, 0.3048, 0.0, false),
            "Pa" => ("Pa", Dimension::STRESS, 1.0, 0.0, false),
            "kPa" => ("kPa", Dimension::STRESS, 1e3, 0.0, false),
            "MPa" => ("MPa", Dimension::STRESS, 1e6, 0.0, false),
            "GPa" => ("GPa", Dimension::STRESS, 1e9, 0.0, false),
            "psi" => ("psi", Dimension::STRESS, 6_894.757_293_168_361, 0.0, false),
            "ksi" => ("ksi", Dimension::STRESS, 6_894_757.293_168_361, 0.0, false),
            "kg/m3" => ("kg/m3", Dimension::DENSITY, 1.0, 0.0, false),
            "g/cm3" => ("g/cm3", Dimension::DENSITY, 1_000.0, 0.0, false),
            "lb/ft3" => (
                "lb/ft3",
                Dimension::DENSITY,
                16.018_463_373_960_138,
                0.0,
                false,
            ),
            "K" => ("K", Dimension::TEMPERATURE, 1.0, 0.0, false),
            "degC" => ("degC", Dimension::TEMPERATURE, 1.0, 273.15, true),
            "degF" => (
                "degF",
                Dimension::TEMPERATURE,
                5.0 / 9.0,
                459.67 * (5.0 / 9.0),
                true,
            ),
            "deltaK" => ("deltaK", Dimension::TEMPERATURE, 1.0, 0.0, false),
            "deltaC" => ("deltaC", Dimension::TEMPERATURE, 1.0, 0.0, false),
            "deltaF" => ("deltaF", Dimension::TEMPERATURE, 5.0 / 9.0, 0.0, false),
            "W/(m*K)" => ("W/(m*K)", Dimension::THERMAL_CONDUCTIVITY, 1.0, 0.0, false),
            "J/(kg*K)" => ("J/(kg*K)", Dimension::SPECIFIC_HEAT, 1.0, 0.0, false),
            "1/K" => ("1/K", Dimension::THERMAL_EXPANSION, 1.0, 0.0, false),
            "Pa*s" => ("Pa*s", Dimension::DYNAMIC_VISCOSITY, 1.0, 0.0, false),
            "mPa*s" => ("mPa*s", Dimension::DYNAMIC_VISCOSITY, 1e-3, 0.0, false),
            "mm2/s" => ("mm2/s", Dimension::KINEMATIC_VISCOSITY, 1e-6, 0.0, false),
            "J" => ("J", Dimension::ENERGY, 1.0, 0.0, false),
            "s" => ("s", Dimension::TIME, 1.0, 0.0, false),
            "days" => ("days", Dimension::TIME, 86_400.0, 0.0, false),
            "1" => ("1", Dimension::DIMENSIONLESS, 1.0, 0.0, false),
            "%" => ("%", Dimension::DIMENSIONLESS, 0.01, 0.0, false),
            _ => {
                return Err(CatalogError::InvalidUnit {
                    symbol: symbol.to_owned(),
                    reason: "unknown unit symbol".to_owned(),
                });
            }
        };

        Ok(Self {
            symbol: Cow::Borrowed(canonical),
            dimension: dim,
            scale_to_si: scale,
            offset_to_si: offset,
            is_affine: affine,
        })
    }

    /// Returns `true` when this unit represents an absolute temperature scale (`K`, `degC`, `degF`).
    pub fn is_absolute_temperature(&self) -> bool {
        self.dimension == Dimension::TEMPERATURE && (self.is_affine || self.symbol.as_ref() == "K")
    }

    /// Checks that this unit's dimension and temperature-scale semantics match `kind`.
    pub fn check_quantity(&self, kind: &QuantityKind) -> CatalogResult<()> {
        let expected_dim = kind.dimension();
        if self.dimension != expected_dim {
            return Err(CatalogError::DimensionMismatch {
                expected: expected_dim.to_string(),
                actual: self.dimension.to_string(),
            });
        }
        if matches!(kind, QuantityKind::TemperatureDifference) && self.is_absolute_temperature() {
            return Err(CatalogError::InvalidUnit {
                symbol: self.symbol.as_ref().to_owned(),
                reason: "absolute temperature unit cannot represent a temperature difference"
                    .to_owned(),
            });
        }
        if matches!(kind, QuantityKind::AbsoluteTemperature) && !self.is_absolute_temperature() {
            return Err(CatalogError::InvalidUnit {
                symbol: self.symbol.as_ref().to_owned(),
                reason: "temperature difference unit cannot represent an absolute temperature"
                    .to_owned(),
            });
        }
        Ok(())
    }

    /// Converts `value` in this unit to SI, rejecting non-finite numbers and `< 0.0 K`.
    pub fn to_si(&self, value: f64) -> CatalogResult<f64> {
        self.validate_spec()?;
        if !value.is_finite() {
            return Err(CatalogError::InvalidUnit {
                symbol: self.symbol.as_ref().to_owned(),
                reason: format!("value must be finite, got {value}"),
            });
        }
        let si = value * self.scale_to_si + self.offset_to_si;
        if !si.is_finite() {
            return Err(CatalogError::InvalidUnit {
                symbol: self.symbol.as_ref().to_owned(),
                reason: "converted SI value is not finite".to_owned(),
            });
        }
        if self.is_absolute_temperature() && si < 0.0 {
            return Err(CatalogError::InvalidTemperature {
                value_k: si,
                reason: "absolute temperature must be >= 0.0 K".to_owned(),
            });
        }
        Ok(si)
    }

    /// Converts `si_value` into this unit, rejecting non-finite numbers and `< 0.0 K`.
    pub fn from_si(&self, si_value: f64) -> CatalogResult<f64> {
        self.validate_spec()?;
        if !si_value.is_finite() {
            return Err(CatalogError::InvalidUnit {
                symbol: self.symbol.as_ref().to_owned(),
                reason: format!("SI value must be finite, got {si_value}"),
            });
        }
        if self.is_absolute_temperature() && si_value < 0.0 {
            return Err(CatalogError::InvalidTemperature {
                value_k: si_value,
                reason: "absolute temperature must be >= 0.0 K".to_owned(),
            });
        }
        let out = (si_value - self.offset_to_si) / self.scale_to_si;
        if !out.is_finite() {
            return Err(CatalogError::InvalidUnit {
                symbol: self.symbol.as_ref().to_owned(),
                reason: "converted unit value is not finite".to_owned(),
            });
        }
        Ok(out)
    }

    fn validate_spec(&self) -> CatalogResult<()> {
        if self.symbol.trim().is_empty() {
            return Err(CatalogError::InvalidUnit {
                symbol: self.symbol.as_ref().to_owned(),
                reason: "unit symbol must not be empty".to_owned(),
            });
        }
        if !self.scale_to_si.is_finite() || self.scale_to_si <= 0.0 {
            return Err(CatalogError::InvalidUnit {
                symbol: self.symbol.as_ref().to_owned(),
                reason: format!(
                    "scale_to_si must be finite and > 0, got {}",
                    self.scale_to_si
                ),
            });
        }
        if !self.offset_to_si.is_finite() {
            return Err(CatalogError::InvalidUnit {
                symbol: self.symbol.as_ref().to_owned(),
                reason: format!("offset_to_si must be finite, got {}", self.offset_to_si),
            });
        }
        Ok(())
    }
}

/// Scalar physical value storing both the canonical SI representation and source unit provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitValue {
    /// Canonical value in coherent SI units.
    pub si_value: f64,
    /// Original numeric value as published in the source.
    pub original_value: f64,
    /// Symbol of `original_value`'s unit.
    pub original_unit: String,
    /// Optional significant/decimal precision reported by the source.
    pub precision_digits: Option<u8>,
}

impl UnitValue {
    /// Converts `original_value` from `unit` to SI and constructs a validated `UnitValue`.
    pub fn from_unit(
        original_value: f64,
        unit: &UnitSpec,
        precision_digits: Option<u8>,
    ) -> CatalogResult<Self> {
        let si_value = unit.to_si(original_value)?;
        Ok(Self {
            si_value,
            original_value,
            original_unit: unit.symbol.as_ref().to_owned(),
            precision_digits,
        })
    }

    /// Converts this value into `target` unit if the SI dimensions match, preserving `precision_digits`.
    pub fn to_unit(&self, target: &UnitSpec) -> CatalogResult<Self> {
        let source = self.validate_with_unit()?;
        if source.dimension != target.dimension {
            return Err(CatalogError::DimensionMismatch {
                expected: source.dimension.to_string(),
                actual: target.dimension.to_string(),
            });
        }
        if source.dimension == Dimension::TEMPERATURE
            && source.is_absolute_temperature() != target.is_absolute_temperature()
        {
            return Err(CatalogError::InvalidUnit {
                symbol: target.symbol.as_ref().to_owned(),
                reason: format!(
                    "cannot convert between absolute temperature (`{}`) and temperature difference (`{}`)",
                    self.original_unit, target.symbol
                ),
            });
        }
        let converted = target.from_si(self.si_value)?;
        Ok(Self {
            si_value: self.si_value,
            original_value: converted,
            original_unit: target.symbol.as_ref().to_owned(),
            precision_digits: self.precision_digits,
        })
    }

    /// Validates finite values, unit lookup, temperature lower bounds, and SI consistency.
    pub fn validate(&self) -> CatalogResult<()> {
        self.validate_dimension().map(|_| ())
    }

    pub(crate) fn validate_dimension(&self) -> CatalogResult<Dimension> {
        self.validate_with_unit().map(|unit| unit.dimension)
    }

    fn validate_with_unit(&self) -> CatalogResult<UnitSpec> {
        if !self.si_value.is_finite() || !self.original_value.is_finite() {
            return Err(CatalogError::InvalidUnit {
                symbol: self.original_unit.clone(),
                reason: "UnitValue numeric fields must be finite".to_owned(),
            });
        }
        let unit = UnitSpec::from_symbol(&self.original_unit)?;
        if unit.is_absolute_temperature() && self.si_value < 0.0 {
            return Err(CatalogError::InvalidTemperature {
                value_k: self.si_value,
                reason: "absolute temperature must be >= 0.0 K".to_owned(),
            });
        }
        let expected_si = unit.to_si(self.original_value)?;
        let tol = 1e-9 * (1.0 + expected_si.abs());
        if (self.si_value - expected_si).abs() > tol {
            return Err(CatalogError::InvalidUnit {
                symbol: self.original_unit.clone(),
                reason: format!(
                    "si_value {} disagrees with {} {} ({expected_si} SI)",
                    self.si_value, self.original_value, self.original_unit
                ),
            });
        }
        Ok(unit)
    }
}

/// Endpoint boundary condition for a mathematical interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Bound {
    /// Closed endpoint (`>= lo` or `<= hi`).
    Inclusive(f64),
    /// Open endpoint (`> lo` or `< hi`).
    Exclusive(f64),
    /// Unbounded endpoint (`-inf` for lower, `+inf` for upper).
    Unbounded,
}

impl Bound {
    pub(crate) fn finite_value(self) -> Option<f64> {
        match self {
            Self::Inclusive(v) | Self::Exclusive(v) => Some(v),
            Self::Unbounded => None,
        }
    }
}

/// One-dimensional real interval supporting open, closed, half-open, and unbounded endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    /// Lower endpoint constraint.
    pub lower: Bound,
    /// Upper endpoint constraint.
    pub upper: Bound,
}

impl Interval {
    /// Constructs and validates an interval from `lower` and `upper` bounds.
    pub fn new(lower: Bound, upper: Bound) -> CatalogResult<Self> {
        let interval = Self { lower, upper };
        interval.validate()?;
        Ok(interval)
    }

    /// Constructs a closed interval `[lo, hi]`.
    pub fn closed(lo: f64, hi: f64) -> CatalogResult<Self> {
        Self::new(Bound::Inclusive(lo), Bound::Inclusive(hi))
    }

    /// Constructs an open interval `(lo, hi)`.
    pub fn open(lo: f64, hi: f64) -> CatalogResult<Self> {
        Self::new(Bound::Exclusive(lo), Bound::Exclusive(hi))
    }

    /// Constructs a right-half-open interval `[lo, hi)`.
    pub fn half_open_right(lo: f64, hi: f64) -> CatalogResult<Self> {
        Self::new(Bound::Inclusive(lo), Bound::Exclusive(hi))
    }

    /// Constructs a left-half-open interval `(lo, hi]`.
    pub fn half_open_left(lo: f64, hi: f64) -> CatalogResult<Self> {
        Self::new(Bound::Exclusive(lo), Bound::Inclusive(hi))
    }

    /// Validates that finite bounds are not NaN/infinite, `lo <= hi`, and degenerate empty intervals are rejected.
    pub fn validate(&self) -> CatalogResult<()> {
        if let Some(lo) = self.lower.finite_value()
            && !lo.is_finite()
        {
            return Err(CatalogError::InvalidInterval {
                reason: format!("lower bound must be finite, got {lo}"),
            });
        }
        if let Some(hi) = self.upper.finite_value()
            && !hi.is_finite()
        {
            return Err(CatalogError::InvalidInterval {
                reason: format!("upper bound must be finite, got {hi}"),
            });
        }

        if let (Some(lo), Some(hi)) = (self.lower.finite_value(), self.upper.finite_value()) {
            if lo > hi {
                return Err(CatalogError::InvalidInterval {
                    reason: format!("lower bound {lo} exceeds upper bound {hi}"),
                });
            }
            if lo == hi {
                let both_inclusive = matches!(
                    (self.lower, self.upper),
                    (Bound::Inclusive(_), Bound::Inclusive(_))
                );
                if !both_inclusive {
                    return Err(CatalogError::InvalidInterval {
                        reason: format!("degenerate empty interval at {lo}"),
                    });
                }
            }
        }
        Ok(())
    }

    /// Returns `true` when `value` is finite and lies within the interval bounds.
    pub fn contains(&self, value: f64) -> bool {
        if !value.is_finite() || self.validate().is_err() {
            return false;
        }
        let above_lower = match self.lower {
            Bound::Inclusive(lo) => value >= lo,
            Bound::Exclusive(lo) => value > lo,
            Bound::Unbounded => true,
        };
        let below_upper = match self.upper {
            Bound::Inclusive(hi) => value <= hi,
            Bound::Exclusive(hi) => value < hi,
            Bound::Unbounded => true,
        };
        above_lower && below_upper
    }

    /// Returns `true` when both intervals are valid and share at least one finite point.
    ///
    /// Adjacent half-open/closed intervals such as `[a, x)` and `[x, b]` are disjoint (`false`).
    pub fn overlaps(&self, other: &Self) -> bool {
        if self.validate().is_err() || other.validate().is_err() {
            return false;
        }
        !upper_before_lower(self.upper, other.lower) && !upper_before_lower(other.upper, self.lower)
    }
}

fn upper_before_lower(upper: Bound, lower: Bound) -> bool {
    match (upper, lower) {
        (Bound::Unbounded, _) | (_, Bound::Unbounded) => false,
        (Bound::Inclusive(u), Bound::Inclusive(l)) => u < l,
        (Bound::Inclusive(u), Bound::Exclusive(l))
        | (Bound::Exclusive(u), Bound::Inclusive(l))
        | (Bound::Exclusive(u), Bound::Exclusive(l)) => u <= l,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimension_arithmetic_and_mismatch() -> Result<(), Box<dyn std::error::Error>> {
        let force = Dimension::MASS
            .checked_mul(Dimension::LENGTH)?
            .checked_div(Dimension::TIME.checked_pow(2)?)?;
        let stress = force.checked_div(Dimension::LENGTH.checked_pow(2)?)?;
        assert_eq!(stress, Dimension::STRESS);

        let mpa = UnitSpec::from_symbol("MPa")?;
        mpa.check_quantity(&QuantityKind::YieldStrength)?;
        assert!(matches!(
            mpa.check_quantity(&QuantityKind::Density),
            Err(CatalogError::DimensionMismatch { .. })
        ));
        Ok(())
    }

    #[test]
    fn affine_and_delta_temperature_conversions() -> Result<(), Box<dyn std::error::Error>> {
        let deg_c = UnitSpec::from_symbol("degC")?;
        let deg_f = UnitSpec::from_symbol("degF")?;
        let kelvin = UnitSpec::from_symbol("K")?;
        let delta_c = UnitSpec::from_symbol("deltaC")?;
        let delta_f = UnitSpec::from_symbol("deltaF")?;

        assert!((deg_c.to_si(0.0)? - 273.15).abs() < 1e-12);
        assert!((deg_c.from_si(273.15)? - 0.0).abs() < 1e-12);
        assert!((deg_f.to_si(32.0)? - 273.15).abs() < 1e-11);
        assert!((deg_f.to_si(-459.67)? - 0.0).abs() < 1e-12);

        // Delta units scale without affine offset and accept negative differences.
        assert!((delta_c.to_si(-10.0)? - (-10.0)).abs() < 1e-12);
        assert!((delta_f.to_si(18.0)? - 10.0).abs() < 1e-12);

        // Reject < 0 K for absolute temperature units.
        assert!(matches!(
            deg_c.to_si(-273.16),
            Err(CatalogError::InvalidTemperature { .. })
        ));
        assert!(matches!(
            kelvin.to_si(-0.1),
            Err(CatalogError::InvalidTemperature { .. })
        ));
        assert!(matches!(
            kelvin.from_si(-1.0),
            Err(CatalogError::InvalidTemperature { .. })
        ));

        // Reject non-finite values.
        assert!(matches!(
            deg_c.to_si(f64::NAN),
            Err(CatalogError::InvalidUnit { .. })
        ));
        assert!(matches!(
            kelvin.to_si(f64::INFINITY),
            Err(CatalogError::InvalidUnit { .. })
        ));
        Ok(())
    }

    #[test]
    fn unit_value_conversion_and_validation() -> Result<(), Box<dyn std::error::Error>> {
        let mpa = UnitSpec::from_symbol("MPa")?;
        let uv = UnitValue::from_unit(355.0, &mpa, Some(3))?;
        assert!((uv.si_value - 355.0e6).abs() < 1e-6);
        uv.validate()?;

        let mut tampered = uv.clone();
        tampered.si_value = 100.0;
        assert!(matches!(
            tampered.validate(),
            Err(CatalogError::InvalidUnit { .. })
        ));
        Ok(())
    }

    #[test]
    fn interval_boundaries_overlap_and_validation() -> Result<(), Box<dyn std::error::Error>> {
        // Exact vs just-over boundary (<= 16 mm vs > 16 mm).
        let up_to_16 = Interval::half_open_left(0.0, 0.016)?;
        assert!(up_to_16.contains(0.016));
        assert!(!up_to_16.contains(0.0160001));
        assert!(!up_to_16.contains(0.0));
        assert!(!up_to_16.contains(f64::NAN));

        // Disjoint half-open intervals [0, 16) and [16, 40].
        let a = Interval::half_open_right(0.0, 0.016)?;
        let b = Interval::closed(0.016, 0.040)?;
        assert!(!a.overlaps(&b));
        assert!(!b.overlaps(&a));

        // Touching closed intervals [0, 16] and [16, 40] overlap at 16.
        let c = Interval::closed(0.0, 0.016)?;
        assert!(c.overlaps(&b));

        // Reject inverted, degenerate, and non-finite intervals.
        assert!(matches!(
            Interval::closed(10.0, 5.0),
            Err(CatalogError::InvalidInterval { .. })
        ));
        assert!(matches!(
            Interval::half_open_right(5.0, 5.0),
            Err(CatalogError::InvalidInterval { .. })
        ));
        assert!(matches!(
            Interval::half_open_left(5.0, 5.0),
            Err(CatalogError::InvalidInterval { .. })
        ));
        assert!(matches!(
            Interval::open(5.0, 5.0),
            Err(CatalogError::InvalidInterval { .. })
        ));
        assert!(matches!(
            Interval::closed(f64::NAN, 1.0),
            Err(CatalogError::InvalidInterval { .. })
        ));
        assert!(matches!(
            Interval::closed(0.0, f64::INFINITY),
            Err(CatalogError::InvalidInterval { .. })
        ));
        // Point closed interval [5, 5] is valid.
        let point = Interval::closed(5.0, 5.0)?;
        assert!(point.contains(5.0));
        assert!(!point.contains(5.0001));
        Ok(())
    }

    #[test]
    fn unit_spec_zero_alloc_ft_lb_ft3_and_to_unit() -> Result<(), Box<dyn std::error::Error>> {
        let ft = UnitSpec::from_symbol("ft")?;
        assert!(matches!(ft.symbol, Cow::Borrowed("ft")));
        assert!((ft.to_si(1.0)? - 0.3048).abs() < 1e-12);

        let lb_ft3 = UnitSpec::from_symbol("lb/ft3")?;
        assert!(matches!(lb_ft3.symbol, Cow::Borrowed("lb/ft3")));
        assert!((lb_ft3.to_si(1.0)? - 16.018_463_373_960_138).abs() < 1e-12);

        // Convert ft -> mm preserving precision_digits and SI value.
        let mm = UnitSpec::from_symbol("mm")?;
        let length_ft = UnitValue::from_unit(2.0, &ft, Some(4))?;
        let length_mm = length_ft.to_unit(&mm)?;
        assert_eq!(length_mm.original_unit, "mm");
        assert_eq!(length_mm.precision_digits, Some(4));
        assert!((length_mm.original_value - 609.6).abs() < 1e-9);
        assert!((length_mm.si_value - length_ft.si_value).abs() < 1e-12);
        length_mm.validate()?;

        // Convert kg/m3 -> lb/ft3.
        let kg_m3 = UnitSpec::from_symbol("kg/m3")?;
        let density_si = UnitValue::from_unit(160.184_633_739_601_38, &kg_m3, Some(5))?;
        let density_imp = density_si.to_unit(&lb_ft3)?;
        assert_eq!(density_imp.original_unit, "lb/ft3");
        assert_eq!(density_imp.precision_digits, Some(5));
        assert!((density_imp.original_value - 10.0).abs() < 1e-12);

        // Dimension mismatch rejected.
        assert!(matches!(
            length_ft.to_unit(&lb_ft3),
            Err(CatalogError::DimensionMismatch { .. })
        ));

        // Absolute vs delta temperature conversion rejected.
        let deg_c = UnitSpec::from_symbol("degC")?;
        let deg_f = UnitSpec::from_symbol("degF")?;
        let delta_c = UnitSpec::from_symbol("deltaC")?;
        let temp_c = UnitValue::from_unit(20.0, &deg_c, Some(2))?;
        let temp_f = temp_c.to_unit(&deg_f)?;
        assert!((temp_f.original_value - 68.0).abs() < 1e-11);
        assert!(matches!(
            temp_c.to_unit(&delta_c),
            Err(CatalogError::InvalidUnit { .. })
        ));

        // Non-temperature affine unit allows negative SI values.
        let gauge_mpa = UnitSpec {
            symbol: Cow::Borrowed("MPag"),
            dimension: Dimension::STRESS,
            scale_to_si: 1e6,
            offset_to_si: 101_325.0,
            is_affine: true,
        };
        assert!((gauge_mpa.to_si(-1.0)? - (-898_675.0)).abs() < 1e-9);
        assert!((gauge_mpa.from_si(-898_675.0)? - (-1.0)).abs() < 1e-12);

        // Reject tiny sub-zero absolute temperature (-5e-10 K) strictly.
        let sub_zero_k = UnitValue {
            si_value: -5e-10,
            original_value: 0.0,
            original_unit: "K".to_owned(),
            precision_digits: None,
        };
        assert!(matches!(
            sub_zero_k.validate(),
            Err(CatalogError::InvalidTemperature { .. })
        ));
        Ok(())
    }
}
