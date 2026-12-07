//! Condition-dependent applicability ranges and query context evaluation.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::catalog::error::{CatalogError, CatalogResult};
use crate::catalog::identity::ProductForm;
use crate::catalog::quantity::Interval;

/// Domain of validity for a catalog material record or property table entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Applicability {
    /// Required semi-finished product form (e.g. `Plate`, `Bar`, `Liquid`).
    pub form: Option<ProductForm>,
    /// Valid wall or plate thickness interval in meters (`>= 0`).
    pub thickness_m: Option<Interval>,
    /// Valid bar, rod, pipe, or specimen diameter interval in meters (`>= 0`).
    pub diameter_m: Option<Interval>,
    /// Material or test orientation (e.g. `L`, `LT`, `ST`, `Z`).
    pub direction: Option<String>,
    /// Valid absolute temperature interval in Kelvin (`>= 0`).
    pub temperature_k: Option<Interval>,
    /// Valid pressure interval in Pascals.
    pub pressure_pa: Option<Interval>,
    /// Valid moisture mass fraction interval in `[0.0, 1.0]`.
    pub moisture_fraction: Option<Interval>,
    /// Valid curing or reference age interval in days (`>= 0`).
    pub reference_age_days: Option<Interval>,
    /// Specimen geometry designation (e.g. `cylinder_150x300`, `cube_150`).
    pub specimen_geometry: Option<String>,
    /// Heat treatment or temper designation (e.g. `T6`, `+N`, `+AR`, `annealed`).
    pub heat_treatment: Option<String>,
    /// Manufacturing or forming process (e.g. `hot_rolled`, `fdm`, `slm`).
    pub manufacturing_process: Option<String>,
    /// Additional deterministic key-value applicability qualifiers.
    pub extra: BTreeMap<String, String>,
}

/// Operating and geometric conditions supplied by a caller when querying the catalog.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QueryContext {
    /// Product form being queried.
    pub form: Option<ProductForm>,
    /// Section or plate thickness in meters.
    pub thickness_m: Option<f64>,
    /// Bar, rod, or cylinder diameter in meters.
    pub diameter_m: Option<f64>,
    /// Loading or measurement direction.
    pub direction: Option<String>,
    /// Operating absolute temperature in Kelvin.
    pub temperature_k: Option<f64>,
    /// Operating pressure in Pascals.
    pub pressure_pa: Option<f64>,
    /// Moisture mass fraction in `[0.0, 1.0]`.
    pub moisture_fraction: Option<f64>,
    /// Curing or service age in days.
    pub reference_age_days: Option<f64>,
    /// Specimen geometry designation.
    pub specimen_geometry: Option<String>,
    /// Heat treatment or temper condition.
    pub heat_treatment: Option<String>,
    /// Manufacturing process.
    pub manufacturing_process: Option<String>,
    /// Additional key-value query qualifiers.
    pub extra: BTreeMap<String, String>,
}

/// Outcome of evaluating an `Applicability` specification against a `QueryContext`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApplicabilityMatch {
    /// Every constrained applicability field is satisfied by `QueryContext`.
    Applies,
    /// At least one provided context field violates an applicability constraint.
    DoesNotApply {
        /// Human-readable descriptions of mismatched fields.
        mismatches: Vec<String>,
    },
    /// No provided field conflicts, but required context fields were omitted.
    MissingContext {
        /// Names of missing `QueryContext` fields needed to resolve applicability.
        missing_fields: Vec<String>,
    },
}

impl Applicability {
    /// Validates all intervals, physical non-negativity domains, product form, and string qualifiers.
    pub fn validate(&self) -> CatalogResult<()> {
        if let Some(ref form) = self.form {
            form.validate()?;
        }
        if let Some(ref thickness) = self.thickness_m {
            validate_non_neg_interval("thickness_m", thickness)?;
        }
        if let Some(ref diameter) = self.diameter_m {
            validate_non_neg_interval("diameter_m", diameter)?;
        }
        if let Some(ref temp) = self.temperature_k {
            temp.validate()?;
            match temp.lower.finite_value() {
                None => {
                    return Err(CatalogError::InvalidInterval {
                        reason: "temperature_k lower bound must not be unbounded".to_owned(),
                    });
                }
                Some(lo) if lo < 0.0 => {
                    return Err(CatalogError::InvalidTemperature {
                        value_k: lo,
                        reason: "temperature_k lower bound must be >= 0.0 K".to_owned(),
                    });
                }
                _ => {}
            }
        }
        if let Some(ref pressure) = self.pressure_pa {
            pressure.validate()?;
        }
        if let Some(ref moisture) = self.moisture_fraction {
            validate_unit_interval("moisture_fraction", moisture)?;
        }
        if let Some(ref age) = self.reference_age_days {
            validate_non_neg_interval("reference_age_days", age)?;
        }
        validate_non_empty_opt("Applicability.direction", self.direction.as_deref())?;
        validate_non_empty_opt(
            "Applicability.specimen_geometry",
            self.specimen_geometry.as_deref(),
        )?;
        validate_non_empty_opt(
            "Applicability.heat_treatment",
            self.heat_treatment.as_deref(),
        )?;
        validate_non_empty_opt(
            "Applicability.manufacturing_process",
            self.manufacturing_process.as_deref(),
        )?;
        for (k, v) in &self.extra {
            if k.trim().is_empty() {
                return Err(CatalogError::MissingData {
                    item: "Applicability.extra key".to_owned(),
                });
            }
            if v.trim().is_empty() {
                return Err(CatalogError::MissingData {
                    item: format!("Applicability.extra[{k}]"),
                });
            }
        }
        Ok(())
    }

    /// Evaluates whether `ctx` satisfies this applicability specification.
    ///
    /// Concrete mismatches take precedence over missing fields so impossible matches return
    /// `DoesNotApply` even when unrelated context fields are omitted.
    pub fn evaluate(&self, ctx: &QueryContext) -> ApplicabilityMatch {
        let mut mismatches = Vec::new();
        let mut missing = Vec::new();

        check_eq_field(
            "form",
            self.form.as_ref(),
            ctx.form.as_ref(),
            &mut mismatches,
            &mut missing,
        );
        check_interval_field(
            "thickness_m",
            self.thickness_m.as_ref(),
            ctx.thickness_m,
            &mut mismatches,
            &mut missing,
        );
        check_interval_field(
            "diameter_m",
            self.diameter_m.as_ref(),
            ctx.diameter_m,
            &mut mismatches,
            &mut missing,
        );
        check_eq_field(
            "direction",
            self.direction.as_ref(),
            ctx.direction.as_ref(),
            &mut mismatches,
            &mut missing,
        );
        check_interval_field(
            "temperature_k",
            self.temperature_k.as_ref(),
            ctx.temperature_k,
            &mut mismatches,
            &mut missing,
        );
        check_interval_field(
            "pressure_pa",
            self.pressure_pa.as_ref(),
            ctx.pressure_pa,
            &mut mismatches,
            &mut missing,
        );
        check_interval_field(
            "moisture_fraction",
            self.moisture_fraction.as_ref(),
            ctx.moisture_fraction,
            &mut mismatches,
            &mut missing,
        );
        check_interval_field(
            "reference_age_days",
            self.reference_age_days.as_ref(),
            ctx.reference_age_days,
            &mut mismatches,
            &mut missing,
        );
        check_eq_field(
            "specimen_geometry",
            self.specimen_geometry.as_ref(),
            ctx.specimen_geometry.as_ref(),
            &mut mismatches,
            &mut missing,
        );
        check_eq_field(
            "heat_treatment",
            self.heat_treatment.as_ref(),
            ctx.heat_treatment.as_ref(),
            &mut mismatches,
            &mut missing,
        );
        check_eq_field(
            "manufacturing_process",
            self.manufacturing_process.as_ref(),
            ctx.manufacturing_process.as_ref(),
            &mut mismatches,
            &mut missing,
        );
        for (key, expected) in &self.extra {
            match ctx.extra.get(key) {
                Some(actual) if actual == expected => {}
                Some(actual) => {
                    mismatches.push(format!(
                        "extra.{key}: expected `{expected}`, got `{actual}`"
                    ));
                }
                None => {
                    missing.push(format!("extra.{key}"));
                }
            }
        }

        if !mismatches.is_empty() {
            ApplicabilityMatch::DoesNotApply { mismatches }
        } else if !missing.is_empty() {
            ApplicabilityMatch::MissingContext {
                missing_fields: missing,
            }
        } else {
            ApplicabilityMatch::Applies
        }
    }

    /// Returns `true` when both specs are valid and can simultaneously match at least one context.
    pub fn overlaps(&self, other: &Self) -> bool {
        if self.validate().is_err() || other.validate().is_err() {
            return false;
        }
        eq_compatible(self.form.as_ref(), other.form.as_ref())
            && intervals_compatible(self.thickness_m.as_ref(), other.thickness_m.as_ref())
            && intervals_compatible(self.diameter_m.as_ref(), other.diameter_m.as_ref())
            && eq_compatible(self.direction.as_ref(), other.direction.as_ref())
            && intervals_compatible(self.temperature_k.as_ref(), other.temperature_k.as_ref())
            && intervals_compatible(self.pressure_pa.as_ref(), other.pressure_pa.as_ref())
            && intervals_compatible(
                self.moisture_fraction.as_ref(),
                other.moisture_fraction.as_ref(),
            )
            && intervals_compatible(
                self.reference_age_days.as_ref(),
                other.reference_age_days.as_ref(),
            )
            && eq_compatible(
                self.specimen_geometry.as_ref(),
                other.specimen_geometry.as_ref(),
            )
            && eq_compatible(self.heat_treatment.as_ref(), other.heat_treatment.as_ref())
            && eq_compatible(
                self.manufacturing_process.as_ref(),
                other.manufacturing_process.as_ref(),
            )
            && extra_compatible(&self.extra, &other.extra)
    }
}

impl QueryContext {
    /// Validates finite physical bounds and optional product form in this query context.
    pub fn validate(&self) -> CatalogResult<()> {
        if let Some(ref form) = self.form {
            form.validate()?;
        }
        validate_opt_non_neg("thickness_m", self.thickness_m)?;
        validate_opt_non_neg("diameter_m", self.diameter_m)?;
        if let Some(temp_k) = self.temperature_k
            && (!temp_k.is_finite() || temp_k < 0.0)
        {
            return Err(CatalogError::InvalidTemperature {
                value_k: temp_k,
                reason: "QueryContext.temperature_k must be finite and >= 0.0 K".to_owned(),
            });
        }
        validate_opt_non_neg("pressure_pa", self.pressure_pa)?;
        if let Some(moisture) = self.moisture_fraction
            && (!moisture.is_finite() || !(0.0..=1.0).contains(&moisture))
        {
            return Err(CatalogError::UnsupportedCondition {
                condition: format!(
                    "QueryContext.moisture_fraction must be finite and within [0.0, 1.0], got {moisture}"
                ),
            });
        }
        validate_opt_non_neg("reference_age_days", self.reference_age_days)?;
        Ok(())
    }
}

fn validate_opt_non_neg(name: &str, value: Option<f64>) -> CatalogResult<()> {
    if let Some(v) = value
        && (!v.is_finite() || v < 0.0)
    {
        return Err(CatalogError::UnsupportedCondition {
            condition: format!("QueryContext.{name} must be finite and >= 0.0, got {v}"),
        });
    }
    Ok(())
}

fn validate_non_neg_interval(name: &str, interval: &Interval) -> CatalogResult<()> {
    interval.validate()?;
    match interval.lower.finite_value() {
        None => {
            return Err(CatalogError::InvalidInterval {
                reason: format!("{name} lower bound must not be unbounded"),
            });
        }
        Some(lo) if lo < 0.0 => {
            return Err(CatalogError::InvalidInterval {
                reason: format!("{name} lower bound {lo} must be >= 0.0"),
            });
        }
        _ => {}
    }
    Ok(())
}

fn validate_unit_interval(name: &str, interval: &Interval) -> CatalogResult<()> {
    validate_non_neg_interval(name, interval)?;
    match interval.upper.finite_value() {
        None => {
            return Err(CatalogError::InvalidInterval {
                reason: format!("{name} upper bound must not be unbounded"),
            });
        }
        Some(hi) if hi > 1.0 => {
            return Err(CatalogError::InvalidInterval {
                reason: format!("{name} upper bound {hi} must be <= 1.0"),
            });
        }
        _ => {}
    }
    Ok(())
}

fn validate_non_empty_opt(item: &str, value: Option<&str>) -> CatalogResult<()> {
    if let Some(s) = value
        && s.trim().is_empty()
    {
        return Err(CatalogError::MissingData {
            item: item.to_owned(),
        });
    }
    Ok(())
}

fn check_eq_field<T: PartialEq + fmt::Debug>(
    name: &str,
    expected: Option<&T>,
    actual: Option<&T>,
    mismatches: &mut Vec<String>,
    missing: &mut Vec<String>,
) {
    let Some(exp) = expected else {
        return;
    };
    match actual {
        Some(act) if act == exp => {}
        Some(act) => mismatches.push(format!("{name}: expected {exp:?}, got {act:?}")),
        None => missing.push(name.to_owned()),
    }
}

fn check_interval_field(
    name: &str,
    expected: Option<&Interval>,
    actual: Option<f64>,
    mismatches: &mut Vec<String>,
    missing: &mut Vec<String>,
) {
    let Some(interval) = expected else {
        return;
    };
    match actual {
        Some(val) if interval.contains(val) => {}
        Some(val) => mismatches.push(format!("{name}: {val} outside required interval")),
        None => missing.push(name.to_owned()),
    }
}

fn eq_compatible<T: PartialEq>(a: Option<&T>, b: Option<&T>) -> bool {
    match (a, b) {
        (Some(va), Some(vb)) => va == vb,
        _ => true,
    }
}

fn intervals_compatible(a: Option<&Interval>, b: Option<&Interval>) -> bool {
    match (a, b) {
        (Some(ia), Some(ib)) => ia.overlaps(ib),
        _ => true,
    }
}

fn extra_compatible(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> bool {
    for (k, va) in a {
        if let Some(vb) = b.get(k)
            && va != vb
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluate_applies_missing_and_does_not_apply() -> Result<(), Box<dyn std::error::Error>> {
        let app = Applicability {
            form: Some(ProductForm::Plate),
            thickness_m: Some(Interval::half_open_left(0.0, 0.016)?),
            temperature_k: Some(Interval::closed(253.15, 323.15)?),
            ..Applicability::default()
        };
        app.validate()?;

        let exact_match = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.016),
            temperature_k: Some(293.15),
            ..QueryContext::default()
        };
        assert_eq!(app.evaluate(&exact_match), ApplicabilityMatch::Applies);

        let missing_thickness = QueryContext {
            form: Some(ProductForm::Plate),
            temperature_k: Some(293.15),
            ..QueryContext::default()
        };
        assert_eq!(
            app.evaluate(&missing_thickness),
            ApplicabilityMatch::MissingContext {
                missing_fields: vec!["thickness_m".to_owned()],
            }
        );

        let over_thickness = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.0161),
            temperature_k: Some(293.15),
            ..QueryContext::default()
        };
        assert!(matches!(
            app.evaluate(&over_thickness),
            ApplicabilityMatch::DoesNotApply { .. }
        ));

        // Concrete form mismatch takes precedence even when thickness/temperature are missing.
        let wrong_form_partial = QueryContext {
            form: Some(ProductForm::Bar),
            ..QueryContext::default()
        };
        assert!(matches!(
            app.evaluate(&wrong_form_partial),
            ApplicabilityMatch::DoesNotApply { .. }
        ));
        Ok(())
    }

    #[test]
    fn applicability_overlap_and_validation() -> Result<(), Box<dyn std::error::Error>> {
        let band1 = Applicability {
            form: Some(ProductForm::Plate),
            thickness_m: Some(Interval::half_open_right(0.0, 0.016)?),
            ..Applicability::default()
        };
        let band2 = Applicability {
            form: Some(ProductForm::Plate),
            thickness_m: Some(Interval::closed(0.016, 0.040)?),
            ..Applicability::default()
        };
        let band3 = Applicability {
            form: Some(ProductForm::Plate),
            thickness_m: Some(Interval::closed(0.016, 0.040)?),
            temperature_k: Some(Interval::closed(273.15, 373.15)?),
            ..Applicability::default()
        };
        assert!(!band1.overlaps(&band2));
        assert!(band2.overlaps(&band3));

        let bad_temp = Applicability {
            temperature_k: Some(Interval::closed(-1.0, 300.0)?),
            ..Applicability::default()
        };
        assert!(matches!(
            bad_temp.validate(),
            Err(CatalogError::InvalidTemperature { .. })
        ));

        let bad_moisture = Applicability {
            moisture_fraction: Some(Interval::closed(0.0, 1.2)?),
            ..Applicability::default()
        };
        assert!(matches!(
            bad_moisture.validate(),
            Err(CatalogError::InvalidInterval { .. })
        ));
        Ok(())
    }

    #[test]
    fn unbounded_physical_domains_and_query_context_validation()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::quantity::Bound;

        // Upper-unbounded intervals are valid for open-ended non-negative domains.
        let open_upper = Applicability {
            thickness_m: Some(Interval::new(Bound::Inclusive(0.016), Bound::Unbounded)?),
            diameter_m: Some(Interval::new(Bound::Exclusive(0.0), Bound::Unbounded)?),
            temperature_k: Some(Interval::new(Bound::Inclusive(273.15), Bound::Unbounded)?),
            reference_age_days: Some(Interval::new(Bound::Inclusive(28.0), Bound::Unbounded)?),
            moisture_fraction: Some(Interval::closed(0.0, 1.0)?),
            ..Applicability::default()
        };
        open_upper.validate()?;

        // Lower Bound::Unbounded must be rejected for physical non-negative fields.
        for bad in [
            Applicability {
                thickness_m: Some(Interval::new(Bound::Unbounded, Bound::Inclusive(0.02))?),
                ..Applicability::default()
            },
            Applicability {
                diameter_m: Some(Interval::new(Bound::Unbounded, Bound::Inclusive(0.05))?),
                ..Applicability::default()
            },
            Applicability {
                reference_age_days: Some(Interval::new(Bound::Unbounded, Bound::Inclusive(28.0))?),
                ..Applicability::default()
            },
            Applicability {
                temperature_k: Some(Interval::new(Bound::Unbounded, Bound::Inclusive(300.0))?),
                ..Applicability::default()
            },
            Applicability {
                moisture_fraction: Some(Interval::new(Bound::Unbounded, Bound::Inclusive(0.5))?),
                ..Applicability::default()
            },
            Applicability {
                moisture_fraction: Some(Interval::new(Bound::Inclusive(0.1), Bound::Unbounded)?),
                ..Applicability::default()
            },
        ] {
            assert!(matches!(
                bad.validate(),
                Err(CatalogError::InvalidInterval { .. })
            ));
        }

        // Blank ProductForm::Custom rejected on both Applicability and QueryContext.
        let bad_app_form = Applicability {
            form: Some(ProductForm::Custom("  ".to_owned())),
            ..Applicability::default()
        };
        assert!(matches!(
            bad_app_form.validate(),
            Err(CatalogError::MissingData { .. })
        ));

        let bad_ctx_form = QueryContext {
            form: Some(ProductForm::Custom(String::new())),
            ..QueryContext::default()
        };
        assert!(matches!(
            bad_ctx_form.validate(),
            Err(CatalogError::MissingData { .. })
        ));

        // Valid QueryContext passes.
        let valid_ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.0),
            diameter_m: Some(0.012),
            temperature_k: Some(0.0),
            pressure_pa: Some(0.0),
            moisture_fraction: Some(1.0),
            reference_age_days: Some(28.0),
            ..QueryContext::default()
        };
        valid_ctx.validate()?;

        // Negative, NaN, and infinite QueryContext fields fail.
        for bad_ctx in [
            QueryContext {
                thickness_m: Some(-1e-6),
                ..QueryContext::default()
            },
            QueryContext {
                thickness_m: Some(f64::NAN),
                ..QueryContext::default()
            },
            QueryContext {
                diameter_m: Some(f64::INFINITY),
                ..QueryContext::default()
            },
            QueryContext {
                pressure_pa: Some(-1.0),
                ..QueryContext::default()
            },
            QueryContext {
                reference_age_days: Some(-0.5),
                ..QueryContext::default()
            },
            QueryContext {
                moisture_fraction: Some(1.01),
                ..QueryContext::default()
            },
            QueryContext {
                moisture_fraction: Some(-0.01),
                ..QueryContext::default()
            },
            QueryContext {
                moisture_fraction: Some(f64::NAN),
                ..QueryContext::default()
            },
        ] {
            assert!(matches!(
                bad_ctx.validate(),
                Err(CatalogError::UnsupportedCondition { .. })
            ));
        }

        for bad_temp_ctx in [
            QueryContext {
                temperature_k: Some(-0.1),
                ..QueryContext::default()
            },
            QueryContext {
                temperature_k: Some(f64::NAN),
                ..QueryContext::default()
            },
            QueryContext {
                temperature_k: Some(f64::NEG_INFINITY),
                ..QueryContext::default()
            },
        ] {
            assert!(matches!(
                bad_temp_ctx.validate(),
                Err(CatalogError::InvalidTemperature { .. })
            ));
        }
        Ok(())
    }
}
