//! Contact tribology pairs and symmetric lookup matrix.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;

use serde::de::{SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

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

/// Portable serialized entry for a symmetric contact tribology pair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TribologyEntry {
    /// First material identifier in the contact pair.
    pub a: MaterialId,
    /// Second material identifier in the contact pair.
    pub b: MaterialId,
    /// Whether the interface is lubricated.
    pub lubricated: bool,
    /// Friction and restitution parameters for the contact pair.
    pub pair: TribologyPair,
}

/// Symmetric deterministic lookup table of tribology pairs keyed by `(MaterialId, MaterialId, lubricated)`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TribologyMatrix {
    pairs: BTreeMap<TribologyKey, TribologyPair>,
}

impl Serialize for TribologyMatrix {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        #[derive(Serialize)]
        #[serde(rename = "TribologyEntry")]
        struct TribologyEntryRef<'a> {
            a: &'a MaterialId,
            b: &'a MaterialId,
            lubricated: bool,
            pair: &'a TribologyPair,
        }

        let mut seq = serializer.serialize_seq(Some(self.pairs.len()))?;
        for (key, pair) in &self.pairs {
            let entry = TribologyEntryRef {
                a: &key.a,
                b: &key.b,
                lubricated: key.lubricated,
                pair,
            };
            seq.serialize_element(&entry)?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for TribologyMatrix {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct TribologyMatrixVisitor;

        impl<'de> Visitor<'de> for TribologyMatrixVisitor {
            type Value = TribologyMatrix;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a sequence of TribologyEntry items")
            }

            fn visit_seq<A>(self, mut seq: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut pairs = BTreeMap::new();
                while let Some(entry) = seq.next_element::<TribologyEntry>()? {
                    let key = TribologyKey::new(entry.a, entry.b, entry.lubricated);
                    match pairs.entry(key) {
                        Entry::Vacant(slot) => {
                            let _ = slot.insert(entry.pair);
                        }
                        Entry::Occupied(occupied) => {
                            let existing = occupied.key();
                            return Err(serde::de::Error::custom(format!(
                                "duplicate canonical tribology key ({}, {}, lubricated={})",
                                existing.a, existing.b, existing.lubricated
                            )));
                        }
                    }
                }
                Ok(TribologyMatrix { pairs })
            }
        }

        deserializer.deserialize_seq(TribologyMatrixVisitor)
    }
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
        let (first, second) = if a <= b { (a, b) } else { (b, a) };
        let key = TribologyKeyRef(first, second, lubricated);
        self.pairs.get(&key as &dyn TribologyKeyBorrow)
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

trait TribologyKeyBorrow {
    fn key_parts(&self) -> (&MaterialId, &MaterialId, bool);
}

impl TribologyKeyBorrow for TribologyKey {
    fn key_parts(&self) -> (&MaterialId, &MaterialId, bool) {
        (&self.a, &self.b, self.lubricated)
    }
}

struct TribologyKeyRef<'a>(&'a MaterialId, &'a MaterialId, bool);

impl TribologyKeyBorrow for TribologyKeyRef<'_> {
    fn key_parts(&self) -> (&MaterialId, &MaterialId, bool) {
        (self.0, self.1, self.2)
    }
}

impl PartialEq for dyn TribologyKeyBorrow + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.key_parts() == other.key_parts()
    }
}

impl Eq for dyn TribologyKeyBorrow + '_ {}

impl PartialOrd for dyn TribologyKeyBorrow + '_ {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for dyn TribologyKeyBorrow + '_ {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key_parts().cmp(&other.key_parts())
    }
}

impl<'a> Borrow<dyn TribologyKeyBorrow + 'a> for TribologyKey {
    fn borrow(&self) -> &(dyn TribologyKeyBorrow + 'a) {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symmetry_lookup_and_validate_all() -> Result<()> {
        let mut matrix = TribologyMatrix::new();
        assert!(matrix.is_empty());

        let brass = MaterialId::new("brass_c360")?;
        let steel = MaterialId::new("steel_1045")?;
        let pair = TribologyPair {
            mu_static: 0.51,
            mu_kinetic: 0.44,
            mu_rolling: 0.002,
            restitution: 0.65,
        };

        // Insert in non-canonical order (steel > brass); lookup works in both orders.
        assert!(
            matrix
                .insert(steel.clone(), brass.clone(), false, pair)?
                .is_none()
        );
        assert_eq!(matrix.len(), 1);
        assert_eq!(matrix.get(&brass, &steel, false), Some(&pair));
        assert_eq!(matrix.get(&steel, &brass, false), Some(&pair));
        assert!(matrix.get(&brass, &steel, true).is_none());
        matrix.validate_all()?;

        // Reject invalid parameters on insert.
        let bad_kinetic = TribologyPair {
            mu_static: 0.2,
            mu_kinetic: 0.3,
            mu_rolling: 0.01,
            restitution: 0.5,
        };
        assert!(matches!(
            matrix.insert(brass.clone(), steel.clone(), true, bad_kinetic),
            Err(MatrError::InvalidSpecification { .. })
        ));

        // validate_all rejects non-canonical keys if constructed internally.
        let mut bad_matrix = TribologyMatrix::new();
        let _ = bad_matrix.pairs.insert(
            TribologyKey {
                a: steel,
                b: brass,
                lubricated: false,
            },
            pair,
        );
        assert!(matches!(
            bad_matrix.validate_all(),
            Err(MatrError::InvalidSpecification { .. })
        ));
        Ok(())
    }

    #[cfg(feature = "json")]
    #[test]
    fn json_array_round_trip_preserves_symmetry_and_rejects_duplicates()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        use crate::registry::MaterialRegistry;

        let mut matrix = TribologyMatrix::new();
        let brass = MaterialId::new("brass_c360")?;
        let steel = MaterialId::new("steel_1045")?;
        let al = MaterialId::new("al_6061_t6")?;
        let dry = TribologyPair {
            mu_static: 0.51,
            mu_kinetic: 0.44,
            mu_rolling: 0.002,
            restitution: 0.65,
        };
        let lub = TribologyPair {
            mu_static: 0.17,
            mu_kinetic: 0.11,
            mu_rolling: 0.002,
            restitution: 0.55,
        };
        let _ = matrix.insert(steel.clone(), brass.clone(), false, dry)?;
        let _ = matrix.insert(brass.clone(), al.clone(), true, lub)?;

        // Matrix serializes as a deterministic JSON array of TribologyEntry objects.
        let value = serde_json::to_value(&matrix)?;
        assert!(value.is_array());
        let json = serde_json::to_string_pretty(&matrix)?;
        let decoded: TribologyMatrix = serde_json::from_str(&json)?;
        decoded.validate_all()?;
        assert_eq!(decoded, matrix);
        assert_eq!(decoded.get(&brass, &steel, false), Some(&dry));
        assert_eq!(decoded.get(&steel, &brass, false), Some(&dry));
        assert_eq!(decoded.get(&al, &brass, true), Some(&lub));

        // Reversed pair in input JSON canonicalizes cleanly; duplicate canonical pair fails.
        let reversed_json = serde_json::to_string(&vec![TribologyEntry {
            a: steel.clone(),
            b: brass.clone(),
            lubricated: false,
            pair: dry,
        }])?;
        let from_reversed: TribologyMatrix = serde_json::from_str(&reversed_json)?;
        assert_eq!(from_reversed.get(&brass, &steel, false), Some(&dry));

        let dup_json = serde_json::to_string(&vec![
            TribologyEntry {
                a: brass.clone(),
                b: steel.clone(),
                lubricated: false,
                pair: dry,
            },
            TribologyEntry {
                a: steel,
                b: brass,
                lubricated: false,
                pair: dry,
            },
        ])?;
        let dup_err = serde_json::from_str::<TribologyMatrix>(&dup_json);
        assert!(dup_err.is_err());

        // Full MaterialRegistry JSON round-trip preserves all 12 tribology entries in array form.
        let registry = MaterialRegistry::with_builtin_presets();
        let reg_value = serde_json::to_value(&registry)?;
        let trib_field = reg_value
            .get("tribology")
            .ok_or("missing tribology field in serialized registry")?;
        assert!(trib_field.is_array());
        let reg_json = serde_json::to_string(&registry)?;
        let decoded_reg: MaterialRegistry = serde_json::from_str(&reg_json)?;
        decoded_reg.validate_all()?;
        assert_eq!(decoded_reg, registry);
        Ok(())
    }
}
