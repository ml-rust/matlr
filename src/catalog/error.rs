//! Catalog error types for identity, units, applicability, evidence, and pack validation.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Result alias for catalog operations.
pub type CatalogResult<T> = std::result::Result<T, CatalogError>;

/// Errors returned by catalog validation, unit conversion, applicability evaluation, and pack loading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Error)]
pub enum CatalogError {
    /// Qualified identifier violates `<reverse-dns-namespace>:<slug>` syntax.
    #[error("invalid qualified id `{input}`: {reason}")]
    InvalidQualifiedId {
        /// Raw identifier input.
        input: String,
        /// Reason the identifier failed validation.
        reason: String,
    },

    /// Revision, schema version, or pack release version failed parsing or validation.
    #[error("invalid version `{input}`: {reason}")]
    InvalidVersion {
        /// Raw version input.
        input: String,
        /// Reason the version failed validation.
        reason: String,
    },

    /// Interval contains non-finite bounds, inverted bounds, or an empty degenerate range.
    #[error("invalid interval: {reason}")]
    InvalidInterval {
        /// Reason the interval failed validation.
        reason: String,
    },

    /// Physical dimensions of two quantities or units do not match.
    #[error("dimension mismatch: expected {expected}, got {actual}")]
    DimensionMismatch {
        /// Expected SI dimension representation.
        expected: String,
        /// Actual SI dimension representation.
        actual: String,
    },

    /// Absolute temperature is non-finite or below 0 K.
    #[error("invalid temperature {value_k} K: {reason}")]
    InvalidTemperature {
        /// Temperature value in Kelvin.
        value_k: f64,
        /// Reason the temperature is invalid.
        reason: String,
    },

    /// Unit symbol is unknown or numeric conversion failed.
    #[error("invalid unit `{symbol}`: {reason}")]
    InvalidUnit {
        /// Unit symbol.
        symbol: String,
        /// Reason the unit or conversion failed.
        reason: String,
    },

    /// Required catalog field or property value is missing.
    #[error("missing required data: {item}")]
    MissingData {
        /// Name or path of the missing item.
        item: String,
    },

    /// Query context lacks fields required to evaluate applicability.
    #[error("missing applicability context: {fields:?}")]
    MissingContext {
        /// Missing context field names.
        fields: Vec<String>,
    },

    /// Requested operating condition or applicability constraint is not supported.
    #[error("unsupported condition: {condition}")]
    UnsupportedCondition {
        /// Description of the unsupported condition.
        condition: String,
    },

    /// Multiple catalog records matched a query without a unique resolution.
    #[error("ambiguous match for `{subject}` ({count} candidates)")]
    AmbiguousMatch {
        /// Query subject or identifier.
        subject: String,
        /// Number of conflicting candidates.
        count: usize,
    },

    /// Multiple sources disagree on a property value or metadata field.
    #[error("conflicting sources for `{subject}`: {detail}")]
    ConflictingSources {
        /// Subject of the conflict.
        subject: String,
        /// Summary of the disagreement.
        detail: String,
    },

    /// Catalog schema version is incompatible with this reader.
    #[error("unsupported schema version `{version}` (supported: {supported})")]
    UnsupportedSchema {
        /// Encountered schema version.
        version: String,
        /// Supported schema version or range.
        supported: String,
    },

    /// Constitutive or physical model identifier is not supported.
    #[error("unsupported model `{model}`")]
    UnsupportedModel {
        /// Unsupported model name.
        model: String,
    },

    /// Catalog pack or record failed structural or semantic validation.
    #[error("pack validation failed for `{pack}`: {reason}")]
    PackValidation {
        /// Pack or record identifier.
        pack: String,
        /// Validation failure reason.
        reason: String,
    },

    /// Required pack dependency was not provided.
    #[error("pack `{pack}` missing dependency `{dependency}`")]
    MissingDependency {
        /// Pack declaring the dependency.
        pack: String,
        /// Missing dependency identifier.
        dependency: String,
    },

    /// Pack dependency graph contains a cycle.
    #[error("dependency cycle detected: {cycle:?}")]
    DependencyCycle {
        /// Ordered cycle of pack identifiers.
        cycle: Vec<String>,
    },

    /// Content digest verification failed for a pack or artifact.
    #[error("digest mismatch for `{subject}`: expected {expected}, got {actual}")]
    DigestMismatch {
        /// Verified artifact or pack identifier.
        subject: String,
        /// Expected hex digest.
        expected: String,
        /// Actual computed hex digest.
        actual: String,
    },

    /// Two packs claim conflicting ownership of the same namespace.
    #[error("namespace conflict for `{namespace}`: {reason}")]
    NamespaceConflict {
        /// Conflicting namespace prefix.
        namespace: String,
        /// Conflict description.
        reason: String,
    },

    /// Duplicate record identifier encountered within a pack or merged catalog.
    #[error("duplicate catalog record `{id}`")]
    DuplicateRecord {
        /// Conflicting record identifier.
        id: String,
    },

    /// Pinned pack version constraint could not be satisfied.
    #[error("missing pinned pack `{pack}` ({constraint})")]
    MissingPinnedPack {
        /// Pinned pack identifier.
        pack: String,
        /// Unsatisfied version or digest constraint.
        constraint: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::MatrError;

    #[test]
    fn catalog_error_converts_to_matr_error() -> Result<(), Box<dyn std::error::Error>> {
        let cat_err = CatalogError::InvalidUnit {
            symbol: "bogus".to_owned(),
            reason: "unknown unit symbol".to_owned(),
        };
        let matr_err: MatrError = cat_err.clone().into();
        assert_eq!(matr_err, MatrError::Catalog(cat_err));
        assert!(matr_err.to_string().contains("bogus"));
        Ok(())
    }
}
