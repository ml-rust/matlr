//! Core catalog data model: qualified identity, SI quantities, evidence, applicability,
//! localization, packs, and deterministic resolution.

pub mod applicability;
pub mod error;
pub mod evidence;
pub mod identity;
pub mod localization;
pub mod pack;
pub mod quantity;
pub mod resolver;

pub use applicability::{Applicability, ApplicabilityMatch, QueryContext};
pub use error::{CatalogError, CatalogResult};
pub use evidence::{
    EvidenceRecord, ExtensionValue, PropertyValue, RedistributionStatus, ValueBasis,
};
pub use identity::{
    DesignationRelationship, LifecycleState, PackReleaseVersion, ProductForm, QualifiedId,
    RecordRevision, RelationshipKind, SchemaVersion, StandardRef, StandardRole,
};
pub use localization::{
    LocalizedTerms, LocalizedText, collect_search_terms, normalize_locale_tag, resolve_localized,
};
pub use pack::{
    CURRENT_SCHEMA_VERSION, CatalogPack, CatalogRecord, ExtensionPropertyDef, JurisdictionProfile,
    PackDependency, PackManifest, PropertyObservation,
};
pub use quantity::{Bound, Dimension, Interval, QuantityKind, UnitSpec, UnitValue};
pub use resolver::{CatalogSearchQuery, MaterialCatalog, ResolvedProperty, SearchHit};
