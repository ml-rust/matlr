//! Core catalog data model: qualified identity, SI quantities, evidence, and applicability.

pub mod applicability;
pub mod error;
pub mod evidence;
pub mod identity;
pub mod quantity;

pub use applicability::{Applicability, ApplicabilityMatch, QueryContext};
pub use error::{CatalogError, CatalogResult};
pub use evidence::{
    EvidenceRecord, ExtensionValue, PropertyValue, RedistributionStatus, ValueBasis,
};
pub use identity::{
    DesignationRelationship, LifecycleState, PackReleaseVersion, ProductForm, QualifiedId,
    RecordRevision, RelationshipKind, SchemaVersion, StandardRef, StandardRole,
};
pub use quantity::{Bound, Dimension, Interval, QuantityKind, UnitSpec, UnitValue};
