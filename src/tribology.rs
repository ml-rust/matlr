//! Contact tribology pairs and symmetric lookup matrix.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{MatrError, Result, check_non_negative, check_unit_range};
use crate::solid::MaterialId;

/// Canonical symmetric lookup key for a material contact pair.
///
/// Guarantees `a <= b` so `(A, B, lubricated)` and `(B, A, lubricated)` resolve identically.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TribologyKey {
    /// Lexicographically smaller material identifier.
    pub a: MaterialId,
    /// Lexicographically larger material identifier.
    pub b: MaterialId,
    /// Whether the interface is lubricated.
    pub lubricated: bool,
}

impl TribologyKey {
    /// Constructs a canonicalized symmetric key with `a <= b`.
    pub fn new(first: MaterialId, second: MaterialId, lubricated: bool) -> Self {
        if first <= second {
            Self {
                a: first,
                b: second,
                lubricated,
            }
        } else {
            Self {
                a: second,
                b: first,
                lubricated,
            }
        }
    }

    /// Validates both material identifiers and canonical ordering.
    pub fn validate(&self) -> Result<()> {
        self.a.validate()?;
        self.b.validate()?;
        if self.a > self.b {
            return Err(MatrError::InvalidSpecification {
                reason: format!(
                    "tribology key ({}, {}) is not canonically ordered",
                    self.a, self.b
                ),
            });
        }
        Ok(())
    }
}

/// Friction and impact restitution parameters for a contacting material pair.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TribologyPair {
    /// Static Coulomb friction coefficient (`>= 0`).
    pub mu_static: f64,
    /// Kinetic Coulomb friction coefficient (`0 <= mu_kinetic <= mu_static`).
    pub mu_kinetic: f64,
    /// Rolling resistance coefficient (`>= 0`).
    pub mu_rolling: f64,
    /// Coefficient of restitution (`0.0 <= restitution <= 1.0`).
    pub restitution: f64,
}

impl TribologyPair {
    /// Validates tribology parameters.
    pub fn validate(&self) -> Result<()> {
        check_non_negative("mu_static", self.mu_static)?;
        check_non_negative("mu_kinetic", self.mu_kinetic)?;
        if self.mu_kinetic > self.mu_static {
            return Err(MatrError::InvalidSpecification {
                reason: format!(
                    "mu_kinetic ({}) must be <= mu_static ({})",
                    self.mu_kinetic, self.mu_static
                ),
            });
        }
        check_non_negative("mu_rolling", self.mu_rolling)?;
        check_unit_range("restitution", self.restitution)?;
        Ok(())
    }
}

/// Symmetric deterministic lookup table of tribology pairs keyed by `(MaterialId, MaterialId, lubricated)`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TribologyMatrix {
    pairs: BTreeMap<TribologyKey, TribologyPair>,
}

impl TribologyMatrix {
    /// Creates an empty tribology matrix.
    pub fn new() -> Self {
        Self {
            pairs: BTreeMap::new(),
        }
    }

    /// Validates and inserts a contact pair symmetrically for `(a, b, lubricated)`.
    pub fn insert(
        &mut self,
        a: MaterialId,
        b: MaterialId,
        lubricated: bool,
        pair: TribologyPair,
    ) -> Result<Option<TribologyPair>> {
        a.validate()?;
        b.validate()?;
        pair.validate()?;
        let key = TribologyKey::new(a, b, lubricated);
        Ok(self.pairs.insert(key, pair))
    }

    /// Inserts a trusted preset entry directly; checked by `validate_all`.
    pub(crate) fn insert_trusted(
        &mut self,
        a: MaterialId,
        b: MaterialId,
        lubricated: bool,
        pair: TribologyPair,
    ) {
        let key = TribologyKey::new(a, b, lubricated);
        let _ = self.pairs.insert(key, pair);
    }

    /// Looks up a contact pair symmetrically: `get(a, b, lub) == get(b, a, lub)`.
    pub fn get(&self, a: &MaterialId, b: &MaterialId, lubricated: bool) -> Option<&TribologyPair> {
        let key = TribologyKey::new(a.clone(), b.clone(), lubricated);
        self.pairs.get(&key)
    }

    /// Returns the number of stored contact pairs.
    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    /// Returns `true` if no contact pairs are stored.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// Iterates over all stored `(key, pair)` entries in deterministic order.
    pub fn iter(&self) -> impl Iterator<Item = (&TribologyKey, &TribologyPair)> {
        self.pairs.iter()
    }

    /// Validates every stored key and tribology pair.
    pub fn validate_all(&self) -> Result<()> {
        for (key, pair) in &self.pairs {
            key.validate()?;
            pair.validate()?;
        }
        Ok(())
    }
}
