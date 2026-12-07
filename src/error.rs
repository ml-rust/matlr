//! Error types and validation helpers for `matlr`.

use thiserror::Error;

/// Result alias for `matlr` operations.
pub type Result<T> = std::result::Result<T, MatrError>;

/// Errors returned by material construction, validation, and registry operations.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum MatrError {
    /// Material identifier violates canonical lowercase slug rules.
    #[error("invalid material id `{input}`: {reason}")]
    InvalidMaterialId {
        /// Raw input string.
        input: String,
        /// Explanation of the format violation.
        reason: String,
    },

    /// Numeric parameter is NaN or infinite.
    #[error("parameter `{name}` must be finite, got {value}")]
    NonFiniteParameter {
        /// Parameter name.
        name: &'static str,
        /// Invalid numeric value.
        value: f64,
    },

    /// Numeric parameter falls outside its physical domain.
    #[error("parameter `{name}` value {value} out of range ({expected})")]
    OutOfRange {
        /// Parameter name.
        name: &'static str,
        /// Invalid numeric value.
        value: f64,
        /// Physical domain description.
        expected: &'static str,
    },

    /// Compliance or stiffness tensor fails Sylvester positive-definiteness.
    #[error("elastic tensor is not positive definite: {reason}")]
    NotPositiveDefinite {
        /// Specific Sylvester minor or bound that failed.
        reason: String,
    },

    /// Matrix passed to Bond rotation is not in SO(3).
    #[error("rotation matrix is not in SO(3) (max error {max_error:.3e})")]
    InvalidRotationMatrix {
        /// Maximum orthogonality or determinant error.
        max_error: f64,
    },

    /// Duplicate material identifier registered in a registry.
    #[error("duplicate material id `{id}`")]
    DuplicateId {
        /// Conflicting material identifier.
        id: String,
    },

    /// Requested material identifier does not exist in the registry.
    #[error("material id `{id}` not found")]
    NotFound {
        /// Missing material identifier.
        id: String,
    },

    /// Inconsistent or incomplete material specification.
    #[error("invalid specification: {reason}")]
    InvalidSpecification {
        /// Description of the inconsistency.
        reason: String,
    },

    /// Catalog data model, unit, applicability, or pack error.
    #[error("catalog error: {0}")]
    Catalog(#[from] crate::catalog::error::CatalogError),
}

/// Checks that `value` is finite.
pub(crate) fn check_finite(name: &'static str, value: f64) -> Result<()> {
    if !value.is_finite() {
        return Err(MatrError::NonFiniteParameter { name, value });
    }
    Ok(())
}

/// Checks that `value` is finite and strictly greater than zero.
pub(crate) fn check_positive(name: &'static str, value: f64) -> Result<()> {
    check_finite(name, value)?;
    if value <= 0.0 {
        return Err(MatrError::OutOfRange {
            name,
            value,
            expected: "> 0",
        });
    }
    Ok(())
}

/// Checks that `value` is finite and greater than or equal to zero.
pub(crate) fn check_non_negative(name: &'static str, value: f64) -> Result<()> {
    check_finite(name, value)?;
    if value < 0.0 {
        return Err(MatrError::OutOfRange {
            name,
            value,
            expected: ">= 0",
        });
    }
    Ok(())
}

/// Checks that `value` is finite and within `[min, max]`.
pub(crate) fn check_unit_range(name: &'static str, value: f64) -> Result<()> {
    check_finite(name, value)?;
    if !(0.0..=1.0).contains(&value) {
        return Err(MatrError::OutOfRange {
            name,
            value,
            expected: "0.0..=1.0",
        });
    }
    Ok(())
}
