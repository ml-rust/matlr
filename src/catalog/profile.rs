//! Readiness profile evaluation, scalar solver extraction, and `SolidMaterial` adaptation.

use serde::{Deserialize, Serialize};

use crate::additive::PrintProcessSpec;
use crate::catalog::applicability::QueryContext;
use crate::catalog::error::{CatalogError, CatalogResult};
use crate::catalog::evidence::{PropertyValue, ValueBasis};
use crate::catalog::identity::{LifecycleState, QualifiedId, RecordRevision};
use crate::catalog::localization::resolve_localized;
use crate::catalog::pack::CatalogRecord;
use crate::catalog::quantity::{QuantityKind, UnitSpec};
use crate::catalog::resolver::{MaterialCatalog, ResolvedProperty};
use crate::elastic::ElasticLaw;
use crate::error::{MatrError, check_positive};
use crate::solid::{
    AecProperties, FailureCriterion, HyperelasticLaw, MachinabilitySpec, MaterialCategory,
    MaterialId, PbrAppearance, PlasticLaw, SolidMaterial, ThermalProperties,
};

/// Target simulation or CAD consumer profile specifying required material properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ReadinessProfile {
    /// CAD mass and volume properties (requires scalar positive `Density`).
    CadMass,
    /// Linear isotropic structural FEA (requires scalar positive-definite `ElasticModulus` and `PoissonRatio`).
    LinearIsotropicFea,
    /// Linear isotropic structural and inertial/modal FEA (requires `ElasticModulus`, `PoissonRatio`, and `Density`).
    LinearIsotropicFeaWithMass,
}

impl ReadinessProfile {
    /// Returns the ordered list of quantities required by this readiness profile.
    pub fn required_properties(self) -> Vec<QuantityKind> {
        match self {
            Self::CadMass => vec![QuantityKind::Density],
            Self::LinearIsotropicFea => {
                vec![QuantityKind::ElasticModulus, QuantityKind::PoissonRatio]
            }
            Self::LinearIsotropicFeaWithMass => vec![
                QuantityKind::ElasticModulus,
                QuantityKind::PoissonRatio,
                QuantityKind::Density,
            ],
        }
    }
}

/// Validated scalar material parameters required for CAD mass and inertia properties.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CadMassData {
    /// Canonical catalog record identifier.
    pub record_id: QualifiedId,
    /// Resolved catalog record revision.
    pub record_revision: RecordRevision,
    /// Mass density in `kg/m^3` (`> 0`).
    pub density_kg_m3: f64,
    /// Provenance of the resolved density observation.
    pub density: ResolvedProperty,
}

/// Validated scalar material parameters required for linear isotropic finite-element analysis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearIsotropicFeaData {
    /// Canonical catalog record identifier.
    pub record_id: QualifiedId,
    /// Resolved catalog record revision.
    pub record_revision: RecordRevision,
    /// Young's elastic modulus in Pascals (`> 0`).
    pub e_pa: f64,
    /// Poisson's ratio (`-1.0 < nu < 0.5`).
    pub nu: f64,
    /// Validated isotropic linear elastic constitutive law.
    pub elastic: ElasticLaw,
    /// Provenance of the resolved elastic modulus observation.
    pub elastic_modulus: ResolvedProperty,
    /// Provenance of the resolved Poisson's ratio observation.
    pub poisson_ratio: ResolvedProperty,
}

/// Validated scalar material parameters required for structural and inertial linear isotropic FEA.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearIsotropicFeaWithMassData {
    /// Canonical catalog record identifier.
    pub record_id: QualifiedId,
    /// Resolved catalog record revision.
    pub record_revision: RecordRevision,
    /// Mass density in `kg/m^3` (`> 0`).
    pub density_kg_m3: f64,
    /// Young's elastic modulus in Pascals (`> 0`).
    pub e_pa: f64,
    /// Poisson's ratio (`-1.0 < nu < 0.5`).
    pub nu: f64,
    /// Validated isotropic linear elastic constitutive law.
    pub elastic: ElasticLaw,
    /// Provenance of the resolved density observation.
    pub density: ResolvedProperty,
    /// Provenance of the resolved elastic modulus observation.
    pub elastic_modulus: ResolvedProperty,
    /// Provenance of the resolved Poisson's ratio observation.
    pub poisson_ratio: ResolvedProperty,
}

/// Resolution outcome for a single required property during a readiness evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PropertyOutcome {
    /// Property resolved to a unique finite scalar value with matching SI dimension.
    Scalar {
        /// Resolved value in coherent SI units.
        si_value: f64,
        /// Full resolved property record with provenance and applicability.
        resolved: ResolvedProperty,
    },
    /// Property resolved to a value range, which is rejected without midpoint snapping.
    RangeRejected {
        /// Resolved range property record.
        resolved: ResolvedProperty,
    },
    /// Property resolved to an ordered array, which cannot be reduced to a scalar.
    OrderedArrayRejected {
        /// Resolved array property record.
        resolved: ResolvedProperty,
    },
    /// Property resolved to an explicit `PropertyValue::Unknown`.
    UnknownValue {
        /// Resolved unknown property record.
        resolved: ResolvedProperty,
    },
    /// No observation exists for this property on the record.
    Missing,
    /// Applicability could not be evaluated because required `QueryContext` fields were omitted.
    MissingContext {
        /// Names of missing `QueryContext` fields.
        fields: Vec<String>,
    },
    /// No observation applies to the queried operating or geometric conditions.
    UnsupportedCondition {
        /// Description of the condition mismatch.
        condition: String,
    },
    /// Multiple observations with tied bases matched without disambiguation.
    Ambiguous {
        /// Number of conflicting candidate observations.
        count: usize,
    },
    /// Multiple observations under the same basis reported disagreeing values.
    Conflicting {
        /// Summary of the disagreement.
        detail: String,
    },
    /// Another catalog, unit, or validation error occurred while resolving the property.
    Invalid {
        /// Underlying catalog error.
        error: CatalogError,
    },
}

/// Readiness status of one required property within a [`ReadinessReport`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropertyRequirementStatus {
    /// Required engineering quantity kind.
    pub property: QuantityKind,
    /// Detailed resolution outcome under the queried context.
    pub outcome: PropertyOutcome,
    /// `true` when the property resolved to a physically valid scalar for the profile.
    pub satisfied: bool,
}

/// Readiness report summarizing lifecycle gating, per-property outcomes, and physics checks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadinessReport {
    /// Evaluated consumer profile.
    pub profile: ReadinessProfile,
    /// Canonical catalog record identifier.
    pub record_id: QualifiedId,
    /// Evaluated catalog record revision.
    pub record_revision: RecordRevision,
    /// Lifecycle state of the evaluated catalog record.
    pub lifecycle: LifecycleState,
    /// `true` iff lifecycle allows simulation, all required properties are satisfied, and physics checks pass.
    pub ready: bool,
    /// Per-property requirement statuses in profile order.
    pub properties: Vec<PropertyRequirementStatus>,
    /// Lifecycle or physics reasons preventing `ready == true`.
    pub blocking_reasons: Vec<String>,
}

/// Caller-supplied metadata and non-catalog fields required to adapt a catalog record into [`SolidMaterial`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolidAdaptationInputs {
    /// Optional legacy `MaterialId` override (defaults to the catalog record's slug).
    pub id: Option<MaterialId>,
    /// Optional display name override (defaults to localized catalog label).
    pub name: Option<String>,
    /// Optional BCP 47 locale tag used when resolving localized labels if `name` is `None`.
    pub locale: Option<String>,
    /// Optional material category override (defaults to `CatalogRecord::category`).
    pub category: Option<MaterialCategory>,
    /// Maximum continuous service temperature in Kelvin (`> 0`).
    pub max_service_temp_k: f64,
    /// Physically based rendering surface appearance parameters.
    pub appearance: PbrAppearance,
    /// Optional plasticity constitutive law.
    pub plastic: Option<PlasticLaw>,
    /// Optional hyperelastic constitutive law.
    pub hyperelastic: Option<HyperelasticLaw>,
    /// Optional strength or fatigue failure criterion.
    pub failure: Option<FailureCriterion>,
    /// Optional additive manufacturing specification.
    pub print_spec: Option<PrintProcessSpec>,
    /// Optional AEC/BIM properties.
    pub aec: Option<AecProperties>,
    /// Optional CAM machinability specification.
    pub machinability: Option<MachinabilitySpec>,
}

impl SolidAdaptationInputs {
    /// Constructs minimal adaptation inputs from `max_service_temp_k` and `appearance`.
    pub fn new(max_service_temp_k: f64, appearance: PbrAppearance) -> Self {
        Self {
            id: None,
            name: None,
            locale: None,
            category: None,
            max_service_temp_k,
            appearance,
            plastic: None,
            hyperelastic: None,
            failure: None,
            print_spec: None,
            aec: None,
            machinability: None,
        }
    }

    /// Validates caller-supplied inputs (`id`, `name`, `max_service_temp_k`, `appearance`, and optional specs).
    pub fn validate(&self, subject: &str) -> CatalogResult<()> {
        if let Some(ref id) = self.id {
            id.validate().map_err(|err| map_matr_error(subject, err))?;
        }
        if let Some(ref name) = self.name
            && name.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: format!("SolidAdaptationInputs[{subject}].name"),
            });
        }
        check_positive("max_service_temp_k", self.max_service_temp_k)
            .map_err(|err| map_matr_error(subject, err))?;
        self.appearance
            .validate()
            .map_err(|err| map_matr_error(subject, err))?;
        if let Some(ref plastic) = self.plastic {
            plastic
                .validate()
                .map_err(|err| map_matr_error(subject, err))?;
        }
        if let Some(ref hyper) = self.hyperelastic {
            hyper
                .validate()
                .map_err(|err| map_matr_error(subject, err))?;
        }
        if let Some(ref failure) = self.failure {
            failure
                .validate()
                .map_err(|err| map_matr_error(subject, err))?;
        }
        if let Some(ref print_spec) = self.print_spec {
            print_spec
                .validate()
                .map_err(|err| map_matr_error(subject, err))?;
        }
        if let Some(ref aec) = self.aec {
            aec.validate().map_err(|err| map_matr_error(subject, err))?;
        }
        if let Some(ref mach) = self.machinability {
            mach.validate()
                .map_err(|err| map_matr_error(subject, err))?;
        }
        Ok(())
    }
}

/// Evaluates whether a catalog record satisfies a [`ReadinessProfile`] under `ctx`, `preferred_basis`,
/// and `jurisdiction`.
///
/// Rejects `LifecycleState::Deprecated` with [`CatalogError::UnsupportedCondition`].
/// `LifecycleState::Indexed` records are evaluated across all required properties and returned with
/// `ready = false`.
pub fn evaluate_profile(
    catalog: &MaterialCatalog,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    profile: ReadinessProfile,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<ReadinessReport> {
    let (_, _, record) = catalog.locate_record_with_pack(id, revision)?;
    let mut blocking_reasons = Vec::new();
    if let Some(lifecycle_reason) = check_lifecycle_for_evaluation(record)? {
        blocking_reasons.push(lifecycle_reason);
    }

    let mut properties = Vec::new();
    let mut e_pa_opt = None;
    let mut nu_opt = None;

    for prop in profile.required_properties() {
        let res = catalog.resolve_property(
            &record.id,
            Some(&record.revision),
            &prop,
            ctx,
            preferred_basis,
            jurisdiction,
        );
        let (outcome, mut satisfied) = outcome_from_resolution(res, &prop);

        if let PropertyOutcome::Scalar { si_value, .. } = &outcome {
            match prop {
                QuantityKind::Density => {
                    if let Err(err) = check_positive("density_kg_m3", *si_value) {
                        satisfied = false;
                        blocking_reasons.push(err.to_string());
                    }
                }
                QuantityKind::ElasticModulus => {
                    e_pa_opt = Some(*si_value);
                    if let Err(err) = check_positive("e_pa", *si_value) {
                        satisfied = false;
                        blocking_reasons.push(err.to_string());
                    }
                }
                QuantityKind::PoissonRatio => {
                    nu_opt = Some(*si_value);
                    let law = ElasticLaw::Isotropic {
                        e_pa: 1.0,
                        nu: *si_value,
                    };
                    if let Err(err) = law.validate_positive_definite() {
                        satisfied = false;
                        blocking_reasons.push(err.to_string());
                    }
                }
                _ => {}
            }
        }

        properties.push(PropertyRequirementStatus {
            property: prop,
            outcome,
            satisfied,
        });
    }

    if matches!(
        profile,
        ReadinessProfile::LinearIsotropicFea | ReadinessProfile::LinearIsotropicFeaWithMass
    ) && let (Some(e_pa), Some(nu)) = (e_pa_opt, nu_opt)
        && e_pa > 0.0
        && nu > -1.0
        && nu < 0.5
    {
        let law = ElasticLaw::Isotropic { e_pa, nu };
        if let Err(err) = law.validate_positive_definite() {
            blocking_reasons.push(err.to_string());
        }
    }

    let lifecycle_ok = matches!(
        record.lifecycle,
        LifecycleState::SolverReady | LifecycleState::Generic
    );
    let ready =
        lifecycle_ok && properties.iter().all(|p| p.satisfied) && blocking_reasons.is_empty();

    Ok(ReadinessReport {
        profile,
        record_id: record.id.clone(),
        record_revision: record.revision.clone(),
        lifecycle: record.lifecycle.clone(),
        ready,
        properties,
        blocking_reasons,
    })
}

/// Resolves validated CAD mass properties (`density_kg_m3 > 0`) for a solver-ready catalog record.
pub fn resolve_cad_mass(
    catalog: &MaterialCatalog,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<CadMassData> {
    let (_, _, record) = catalog.locate_record_with_pack(id, revision)?;
    check_lifecycle_for_extraction(record)?;
    resolve_cad_mass_for_record(catalog, record, ctx, preferred_basis, jurisdiction)
}

/// Resolves validated linear isotropic elastic properties (`E > 0`, `-1 < nu < 0.5`) for a
/// solver-ready catalog record.
pub fn resolve_linear_isotropic_fea(
    catalog: &MaterialCatalog,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<LinearIsotropicFeaData> {
    let (_, _, record) = catalog.locate_record_with_pack(id, revision)?;
    check_lifecycle_for_extraction(record)?;
    resolve_linear_isotropic_fea_for_record(catalog, record, ctx, preferred_basis, jurisdiction)
}

/// Resolves validated linear isotropic elasticity and mass density for a solver-ready catalog record.
pub fn resolve_linear_isotropic_fea_with_mass(
    catalog: &MaterialCatalog,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<LinearIsotropicFeaWithMassData> {
    let (_, _, record) = catalog.locate_record_with_pack(id, revision)?;
    check_lifecycle_for_extraction(record)?;
    let fea = resolve_linear_isotropic_fea_for_record(
        catalog,
        record,
        ctx,
        preferred_basis,
        jurisdiction,
    )?;
    let mass = resolve_cad_mass_for_record(catalog, record, ctx, preferred_basis, jurisdiction)?;

    Ok(LinearIsotropicFeaWithMassData {
        record_id: fea.record_id,
        record_revision: fea.record_revision,
        density_kg_m3: mass.density_kg_m3,
        e_pa: fea.e_pa,
        nu: fea.nu,
        elastic: fea.elastic,
        density: mass.density,
        elastic_modulus: fea.elastic_modulus,
        poisson_ratio: fea.poisson_ratio,
    })
}

/// Adapts a solver-ready catalog record into a fully validated [`SolidMaterial`] when all required
/// mechanical and thermal properties resolve as valid scalars and `inputs` validate.
pub fn to_solid_material(
    catalog: &MaterialCatalog,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
    inputs: &SolidAdaptationInputs,
) -> CatalogResult<SolidMaterial> {
    let (_, pack, record) = catalog.locate_record_with_pack(id, revision)?;
    check_lifecycle_for_extraction(record)?;
    let subject = record.id.as_str();
    inputs.validate(subject)?;

    let fea = resolve_linear_isotropic_fea_for_record(
        catalog,
        record,
        ctx,
        preferred_basis,
        jurisdiction,
    )?;
    let mass = resolve_cad_mass_for_record(catalog, record, ctx, preferred_basis, jurisdiction)?;

    let (conductivity_w_mk, _) = resolve_scalar_property(
        catalog,
        &record.id,
        &record.revision,
        &QuantityKind::ThermalConductivity,
        ctx,
        preferred_basis,
        jurisdiction,
    )?;
    let (specific_heat_j_kgk, _) = resolve_scalar_property(
        catalog,
        &record.id,
        &record.revision,
        &QuantityKind::SpecificHeat,
        ctx,
        preferred_basis,
        jurisdiction,
    )?;
    let (thermal_expansion_1_k, _) = resolve_scalar_property(
        catalog,
        &record.id,
        &record.revision,
        &QuantityKind::ThermalExpansion,
        ctx,
        preferred_basis,
        jurisdiction,
    )?;

    let thermal = ThermalProperties {
        conductivity_w_mk,
        specific_heat_j_kgk,
        thermal_expansion_1_k,
        max_service_temp_k: inputs.max_service_temp_k,
    };
    thermal
        .validate()
        .map_err(|err| map_matr_error(subject, err))?;

    let mat_id = match &inputs.id {
        Some(custom_id) => custom_id.clone(),
        None => MaterialId::new(record.id.slug()).map_err(|err| map_matr_error(subject, err))?,
    };
    let name = match &inputs.name {
        Some(custom_name) => custom_name.clone(),
        None => resolve_localized(
            &record.labels,
            inputs.locale.as_deref(),
            &pack.manifest.default_locale,
            &record.id,
        )
        .to_owned(),
    };

    let solid = SolidMaterial {
        id: mat_id,
        name,
        category: inputs.category.unwrap_or(record.category),
        density_kg_m3: mass.density_kg_m3,
        elastic: fea.elastic,
        plastic: inputs.plastic.clone(),
        hyperelastic: inputs.hyperelastic.clone(),
        failure: inputs.failure.clone(),
        thermal,
        print_spec: inputs.print_spec,
        aec: inputs.aec.clone(),
        machinability: inputs.machinability,
        appearance: inputs.appearance,
    };
    solid
        .validate()
        .map_err(|err| map_matr_error(subject, err))?;
    Ok(solid)
}

fn check_lifecycle_for_evaluation(record: &CatalogRecord) -> CatalogResult<Option<String>> {
    match &record.lifecycle {
        LifecycleState::Deprecated {
            superseded_by,
            reason,
        } => {
            let suffix = superseded_by
                .as_ref()
                .map_or_else(String::new, |id| format!("; superseded by `{id}`"));
            Err(CatalogError::UnsupportedCondition {
                condition: format!(
                    "catalog record `{}` is deprecated ({reason}){suffix}",
                    record.id
                ),
            })
        }
        LifecycleState::Indexed => Ok(Some(format!(
            "record `{}` has lifecycle state Indexed and is not solver-ready",
            record.id
        ))),
        LifecycleState::Generic | LifecycleState::SolverReady => Ok(None),
    }
}

fn check_lifecycle_for_extraction(record: &CatalogRecord) -> CatalogResult<()> {
    if let Some(reason) = check_lifecycle_for_evaluation(record)? {
        return Err(CatalogError::UnsupportedCondition { condition: reason });
    }
    Ok(())
}

fn resolve_cad_mass_for_record(
    catalog: &MaterialCatalog,
    record: &CatalogRecord,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<CadMassData> {
    let (density_kg_m3, density) = resolve_scalar_property(
        catalog,
        &record.id,
        &record.revision,
        &QuantityKind::Density,
        ctx,
        preferred_basis,
        jurisdiction,
    )?;
    check_positive("density_kg_m3", density_kg_m3)
        .map_err(|err| map_matr_error(record.id.as_str(), err))?;

    Ok(CadMassData {
        record_id: record.id.clone(),
        record_revision: record.revision.clone(),
        density_kg_m3,
        density,
    })
}

fn resolve_linear_isotropic_fea_for_record(
    catalog: &MaterialCatalog,
    record: &CatalogRecord,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<LinearIsotropicFeaData> {
    let (e_pa, elastic_modulus) = resolve_scalar_property(
        catalog,
        &record.id,
        &record.revision,
        &QuantityKind::ElasticModulus,
        ctx,
        preferred_basis,
        jurisdiction,
    )?;
    let (nu, poisson_ratio) = resolve_scalar_property(
        catalog,
        &record.id,
        &record.revision,
        &QuantityKind::PoissonRatio,
        ctx,
        preferred_basis,
        jurisdiction,
    )?;

    let elastic = ElasticLaw::Isotropic { e_pa, nu };
    elastic
        .validate_positive_definite()
        .map_err(|err| map_matr_error(record.id.as_str(), err))?;

    Ok(LinearIsotropicFeaData {
        record_id: record.id.clone(),
        record_revision: record.revision.clone(),
        e_pa,
        nu,
        elastic,
        elastic_modulus,
        poisson_ratio,
    })
}

fn resolve_scalar_property(
    catalog: &MaterialCatalog,
    record_id: &QualifiedId,
    revision: &RecordRevision,
    property: &QuantityKind,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<(f64, ResolvedProperty)> {
    let resolved = catalog.resolve_property(
        record_id,
        Some(revision),
        property,
        ctx,
        preferred_basis,
        jurisdiction,
    )?;
    extract_scalar_from_resolved(resolved, property)
}

fn extract_scalar_from_resolved(
    resolved: ResolvedProperty,
    expected_kind: &QuantityKind,
) -> CatalogResult<(f64, ResolvedProperty)> {
    match &resolved.value {
        PropertyValue::Scalar(uv) => {
            uv.validate()?;
            UnitSpec::from_symbol(&uv.original_unit)?.check_quantity(expected_kind)?;
            Ok((uv.si_value, resolved))
        }
        PropertyValue::Range { .. } => Err(CatalogError::UnsupportedModel {
            model: format!(
                "non-scalar range for `{expected_kind:?}` on `{}`: scalar value required",
                resolved.record_id
            ),
        }),
        PropertyValue::OrderedArray(_) => Err(CatalogError::UnsupportedModel {
            model: format!(
                "non-scalar ordered array for `{expected_kind:?}` on `{}`: scalar value required",
                resolved.record_id
            ),
        }),
        PropertyValue::Unknown => Err(CatalogError::MissingData {
            item: format!(
                "scalar `{expected_kind:?}` on `{}` (resolved as Unknown)",
                resolved.record_id
            ),
        }),
    }
}

fn outcome_from_resolution(
    res: CatalogResult<ResolvedProperty>,
    expected_kind: &QuantityKind,
) -> (PropertyOutcome, bool) {
    match res {
        Ok(resolved) => match &resolved.value {
            PropertyValue::Scalar(uv) => {
                if let Err(err) = uv.validate().and_then(|()| {
                    UnitSpec::from_symbol(&uv.original_unit)?.check_quantity(expected_kind)
                }) {
                    return (PropertyOutcome::Invalid { error: err }, false);
                }
                let si_value = uv.si_value;
                (PropertyOutcome::Scalar { si_value, resolved }, true)
            }
            PropertyValue::Range { .. } => (PropertyOutcome::RangeRejected { resolved }, false),
            PropertyValue::OrderedArray(_) => {
                (PropertyOutcome::OrderedArrayRejected { resolved }, false)
            }
            PropertyValue::Unknown => (PropertyOutcome::UnknownValue { resolved }, false),
        },
        Err(CatalogError::MissingData { .. }) => (PropertyOutcome::Missing, false),
        Err(CatalogError::MissingContext { fields }) => {
            (PropertyOutcome::MissingContext { fields }, false)
        }
        Err(CatalogError::UnsupportedCondition { condition }) => {
            (PropertyOutcome::UnsupportedCondition { condition }, false)
        }
        Err(CatalogError::AmbiguousMatch { count, .. }) => {
            (PropertyOutcome::Ambiguous { count }, false)
        }
        Err(CatalogError::ConflictingSources { detail, .. }) => {
            (PropertyOutcome::Conflicting { detail }, false)
        }
        Err(error) => (PropertyOutcome::Invalid { error }, false),
    }
}

fn map_matr_error(subject: &str, err: MatrError) -> CatalogError {
    CatalogError::PackValidation {
        pack: subject.to_owned(),
        reason: err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::catalog::applicability::Applicability;
    use crate::catalog::evidence::{EvidenceRecord, RedistributionStatus};
    use crate::catalog::identity::{PackReleaseVersion, ProductForm, StandardRef, StandardRole};
    use crate::catalog::localization::{LocalizedTerms, LocalizedText};
    use crate::catalog::pack::{
        CURRENT_SCHEMA_VERSION, CatalogPack, PackManifest, PropertyObservation,
    };
    use crate::catalog::quantity::UnitValue;

    fn scalar_obs(
        property: QuantityKind,
        value: f64,
        unit_sym: &str,
        form: ProductForm,
    ) -> Result<PropertyObservation, Box<dyn std::error::Error>> {
        let unit = UnitSpec::from_symbol(unit_sym)?;
        Ok(PropertyObservation {
            property,
            basis: ValueBasis::Nominal,
            value: PropertyValue::Scalar(UnitValue::from_unit(value, &unit, Some(3))?),
            applicability: Applicability {
                form: Some(form),
                ..Applicability::default()
            },
            evidence_id: "ev_nom".to_owned(),
            jurisdiction: None,
        })
    }

    fn build_record(
        id: &str,
        lifecycle: LifecycleState,
        observations: Vec<PropertyObservation>,
    ) -> Result<CatalogRecord, Box<dyn std::error::Error>> {
        Ok(CatalogRecord {
            id: QualifiedId::new(id)?,
            revision: RecordRevision::new("2025.1")?,
            grade: "6061-T6".to_owned(),
            category: MaterialCategory::Metal,
            form: ProductForm::Plate,
            lifecycle,
            labels: LocalizedText {
                default: "Aluminum 6061-T6".to_owned(),
                translations: BTreeMap::new(),
            },
            synonyms: LocalizedTerms::default(),
            standards: vec![StandardRef {
                organization: "ASTM".to_owned(),
                code: "ASTM B209".to_owned(),
                edition: Some("2022".to_owned()),
                clause: None,
                role: StandardRole::Normative,
            }],
            relationships: Vec::new(),
            observations,
            extensions: BTreeMap::new(),
        })
    }

    fn build_pack(records: Vec<CatalogRecord>) -> Result<CatalogPack, Box<dyn std::error::Error>> {
        let mut evidence = BTreeMap::new();
        let _ = evidence.insert(
            "ev_nom".to_owned(),
            EvidenceRecord {
                source_id: "asm_handbook".to_owned(),
                standard: None,
                basis: ValueBasis::Nominal,
                redistribution: RedistributionStatus::StandardExcerpt,
                sample_count: None,
                test_method: None,
                citation: None,
                notes: None,
            },
        );
        Ok(CatalogPack {
            manifest: PackManifest {
                pack_id: "org.mlrust.profiletest".to_owned(),
                schema_version: CURRENT_SCHEMA_VERSION,
                version: PackReleaseVersion::new(1, 0, 0, None)?,
                publisher: "ML-Rust".to_owned(),
                namespaces: vec!["org.mlrust.profiletest".to_owned()],
                jurisdictions: Vec::new(),
                locales: vec!["en".to_owned()],
                default_locale: "en".to_owned(),
                data_license: "Apache-2.0".to_owned(),
                dependencies: Vec::new(),
                digest: None,
                description: None,
            },
            evidence,
            extension_defs: BTreeMap::new(),
            jurisdictions: BTreeMap::new(),
            records,
        })
    }

    fn complete_al6061_observations() -> Result<Vec<PropertyObservation>, Box<dyn std::error::Error>>
    {
        Ok(vec![
            scalar_obs(QuantityKind::Density, 2.70, "g/cm3", ProductForm::Plate)?,
            scalar_obs(
                QuantityKind::ElasticModulus,
                68.9,
                "GPa",
                ProductForm::Plate,
            )?,
            scalar_obs(QuantityKind::PoissonRatio, 0.33, "1", ProductForm::Plate)?,
            scalar_obs(
                QuantityKind::ThermalConductivity,
                167.0,
                "W/(m*K)",
                ProductForm::Plate,
            )?,
            scalar_obs(
                QuantityKind::SpecificHeat,
                896.0,
                "J/(kg*K)",
                ProductForm::Plate,
            )?,
            scalar_obs(
                QuantityKind::ThermalExpansion,
                23.6e-6,
                "1/K",
                ProductForm::Plate,
            )?,
        ])
    }

    #[test]
    fn profiles_resolve_and_adapt_complete_solver_ready_record()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut catalog = MaterialCatalog::new();
        let rec = build_record(
            "org.mlrust.profiletest:al_6061_t6",
            LifecycleState::SolverReady,
            complete_al6061_observations()?,
        )?;
        catalog.load_pack(build_pack(vec![rec])?)?;

        let id = QualifiedId::new("org.mlrust.profiletest:al_6061_t6")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };

        for profile in [
            ReadinessProfile::CadMass,
            ReadinessProfile::LinearIsotropicFea,
            ReadinessProfile::LinearIsotropicFeaWithMass,
        ] {
            let report = evaluate_profile(&catalog, &id, None, profile, &ctx, None, None)?;
            assert!(
                report.ready,
                "expected profile {profile:?} ready: {report:?}"
            );
            assert!(report.blocking_reasons.is_empty());
            assert!(report.properties.iter().all(|p| p.satisfied));
        }

        let mass = resolve_cad_mass(&catalog, &id, None, &ctx, None, None)?;
        assert!((mass.density_kg_m3 - 2_700.0).abs() < 1e-6);

        let fea = resolve_linear_isotropic_fea(&catalog, &id, None, &ctx, None, None)?;
        assert!((fea.e_pa - 68.9e9).abs() < 1.0);
        assert!((fea.nu - 0.33).abs() < 1e-12);
        fea.elastic.validate_positive_definite()?;

        let fea_mass =
            resolve_linear_isotropic_fea_with_mass(&catalog, &id, None, &ctx, None, None)?;
        assert!((fea_mass.density_kg_m3 - 2_700.0).abs() < 1e-6);
        assert!((fea_mass.e_pa - 68.9e9).abs() < 1.0);

        let inputs = SolidAdaptationInputs::new(
            450.0,
            PbrAppearance {
                base_color_rgb: [0.80, 0.82, 0.85],
                metallic: 0.95,
                roughness: 0.28,
            },
        );
        let solid = to_solid_material(&catalog, &id, None, &ctx, None, None, &inputs)?;
        solid.validate()?;
        assert_eq!(solid.id.as_str(), "al_6061_t6");
        assert_eq!(solid.name, "Aluminum 6061-T6");
        assert!((solid.density_kg_m3 - 2_700.0).abs() < 1e-6);
        assert!((solid.thermal.conductivity_w_mk - 167.0).abs() < 1e-9);
        assert!((solid.thermal.max_service_temp_k - 450.0).abs() < 1e-9);
        Ok(())
    }

    #[test]
    fn lifecycle_gating_indexed_vs_solver_ready_vs_deprecated()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut catalog = MaterialCatalog::new();
        let indexed_rec = build_record(
            "org.mlrust.profiletest:indexed_steel",
            LifecycleState::Indexed,
            vec![scalar_obs(
                QuantityKind::Density,
                7_850.0,
                "kg/m3",
                ProductForm::Plate,
            )?],
        )?;
        let deprecated_rec = build_record(
            "org.mlrust.profiletest:old_steel",
            LifecycleState::Deprecated {
                superseded_by: Some(QualifiedId::new("org.mlrust.profiletest:indexed_steel")?),
                reason: "Withdrawn edition".to_owned(),
            },
            complete_al6061_observations()?,
        )?;
        catalog.load_pack(build_pack(vec![indexed_rec, deprecated_rec])?)?;

        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };
        let indexed_id = QualifiedId::new("org.mlrust.profiletest:indexed_steel")?;
        let indexed_report = evaluate_profile(
            &catalog,
            &indexed_id,
            None,
            ReadinessProfile::CadMass,
            &ctx,
            None,
            None,
        )?;
        assert!(!indexed_report.ready);
        assert!(!indexed_report.blocking_reasons.is_empty());
        assert!(indexed_report.properties[0].satisfied);

        assert!(matches!(
            resolve_cad_mass(&catalog, &indexed_id, None, &ctx, None, None),
            Err(CatalogError::UnsupportedCondition { .. })
        ));

        let dep_id = QualifiedId::new("org.mlrust.profiletest:old_steel")?;
        assert!(matches!(
            evaluate_profile(
                &catalog,
                &dep_id,
                None,
                ReadinessProfile::CadMass,
                &ctx,
                None,
                None
            ),
            Err(CatalogError::UnsupportedCondition { .. })
        ));
        assert!(matches!(
            resolve_linear_isotropic_fea(&catalog, &dep_id, None, &ctx, None, None),
            Err(CatalogError::UnsupportedCondition { .. })
        ));
        assert!(matches!(
            resolve_linear_isotropic_fea_with_mass(&catalog, &dep_id, None, &ctx, None, None),
            Err(CatalogError::UnsupportedCondition { .. })
        ));
        let inputs = SolidAdaptationInputs::new(
            450.0,
            PbrAppearance {
                base_color_rgb: [0.5, 0.5, 0.5],
                metallic: 0.9,
                roughness: 0.3,
            },
        );
        assert!(matches!(
            to_solid_material(&catalog, &dep_id, None, &ctx, None, None, &inputs),
            Err(CatalogError::UnsupportedCondition { .. })
        ));
        Ok(())
    }

    #[test]
    fn scalar_only_rejects_range_ordered_array_and_unknown_without_snapping()
    -> Result<(), Box<dyn std::error::Error>> {
        let gpa = UnitSpec::from_symbol("GPa")?;
        let one = UnitSpec::from_symbol("1")?;
        let mut catalog = MaterialCatalog::new();

        let range_rec = build_record(
            "org.mlrust.profiletest:range_mat",
            LifecycleState::SolverReady,
            vec![
                PropertyObservation {
                    property: QuantityKind::ElasticModulus,
                    basis: ValueBasis::Nominal,
                    value: PropertyValue::Range {
                        min: UnitValue::from_unit(190.0, &gpa, None)?,
                        max: UnitValue::from_unit(210.0, &gpa, None)?,
                    },
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_nom".to_owned(),
                    jurisdiction: None,
                },
                PropertyObservation {
                    property: QuantityKind::PoissonRatio,
                    basis: ValueBasis::Nominal,
                    value: PropertyValue::Unknown,
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_nom".to_owned(),
                    jurisdiction: None,
                },
                PropertyObservation {
                    property: QuantityKind::Density,
                    basis: ValueBasis::Nominal,
                    value: PropertyValue::OrderedArray(vec![
                        UnitValue::from_unit(7_800.0, &UnitSpec::from_symbol("kg/m3")?, None)?,
                        UnitValue::from_unit(7_900.0, &UnitSpec::from_symbol("kg/m3")?, None)?,
                    ]),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_nom".to_owned(),
                    jurisdiction: None,
                },
            ],
        )?;

        let zero_nu_rec = build_record(
            "org.mlrust.profiletest:bad_physics",
            LifecycleState::SolverReady,
            vec![
                scalar_obs(QuantityKind::Density, 0.0, "kg/m3", ProductForm::Plate)?,
                scalar_obs(
                    QuantityKind::ElasticModulus,
                    200.0,
                    "GPa",
                    ProductForm::Plate,
                )?,
                PropertyObservation {
                    property: QuantityKind::PoissonRatio,
                    basis: ValueBasis::Nominal,
                    value: PropertyValue::Scalar(UnitValue::from_unit(0.55, &one, None)?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_nom".to_owned(),
                    jurisdiction: None,
                },
            ],
        )?;
        let unknown_density_rec = build_record(
            "org.mlrust.profiletest:unknown_density",
            LifecycleState::SolverReady,
            vec![PropertyObservation {
                property: QuantityKind::Density,
                basis: ValueBasis::Nominal,
                value: PropertyValue::Unknown,
                applicability: Applicability {
                    form: Some(ProductForm::Plate),
                    ..Applicability::default()
                },
                evidence_id: "ev_nom".to_owned(),
                jurisdiction: None,
            }],
        )?;
        catalog.load_pack(build_pack(vec![
            range_rec,
            zero_nu_rec,
            unknown_density_rec,
        ])?)?;

        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };
        let range_id = QualifiedId::new("org.mlrust.profiletest:range_mat")?;
        let report = evaluate_profile(
            &catalog,
            &range_id,
            None,
            ReadinessProfile::LinearIsotropicFeaWithMass,
            &ctx,
            None,
            None,
        )?;
        assert!(!report.ready);
        assert!(matches!(
            report.properties[0].outcome,
            PropertyOutcome::RangeRejected { .. }
        ));
        assert!(matches!(
            report.properties[1].outcome,
            PropertyOutcome::UnknownValue { .. }
        ));
        assert!(matches!(
            report.properties[2].outcome,
            PropertyOutcome::OrderedArrayRejected { .. }
        ));

        assert!(matches!(
            resolve_linear_isotropic_fea(&catalog, &range_id, None, &ctx, None, None),
            Err(CatalogError::UnsupportedModel { .. })
        ));
        assert!(matches!(
            resolve_cad_mass(&catalog, &range_id, None, &ctx, None, None),
            Err(CatalogError::UnsupportedModel { .. })
        ));

        let unknown_id = QualifiedId::new("org.mlrust.profiletest:unknown_density")?;
        assert!(matches!(
            resolve_cad_mass(&catalog, &unknown_id, None, &ctx, None, None),
            Err(CatalogError::MissingData { .. })
        ));

        let bad_phys_id = QualifiedId::new("org.mlrust.profiletest:bad_physics")?;
        let phys_report = evaluate_profile(
            &catalog,
            &bad_phys_id,
            None,
            ReadinessProfile::LinearIsotropicFeaWithMass,
            &ctx,
            None,
            None,
        )?;
        assert!(!phys_report.ready);
        assert_eq!(phys_report.blocking_reasons.len(), 2);
        assert!(matches!(
            resolve_cad_mass(&catalog, &bad_phys_id, None, &ctx, None, None),
            Err(CatalogError::PackValidation { .. })
        ));
        assert!(matches!(
            resolve_linear_isotropic_fea(&catalog, &bad_phys_id, None, &ctx, None, None),
            Err(CatalogError::PackValidation { .. })
        ));
        Ok(())
    }

    #[test]
    fn to_solid_material_rejects_incomplete_thermal_non_positive_and_bad_pbr()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut catalog = MaterialCatalog::new();
        let no_thermal = build_record(
            "org.mlrust.profiletest:mech_only",
            LifecycleState::SolverReady,
            vec![
                scalar_obs(QuantityKind::Density, 7_850.0, "kg/m3", ProductForm::Plate)?,
                scalar_obs(
                    QuantityKind::ElasticModulus,
                    210.0,
                    "GPa",
                    ProductForm::Plate,
                )?,
                scalar_obs(QuantityKind::PoissonRatio, 0.30, "1", ProductForm::Plate)?,
            ],
        )?;
        let mut bad_thermal_obs = complete_al6061_observations()?;
        bad_thermal_obs[3] = scalar_obs(
            QuantityKind::ThermalConductivity,
            0.0,
            "W/(m*K)",
            ProductForm::Plate,
        )?;
        let bad_thermal = build_record(
            "org.mlrust.profiletest:zero_k",
            LifecycleState::SolverReady,
            bad_thermal_obs,
        )?;
        let valid_full = build_record(
            "org.mlrust.profiletest:full_al",
            LifecycleState::SolverReady,
            complete_al6061_observations()?,
        )?;
        catalog.load_pack(build_pack(vec![no_thermal, bad_thermal, valid_full])?)?;

        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };
        let valid_inputs = SolidAdaptationInputs::new(
            450.0,
            PbrAppearance {
                base_color_rgb: [0.8, 0.8, 0.8],
                metallic: 0.9,
                roughness: 0.3,
            },
        );

        let mech_id = QualifiedId::new("org.mlrust.profiletest:mech_only")?;
        assert!(matches!(
            to_solid_material(&catalog, &mech_id, None, &ctx, None, None, &valid_inputs),
            Err(CatalogError::MissingData { .. })
        ));

        let zero_k_id = QualifiedId::new("org.mlrust.profiletest:zero_k")?;
        assert!(matches!(
            to_solid_material(&catalog, &zero_k_id, None, &ctx, None, None, &valid_inputs),
            Err(CatalogError::PackValidation { .. })
        ));

        let full_id = QualifiedId::new("org.mlrust.profiletest:full_al")?;
        let bad_pbr = SolidAdaptationInputs::new(
            450.0,
            PbrAppearance {
                base_color_rgb: [0.8, 0.8, 0.8],
                metallic: 1.5,
                roughness: 0.3,
            },
        );
        assert!(matches!(
            to_solid_material(&catalog, &full_id, None, &ctx, None, None, &bad_pbr),
            Err(CatalogError::PackValidation { .. })
        ));

        let bad_temp = SolidAdaptationInputs::new(
            0.0,
            PbrAppearance {
                base_color_rgb: [0.8, 0.8, 0.8],
                metallic: 0.9,
                roughness: 0.3,
            },
        );
        assert!(matches!(
            to_solid_material(&catalog, &full_id, None, &ctx, None, None, &bad_temp),
            Err(CatalogError::PackValidation { .. })
        ));
        Ok(())
    }
}
