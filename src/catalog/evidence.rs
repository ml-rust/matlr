//! Provenance, statistical basis, redistribution status, property values, and structured extensions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::catalog::error::{CatalogError, CatalogResult};
use crate::catalog::identity::StandardRef;
use crate::catalog::quantity::UnitValue;

/// Statistical or normative basis of a published material property value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ValueBasis {
    /// Typical or nominal handbook value.
    Nominal,
    /// Specification minimum guaranteed value (e.g. EN/ASTM minimum yield).
    MinimumGuaranteed,
    /// Specification maximum allowed value (e.g. maximum hardness or elongation cap).
    MaximumGuaranteed,
    /// MMPDS A-basis (99% exceedance probability at 95% confidence).
    ABasis,
    /// MMPDS B-basis (90% exceedance probability at 95% confidence).
    BBasis,
    /// Arithmetic sample mean across test coupons.
    Mean,
    /// Sample median across test coupons.
    Median,
    /// Single direct experimental measurement.
    Measured,
    /// Derived or homogenized from a constitutive model or analytical correlation.
    Derived,
}

/// Licensing and redistribution status of a catalog source or record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RedistributionStatus {
    /// Openly redistributable without restriction.
    Open,
    /// Licensed or restricted redistribution; verify pack terms before bundling.
    Restricted,
    /// Internal or proprietary data; must not be redistributed publicly.
    Proprietary,
    /// Parameterized factual engineering reference citing a published standard.
    StandardExcerpt,
    /// Redistribution terms have not yet been audited.
    Unknown,
}

/// Provenance and evidence metadata supporting one or more catalog property values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceRecord {
    /// Non-empty identifier for the source document, certificate, or dataset.
    pub source_id: String,
    /// Optional formal standard or code reference.
    pub standard: Option<StandardRef>,
    /// Statistical or normative basis of the reported data.
    pub basis: ValueBasis,
    /// Licensing and redistribution classification.
    pub redistribution: RedistributionStatus,
    /// Optional number of test specimens or replicates (`>= 1` when present).
    pub sample_count: Option<u32>,
    /// Optional test method designation (e.g. `ISO 6892-1`, `ASTM E8`).
    pub test_method: Option<String>,
    /// Optional bibliographic citation, DOI, or URL.
    pub citation: Option<String>,
    /// Optional supplementary engineering notes.
    pub notes: Option<String>,
}

impl EvidenceRecord {
    /// Validates required source identifier, optional standard reference, and specimen count.
    pub fn validate(&self) -> CatalogResult<()> {
        if self.source_id.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "EvidenceRecord.source_id".to_owned(),
            });
        }
        if let Some(ref standard) = self.standard {
            standard.validate()?;
        }
        if let Some(count) = self.sample_count
            && count == 0
        {
            return Err(CatalogError::PackValidation {
                pack: self.source_id.clone(),
                reason: "sample_count must be >= 1 when present".to_owned(),
            });
        }
        if let Some(ref method) = self.test_method
            && method.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "EvidenceRecord.test_method".to_owned(),
            });
        }
        Ok(())
    }
}

/// Structured material property value preserving unit provenance and unknown-vs-zero distinction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PropertyValue {
    /// Single scalar value (note: `0.0` is a known zero, distinct from `Unknown`).
    Scalar(UnitValue),
    /// Closed value range `[min, max]` with shared physical dimension.
    Range {
        /// Lower bound value.
        min: UnitValue,
        /// Upper bound value.
        max: UnitValue,
    },
    /// Ordered sequence of unit values (e.g. discrete curve samples or tabulated series).
    OrderedArray(Vec<UnitValue>),
    /// Value is unknown or unmeasured (distinct from a measured `0.0`).
    Unknown,
}

impl PropertyValue {
    /// Returns `true` when this value is `PropertyValue::Unknown`.
    pub fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// Validates all contained `UnitValue` entries, dimension homogeneity, and range ordering.
    pub fn validate(&self) -> CatalogResult<()> {
        match self {
            Self::Scalar(value) => value.validate(),
            Self::Range { min, max } => {
                let min_dim = min.validate_dimension()?;
                let max_dim = max.validate_dimension()?;
                if min_dim != max_dim {
                    return Err(CatalogError::DimensionMismatch {
                        expected: min_dim.to_string(),
                        actual: max_dim.to_string(),
                    });
                }
                if min.si_value > max.si_value {
                    return Err(CatalogError::InvalidInterval {
                        reason: format!(
                            "property range min ({} SI) exceeds max ({} SI)",
                            min.si_value, max.si_value
                        ),
                    });
                }
                Ok(())
            }
            Self::OrderedArray(values) => {
                let Some(first) = values.first() else {
                    return Err(CatalogError::MissingData {
                        item: "PropertyValue::OrderedArray".to_owned(),
                    });
                };
                let expected_dim = first.validate_dimension()?;
                for value in values.iter().skip(1) {
                    let dim = value.validate_dimension()?;
                    if dim != expected_dim {
                        return Err(CatalogError::DimensionMismatch {
                            expected: expected_dim.to_string(),
                            actual: dim.to_string(),
                        });
                    }
                }
                Ok(())
            }
            Self::Unknown => Ok(()),
        }
    }
}

/// Deterministic JSON-like extension payload for domain-specific catalog metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ExtensionValue {
    /// Null marker.
    Null,
    /// Boolean flag.
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// Finite 64-bit floating-point number.
    Float(f64),
    /// UTF-8 string value.
    String(String),
    /// Ordered array of extension values.
    Array(Vec<ExtensionValue>),
    /// Deterministic key-value map of extension values.
    Object(BTreeMap<String, ExtensionValue>),
}

impl ExtensionValue {
    /// Recursively validates that all numeric extension floats are finite.
    pub fn validate(&self) -> CatalogResult<()> {
        match self {
            Self::Null | Self::Bool(_) | Self::Int(_) | Self::String(_) => Ok(()),
            Self::Float(v) => {
                if !v.is_finite() {
                    return Err(CatalogError::PackValidation {
                        pack: "extension".to_owned(),
                        reason: format!("extension float must be finite, got {v}"),
                    });
                }
                Ok(())
            }
            Self::Array(items) => {
                for item in items {
                    item.validate()?;
                }
                Ok(())
            }
            Self::Object(map) => {
                for val in map.values() {
                    val.validate()?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::identity::StandardRole;
    use crate::catalog::quantity::UnitSpec;

    #[test]
    fn unknown_is_distinct_from_zero_scalar() -> Result<(), Box<dyn std::error::Error>> {
        let one = UnitSpec::from_symbol("1")?;
        let zero = PropertyValue::Scalar(UnitValue::from_unit(0.0, &one, None)?);
        let unknown = PropertyValue::Unknown;

        assert_ne!(zero, unknown);
        assert!(!zero.is_unknown());
        assert!(unknown.is_unknown());
        zero.validate()?;
        unknown.validate()?;
        Ok(())
    }

    #[test]
    fn property_value_range_and_array_validation() -> Result<(), Box<dyn std::error::Error>> {
        let mpa = UnitSpec::from_symbol("MPa")?;
        let gpa = UnitSpec::from_symbol("GPa")?;
        let mm = UnitSpec::from_symbol("mm")?;

        let valid_range = PropertyValue::Range {
            min: UnitValue::from_unit(470.0, &mpa, None)?,
            max: UnitValue::from_unit(0.63, &gpa, None)?,
        };
        valid_range.validate()?;

        let inverted_range = PropertyValue::Range {
            min: UnitValue::from_unit(630.0, &mpa, None)?,
            max: UnitValue::from_unit(470.0, &mpa, None)?,
        };
        assert!(matches!(
            inverted_range.validate(),
            Err(CatalogError::InvalidInterval { .. })
        ));

        let mismatched_range = PropertyValue::Range {
            min: UnitValue::from_unit(10.0, &mpa, None)?,
            max: UnitValue::from_unit(20.0, &mm, None)?,
        };
        assert!(matches!(
            mismatched_range.validate(),
            Err(CatalogError::DimensionMismatch { .. })
        ));

        let empty_arr = PropertyValue::OrderedArray(Vec::new());
        assert!(matches!(
            empty_arr.validate(),
            Err(CatalogError::MissingData { .. })
        ));

        let mixed_arr = PropertyValue::OrderedArray(vec![
            UnitValue::from_unit(100.0, &mpa, None)?,
            UnitValue::from_unit(5.0, &mm, None)?,
        ]);
        assert!(matches!(
            mixed_arr.validate(),
            Err(CatalogError::DimensionMismatch { .. })
        ));
        Ok(())
    }

    #[test]
    fn evidence_and_extension_validation() -> Result<(), Box<dyn std::error::Error>> {
        let ev = EvidenceRecord {
            source_id: "cen_en_10025_2_2019".to_owned(),
            standard: Some(StandardRef {
                organization: "CEN".to_owned(),
                code: "EN 10025-2".to_owned(),
                edition: Some("2019".to_owned()),
                clause: Some("Table 7".to_owned()),
                role: StandardRole::Normative,
            }),
            basis: ValueBasis::MinimumGuaranteed,
            redistribution: RedistributionStatus::StandardExcerpt,
            sample_count: Some(3),
            test_method: Some("ISO 6892-1".to_owned()),
            citation: None,
            notes: None,
        };
        ev.validate()?;

        let mut bad_ev = ev.clone();
        bad_ev.sample_count = Some(0);
        assert!(matches!(
            bad_ev.validate(),
            Err(CatalogError::PackValidation { .. })
        ));

        let mut obj = BTreeMap::new();
        let _ = obj.insert(
            "grade".to_owned(),
            ExtensionValue::String("S355J2".to_owned()),
        );
        let ext = ExtensionValue::Object(obj);
        ext.validate()?;

        let bad_ext = ExtensionValue::Float(f64::NAN);
        assert!(matches!(
            bad_ext.validate(),
            Err(CatalogError::PackValidation { .. })
        ));
        Ok(())
    }
}
