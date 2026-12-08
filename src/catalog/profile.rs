//! Readiness profile evaluation, scalar solver extraction, and `SolidMaterial` adaptation.

use serde::{Deserialize, Serialize};

use crate::additive::PrintProcessSpec;
use crate::catalog::applicability::QueryContext;
use crate::catalog::error::{CatalogError, CatalogResult};
use crate::catalog::evidence::{PropertyValue, ValueBasis};
use crate::catalog::identity::{LifecycleState, QualifiedId, RecordRevision};
use crate::catalog::localization::{normalize_locale_tag, resolve_localized};
use crate::catalog::pack::{CatalogPack, CatalogRecord};
use crate::catalog::quantity::{QuantityKind, UnitSpec};
use crate::catalog::resolver::{
    MaterialCatalog, ObservationSource, ResolvedProperty, resolve_observations,
};
use crate::catalog::snapshot::{ProjectSnapshot, SNAPSHOT_SCHEMA_VERSION};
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

    /// Validates caller-supplied inputs (`id`, `name`, `locale`, `max_service_temp_k`, `appearance`, and optional specs).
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
        if let Some(ref locale) = self.locale {
            let _ = normalize_locale_tag(locale)?;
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
    let (pack_id, pack, record) = catalog.locate_record_with_pack(id, revision)?;
    evaluate_profile_with_resolver(
        record.id.clone(),
        record.revision.clone(),
        record.lifecycle.clone(),
        profile,
        |prop| {
            resolve_property_in_record(
                catalog,
                pack_id,
                pack,
                record,
                prop,
                ctx,
                preferred_basis,
                jurisdiction,
            )
        },
    )
}

/// Evaluates whether a material record or override satisfies a [`ReadinessProfile`] using a
/// [`ProjectSnapshot`] and optional [`MaterialCatalog`].
///
/// Uses snapshot overrides and cached entries offline (`catalog = None`) and falls back to
/// `catalog` (after pinned-pack verification) for uncached properties. Rejects deprecated
/// records with [`CatalogError::UnsupportedCondition`].
#[allow(clippy::too_many_arguments)]
pub fn evaluate_profile_in_snapshot(
    snapshot: &ProjectSnapshot,
    catalog: Option<&MaterialCatalog>,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    profile: ReadinessProfile,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<ReadinessReport> {
    let meta = resolve_snapshot_target_meta(snapshot, catalog, id, revision)?;
    let query_rev = meta.query_revision.as_ref();
    evaluate_profile_with_resolver(
        meta.record_id.clone(),
        meta.record_revision,
        meta.lifecycle,
        profile,
        |prop| {
            snapshot.resolve_from_snapshot(
                catalog,
                &meta.record_id,
                query_rev,
                prop,
                ctx,
                preferred_basis,
                jurisdiction,
            )
        },
    )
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
    let (pack_id, pack, record) = catalog.locate_record_with_pack(id, revision)?;
    check_lifecycle_for_extraction_state(&record.id, &record.lifecycle)?;
    resolve_cad_mass_with_resolver(record.id.clone(), record.revision.clone(), |prop| {
        resolve_property_in_record(
            catalog,
            pack_id,
            pack,
            record,
            prop,
            ctx,
            preferred_basis,
            jurisdiction,
        )
    })
}

/// Resolves validated CAD mass properties (`density_kg_m3 > 0`) using a [`ProjectSnapshot`] and
/// optional [`MaterialCatalog`].
pub fn resolve_cad_mass_in_snapshot(
    snapshot: &ProjectSnapshot,
    catalog: Option<&MaterialCatalog>,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<CadMassData> {
    let meta = resolve_snapshot_target_meta(snapshot, catalog, id, revision)?;
    check_lifecycle_for_extraction_state(&meta.record_id, &meta.lifecycle)?;
    let query_rev = meta.query_revision.as_ref();
    resolve_cad_mass_with_resolver(meta.record_id.clone(), meta.record_revision, |prop| {
        snapshot.resolve_from_snapshot(
            catalog,
            &meta.record_id,
            query_rev,
            prop,
            ctx,
            preferred_basis,
            jurisdiction,
        )
    })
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
    let (pack_id, pack, record) = catalog.locate_record_with_pack(id, revision)?;
    check_lifecycle_for_extraction_state(&record.id, &record.lifecycle)?;
    resolve_linear_isotropic_fea_with_resolver(record.id.clone(), record.revision.clone(), |prop| {
        resolve_property_in_record(
            catalog,
            pack_id,
            pack,
            record,
            prop,
            ctx,
            preferred_basis,
            jurisdiction,
        )
    })
}

/// Resolves validated linear isotropic elastic properties (`E > 0`, `-1 < nu < 0.5`) using a
/// [`ProjectSnapshot`] and optional [`MaterialCatalog`].
pub fn resolve_linear_isotropic_fea_in_snapshot(
    snapshot: &ProjectSnapshot,
    catalog: Option<&MaterialCatalog>,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<LinearIsotropicFeaData> {
    let meta = resolve_snapshot_target_meta(snapshot, catalog, id, revision)?;
    check_lifecycle_for_extraction_state(&meta.record_id, &meta.lifecycle)?;
    let query_rev = meta.query_revision.as_ref();
    resolve_linear_isotropic_fea_with_resolver(
        meta.record_id.clone(),
        meta.record_revision,
        |prop| {
            snapshot.resolve_from_snapshot(
                catalog,
                &meta.record_id,
                query_rev,
                prop,
                ctx,
                preferred_basis,
                jurisdiction,
            )
        },
    )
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
    let (pack_id, pack, record) = catalog.locate_record_with_pack(id, revision)?;
    check_lifecycle_for_extraction_state(&record.id, &record.lifecycle)?;
    resolve_linear_isotropic_fea_with_mass_with_resolver(
        record.id.clone(),
        record.revision.clone(),
        |prop| {
            resolve_property_in_record(
                catalog,
                pack_id,
                pack,
                record,
                prop,
                ctx,
                preferred_basis,
                jurisdiction,
            )
        },
    )
}

/// Resolves validated linear isotropic elasticity and mass density using a [`ProjectSnapshot`] and
/// optional [`MaterialCatalog`].
pub fn resolve_linear_isotropic_fea_with_mass_in_snapshot(
    snapshot: &ProjectSnapshot,
    catalog: Option<&MaterialCatalog>,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<LinearIsotropicFeaWithMassData> {
    let meta = resolve_snapshot_target_meta(snapshot, catalog, id, revision)?;
    check_lifecycle_for_extraction_state(&meta.record_id, &meta.lifecycle)?;
    let query_rev = meta.query_revision.as_ref();
    resolve_linear_isotropic_fea_with_mass_with_resolver(
        meta.record_id.clone(),
        meta.record_revision,
        |prop| {
            snapshot.resolve_from_snapshot(
                catalog,
                &meta.record_id,
                query_rev,
                prop,
                ctx,
                preferred_basis,
                jurisdiction,
            )
        },
    )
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
    let (pack_id, pack, record) = catalog.locate_record_with_pack(id, revision)?;
    check_lifecycle_for_extraction_state(&record.id, &record.lifecycle)?;
    let subject = record.id.as_str();
    inputs.validate(subject)?;

    let mut resolve_prop = |prop: &QuantityKind| {
        resolve_property_in_record(
            catalog,
            pack_id,
            pack,
            record,
            prop,
            ctx,
            preferred_basis,
            jurisdiction,
        )
    };

    let fea = resolve_linear_isotropic_fea_with_resolver(
        record.id.clone(),
        record.revision.clone(),
        &mut resolve_prop,
    )?;
    let mass = resolve_cad_mass_with_resolver(
        record.id.clone(),
        record.revision.clone(),
        &mut resolve_prop,
    )?;

    let (conductivity_w_mk, _) =
        resolve_scalar_with(&QuantityKind::ThermalConductivity, &mut resolve_prop)?;
    let (specific_heat_j_kgk, _) =
        resolve_scalar_with(&QuantityKind::SpecificHeat, &mut resolve_prop)?;
    let (thermal_expansion_1_k, _) =
        resolve_scalar_with(&QuantityKind::ThermalExpansion, &mut resolve_prop)?;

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

struct SnapshotTargetMeta {
    record_id: QualifiedId,
    record_revision: RecordRevision,
    lifecycle: LifecycleState,
    query_revision: Option<RecordRevision>,
}

fn resolve_snapshot_target_meta(
    snapshot: &ProjectSnapshot,
    catalog: Option<&MaterialCatalog>,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
) -> CatalogResult<SnapshotTargetMeta> {
    if !snapshot
        .schema_version
        .is_compatible_with(SNAPSHOT_SCHEMA_VERSION)
    {
        return Err(CatalogError::UnsupportedSchema {
            version: snapshot.schema_version.to_string(),
            supported: SNAPSHOT_SCHEMA_VERSION.to_string(),
        });
    }

    if let Some(ov) = snapshot.find_override(id, revision)? {
        let (root_id, root_rev) = snapshot.override_root_parent(ov)?;
        if let Some(cat) = catalog
            && let Ok((_, _, root_rec)) = cat.locate_record_with_pack(root_id, root_rev)
            && matches!(root_rec.lifecycle, LifecycleState::Deprecated { .. })
        {
            let _ = check_lifecycle_for_evaluation_state(&root_rec.id, &root_rec.lifecycle)?;
        }
        return Ok(SnapshotTargetMeta {
            record_id: ov.id.clone(),
            record_revision: ov.revision.clone(),
            lifecycle: LifecycleState::SolverReady,
            query_revision: Some(ov.revision.clone()),
        });
    }

    match catalog {
        Some(cat) => {
            if snapshot.verify_pinned_packs(cat).is_ok() {
                let (_, _, record) = cat.locate_record_with_pack(id, revision)?;
                return Ok(SnapshotTargetMeta {
                    record_id: record.id.clone(),
                    record_revision: record.revision.clone(),
                    lifecycle: record.lifecycle.clone(),
                    query_revision: Some(record.revision.clone()),
                });
            }
            if let Some(cached_rev) = snapshot.saved_entry_revision(id, revision)? {
                if let Some(rec) = cat.get_exact(id, &cached_rev)
                    && matches!(rec.lifecycle, LifecycleState::Deprecated { .. })
                {
                    let _ = check_lifecycle_for_evaluation_state(&rec.id, &rec.lifecycle)?;
                }
                return Ok(SnapshotTargetMeta {
                    record_id: id.clone(),
                    record_revision: cached_rev,
                    lifecycle: LifecycleState::SolverReady,
                    query_revision: revision.cloned(),
                });
            }
            let (_, _, record) = cat.locate_record_with_pack(id, revision)?;
            Ok(SnapshotTargetMeta {
                record_id: record.id.clone(),
                record_revision: record.revision.clone(),
                lifecycle: record.lifecycle.clone(),
                query_revision: Some(record.revision.clone()),
            })
        }
        None => {
            let Some(cached_rev) = snapshot.saved_entry_revision(id, revision)? else {
                return Err(snapshot.missing_pinned_pack_offline(id));
            };
            Ok(SnapshotTargetMeta {
                record_id: id.clone(),
                record_revision: cached_rev,
                lifecycle: LifecycleState::SolverReady,
                query_revision: revision.cloned(),
            })
        }
    }
}

fn evaluate_profile_with_resolver(
    record_id: QualifiedId,
    record_revision: RecordRevision,
    lifecycle: LifecycleState,
    profile: ReadinessProfile,
    mut resolve_prop: impl FnMut(&QuantityKind) -> CatalogResult<ResolvedProperty>,
) -> CatalogResult<ReadinessReport> {
    let mut blocking_reasons = Vec::new();
    if let Some(lifecycle_reason) = check_lifecycle_for_evaluation_state(&record_id, &lifecycle)? {
        blocking_reasons.push(lifecycle_reason);
    }

    let mut properties = Vec::new();
    let mut e_pa_opt = None;
    let mut nu_opt = None;

    for prop in profile.required_properties() {
        let res = resolve_prop(&prop);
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
        lifecycle,
        LifecycleState::SolverReady | LifecycleState::Generic
    );
    let ready =
        lifecycle_ok && properties.iter().all(|p| p.satisfied) && blocking_reasons.is_empty();

    Ok(ReadinessReport {
        profile,
        record_id,
        record_revision,
        lifecycle,
        ready,
        properties,
        blocking_reasons,
    })
}

fn check_lifecycle_for_evaluation_state(
    id: &QualifiedId,
    lifecycle: &LifecycleState,
) -> CatalogResult<Option<String>> {
    match lifecycle {
        LifecycleState::Deprecated {
            superseded_by,
            reason,
        } => {
            let suffix = superseded_by
                .as_ref()
                .map_or_else(String::new, |rep| format!("; superseded by `{rep}`"));
            Err(CatalogError::UnsupportedCondition {
                condition: format!("catalog record `{id}` is deprecated ({reason}){suffix}"),
            })
        }
        LifecycleState::Indexed => Ok(Some(format!(
            "record `{id}` has lifecycle state Indexed and is not solver-ready"
        ))),
        LifecycleState::Generic | LifecycleState::SolverReady => Ok(None),
    }
}

fn check_lifecycle_for_extraction_state(
    id: &QualifiedId,
    lifecycle: &LifecycleState,
) -> CatalogResult<()> {
    if let Some(reason) = check_lifecycle_for_evaluation_state(id, lifecycle)? {
        return Err(CatalogError::UnsupportedCondition { condition: reason });
    }
    Ok(())
}

fn resolve_cad_mass_with_resolver(
    record_id: QualifiedId,
    record_revision: RecordRevision,
    mut resolve_prop: impl FnMut(&QuantityKind) -> CatalogResult<ResolvedProperty>,
) -> CatalogResult<CadMassData> {
    let (density_kg_m3, density) = resolve_scalar_with(&QuantityKind::Density, &mut resolve_prop)?;
    check_positive("density_kg_m3", density_kg_m3)
        .map_err(|err| map_matr_error(record_id.as_str(), err))?;

    Ok(CadMassData {
        record_id,
        record_revision,
        density_kg_m3,
        density,
    })
}

fn resolve_linear_isotropic_fea_with_resolver(
    record_id: QualifiedId,
    record_revision: RecordRevision,
    mut resolve_prop: impl FnMut(&QuantityKind) -> CatalogResult<ResolvedProperty>,
) -> CatalogResult<LinearIsotropicFeaData> {
    let (e_pa, elastic_modulus) =
        resolve_scalar_with(&QuantityKind::ElasticModulus, &mut resolve_prop)?;
    let (nu, poisson_ratio) = resolve_scalar_with(&QuantityKind::PoissonRatio, &mut resolve_prop)?;

    let elastic = ElasticLaw::Isotropic { e_pa, nu };
    elastic
        .validate_positive_definite()
        .map_err(|err| map_matr_error(record_id.as_str(), err))?;

    Ok(LinearIsotropicFeaData {
        record_id,
        record_revision,
        e_pa,
        nu,
        elastic,
        elastic_modulus,
        poisson_ratio,
    })
}

fn resolve_linear_isotropic_fea_with_mass_with_resolver(
    record_id: QualifiedId,
    record_revision: RecordRevision,
    mut resolve_prop: impl FnMut(&QuantityKind) -> CatalogResult<ResolvedProperty>,
) -> CatalogResult<LinearIsotropicFeaWithMassData> {
    let fea = resolve_linear_isotropic_fea_with_resolver(
        record_id.clone(),
        record_revision.clone(),
        &mut resolve_prop,
    )?;
    let mass = resolve_cad_mass_with_resolver(record_id, record_revision, &mut resolve_prop)?;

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

#[allow(clippy::too_many_arguments)]
fn resolve_property_in_record(
    catalog: &MaterialCatalog,
    pack_id: &str,
    pack: &CatalogPack,
    record: &CatalogRecord,
    property: &QuantityKind,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<ResolvedProperty> {
    resolve_observations(
        ObservationSource {
            record_id: &record.id,
            record_revision: &record.revision,
            pack_id,
            default_form: Some(&record.form),
            observations: &record.observations,
            evidence: &pack.evidence,
        },
        catalog.jurisdictions(),
        property,
        ctx,
        preferred_basis,
        jurisdiction,
    )
}

fn resolve_scalar_with(
    property: &QuantityKind,
    resolve_prop: &mut impl FnMut(&QuantityKind) -> CatalogResult<ResolvedProperty>,
) -> CatalogResult<(f64, ResolvedProperty)> {
    let resolved = resolve_prop(property)?;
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
                ..PbrAppearance::default()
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
                ..PbrAppearance::default()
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
                ..PbrAppearance::default()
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
                ..PbrAppearance::default()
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
                ..PbrAppearance::default()
            },
        );
        assert!(matches!(
            to_solid_material(&catalog, &full_id, None, &ctx, None, None, &bad_temp),
            Err(CatalogError::PackValidation { .. })
        ));
        Ok(())
    }

    #[test]
    fn snapshot_profile_evaluation_and_resolution_offline_and_with_override()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::snapshot::MaterialOverride;

        let mut catalog = MaterialCatalog::new();
        let rec = build_record(
            "org.mlrust.profiletest:al_6061_t6",
            LifecycleState::SolverReady,
            complete_al6061_observations()?,
        )?;
        catalog.load_pack(build_pack(vec![rec])?)?;

        let parent_id = QualifiedId::new("org.mlrust.profiletest:al_6061_t6")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };

        let mut snapshot = ProjectSnapshot::from_catalog(&catalog)?;
        let _ = snapshot.resolve_and_record(
            &catalog,
            &parent_id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;
        let _ = snapshot.resolve_and_record(
            &catalog,
            &parent_id,
            None,
            &QuantityKind::PoissonRatio,
            &ctx,
            None,
            None,
        )?;

        // Offline FEA-only profile succeeds using cached entries.
        let fea_report = evaluate_profile_in_snapshot(
            &snapshot,
            None,
            &parent_id,
            None,
            ReadinessProfile::LinearIsotropicFea,
            &ctx,
            None,
            None,
        )?;
        assert!(fea_report.ready);
        let offline_fea = resolve_linear_isotropic_fea_in_snapshot(
            &snapshot, None, &parent_id, None, &ctx, None, None,
        )?;
        assert!((offline_fea.e_pa - 68.9e9).abs() < 1.0);
        assert!((offline_fea.nu - 0.33).abs() < 1e-12);

        // Offline FEA+Mass fails on missing Density until Density is cached or supplied by override.
        let partial_report = evaluate_profile_in_snapshot(
            &snapshot,
            None,
            &parent_id,
            None,
            ReadinessProfile::LinearIsotropicFeaWithMass,
            &ctx,
            None,
            None,
        )?;
        assert!(!partial_report.ready);
        assert!(matches!(
            partial_report.properties[2].outcome,
            PropertyOutcome::Invalid {
                error: CatalogError::MissingPinnedPack { .. }
            }
        ));
        assert!(matches!(
            resolve_linear_isotropic_fea_with_mass_in_snapshot(
                &snapshot, None, &parent_id, None, &ctx, None, None
            ),
            Err(CatalogError::MissingPinnedPack { .. })
        ));

        // Online catalog fallback resolves uncached Density cleanly.
        let online_mass = resolve_cad_mass_in_snapshot(
            &snapshot,
            Some(&catalog),
            &parent_id,
            None,
            &ctx,
            None,
            None,
        )?;
        assert!((online_mass.density_kg_m3 - 2_700.0).abs() < 1e-6);

        // Local MaterialOverride supplies Density = 2.80 g/cm3 while E and nu fall back offline
        // to the parent's cached snapshot entries.
        let mut evidence = BTreeMap::new();
        let _ = evidence.insert(
            "ev_density".to_owned(),
            EvidenceRecord {
                source_id: "project_lab_2026".to_owned(),
                standard: None,
                basis: ValueBasis::Measured,
                redistribution: RedistributionStatus::Proprietary,
                sample_count: Some(3),
                test_method: None,
                citation: None,
                notes: None,
            },
        );
        let ov_id = QualifiedId::new("com.acme.project:al_6061_measured_density")?;
        snapshot.add_override(MaterialOverride {
            id: ov_id.clone(),
            revision: RecordRevision::new("1")?,
            parent_id: parent_id.clone(),
            parent_revision: Some(RecordRevision::new("2025.1")?),
            reason: "Measured billet density".to_owned(),
            author: "A. Engineer".to_owned(),
            observations: vec![PropertyObservation {
                property: QuantityKind::Density,
                basis: ValueBasis::Measured,
                value: PropertyValue::Scalar(UnitValue::from_unit(
                    2.80,
                    &UnitSpec::from_symbol("g/cm3")?,
                    Some(3),
                )?),
                applicability: Applicability {
                    form: Some(ProductForm::Plate),
                    ..Applicability::default()
                },
                evidence_id: "ev_density".to_owned(),
                jurisdiction: None,
            }],
            evidence,
        })?;

        let ov_report = evaluate_profile_in_snapshot(
            &snapshot,
            None,
            &ov_id,
            None,
            ReadinessProfile::LinearIsotropicFeaWithMass,
            &ctx,
            None,
            None,
        )?;
        assert!(ov_report.ready);
        assert_eq!(ov_report.record_id, ov_id);

        let ov_fea_mass = resolve_linear_isotropic_fea_with_mass_in_snapshot(
            &snapshot, None, &ov_id, None, &ctx, None, None,
        )?;
        assert_eq!(ov_fea_mass.record_id, ov_id);
        assert!((ov_fea_mass.density_kg_m3 - 2_800.0).abs() < 1e-6);
        assert!((ov_fea_mass.e_pa - 68.9e9).abs() < 1.0);
        assert!((ov_fea_mass.nu - 0.33).abs() < 1e-12);
        assert_eq!(ov_fea_mass.density.record_id, ov_id);
        assert_eq!(ov_fea_mass.elastic_modulus.record_id, parent_id);
        assert_eq!(ov_fea_mass.poisson_ratio.record_id, parent_id);
        Ok(())
    }

    #[test]
    fn solid_adaptation_inputs_validates_locale_tag() -> Result<(), Box<dyn std::error::Error>> {
        let mut catalog = MaterialCatalog::new();
        let mut rec = build_record(
            "org.mlrust.profiletest:al_locale",
            LifecycleState::SolverReady,
            complete_al6061_observations()?,
        )?;
        let _ = rec
            .labels
            .translations
            .insert("ms-my".to_owned(), "Aluminium 6061-T6".to_owned());
        catalog.load_pack(build_pack(vec![rec])?)?;

        let id = QualifiedId::new("org.mlrust.profiletest:al_locale")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };
        let appearance = PbrAppearance {
            base_color_rgb: [0.8, 0.8, 0.8],
            metallic: 0.9,
            roughness: 0.3,
            ..PbrAppearance::default()
        };

        for bad_locale in ["", "   ", "en--us", "en us", "en/us"] {
            let mut bad_inputs = SolidAdaptationInputs::new(450.0, appearance);
            bad_inputs.locale = Some(bad_locale.to_owned());
            assert!(matches!(
                bad_inputs.validate("test"),
                Err(CatalogError::PackValidation { .. })
            ));
            assert!(matches!(
                to_solid_material(&catalog, &id, None, &ctx, None, None, &bad_inputs),
                Err(CatalogError::PackValidation { .. })
            ));
        }

        let mut valid_inputs = SolidAdaptationInputs::new(450.0, appearance);
        valid_inputs.locale = Some("ms_MY".to_owned());
        valid_inputs.validate("test")?;
        let solid = to_solid_material(&catalog, &id, None, &ctx, None, None, &valid_inputs)?;
        assert_eq!(solid.name, "Aluminium 6061-T6");
        Ok(())
    }
}
