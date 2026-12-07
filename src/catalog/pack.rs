//! Catalog pack format, schema validation, canonical SHA-256 digests, and JSON serialization.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::catalog::applicability::Applicability;
use crate::catalog::error::{CatalogError, CatalogResult};
use crate::catalog::evidence::{
    EvidenceRecord, ExtensionValue, PropertyValue, RedistributionStatus, ValueBasis,
};
use crate::catalog::identity::{
    DesignationRelationship, LifecycleState, PackReleaseVersion, ProductForm, QualifiedId,
    RecordRevision, RelationshipKind, SchemaVersion, StandardRef, StandardRole,
};
use crate::catalog::localization::{LocalizedTerms, LocalizedText, normalize_locale_tag};
use crate::catalog::quantity::{Bound, Dimension, Interval, QuantityKind, UnitSpec, UnitValue};
use crate::solid::MaterialCategory;

/// Current catalog pack format schema version supported by this reader.
pub const CURRENT_SCHEMA_VERSION: SchemaVersion = SchemaVersion::new(1, 0);

/// Dependency declaration from one catalog pack to an upstream catalog pack.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PackDependency {
    /// Reverse-DNS identifier of the required upstream pack.
    pub pack_id: String,
    /// Minimum compatible release version (inclusive).
    pub min_version: PackReleaseVersion,
    /// Optional maximum compatible release version (inclusive).
    pub max_version: Option<PackReleaseVersion>,
    /// Optional exact pinned release version.
    pub pinned_version: Option<PackReleaseVersion>,
    /// Optional pinned canonical content digest (`sha256:<64hex>`).
    pub pinned_digest: Option<String>,
}

impl PackDependency {
    /// Validates dependency pack identifier, version bounds, pinned version consistency, and optional digest.
    pub fn validate(&self) -> CatalogResult<()> {
        validate_reverse_dns("dependency pack_id", &self.pack_id)?;
        self.min_version.validate()?;
        if let Some(ref max_ver) = self.max_version {
            max_ver.validate()?;
            if self.min_version > *max_ver {
                return Err(CatalogError::PackValidation {
                    pack: self.pack_id.clone(),
                    reason: format!(
                        "dependency min_version {} exceeds max_version {}",
                        self.min_version, max_ver
                    ),
                });
            }
        }
        if let Some(ref pinned) = self.pinned_version {
            pinned.validate()?;
            if *pinned < self.min_version {
                return Err(CatalogError::PackValidation {
                    pack: self.pack_id.clone(),
                    reason: format!(
                        "pinned_version {} is below min_version {}",
                        pinned, self.min_version
                    ),
                });
            }
            if let Some(ref max_ver) = self.max_version
                && *pinned > *max_ver
            {
                return Err(CatalogError::PackValidation {
                    pack: self.pack_id.clone(),
                    reason: format!("pinned_version {} exceeds max_version {}", pinned, max_ver),
                });
            }
        }
        if let Some(ref digest) = self.pinned_digest {
            validate_sha256_digest(
                digest,
                &format!("PackDependency[{}].pinned_digest", self.pack_id),
            )?;
        }
        Ok(())
    }
}

/// Metadata header describing a catalog pack, its owned namespaces, locales, and dependencies.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PackManifest {
    /// Reverse-DNS identifier uniquely naming this pack (e.g. `org.mlrust.matlr.base`).
    pub pack_id: String,
    /// Catalog pack schema version (`major.minor`).
    pub schema_version: SchemaVersion,
    /// Semantic release version of this pack.
    pub version: PackReleaseVersion,
    /// Publishing organization or maintainer name.
    pub publisher: String,
    /// Reverse-DNS material ID namespaces owned by this pack.
    pub namespaces: Vec<String>,
    /// Jurisdiction codes defined or targeted by this pack.
    pub jurisdictions: Vec<String>,
    /// Supported BCP 47 locale tags declared by this pack.
    pub locales: Vec<String>,
    /// Default BCP 47 locale tag for fallback display names.
    pub default_locale: String,
    /// License identifier or terms covering pack redistribution.
    pub data_license: String,
    /// Upstream pack dependencies required before loading this pack.
    pub dependencies: Vec<PackDependency>,
    /// Optional canonical SHA-256 content digest (`sha256:<64hex>`).
    pub digest: Option<String>,
    /// Optional human-readable description of pack scope and contents.
    pub description: Option<String>,
}

impl PackManifest {
    /// Validates schema compatibility, reverse-DNS identifiers, namespaces, locales, and dependencies.
    pub fn validate(&self) -> CatalogResult<()> {
        if !self
            .schema_version
            .is_compatible_with(CURRENT_SCHEMA_VERSION)
        {
            return Err(CatalogError::UnsupportedSchema {
                version: self.schema_version.to_string(),
                supported: CURRENT_SCHEMA_VERSION.to_string(),
            });
        }
        validate_reverse_dns("pack_id", &self.pack_id)?;
        self.version.validate()?;

        if self.publisher.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "PackManifest.publisher".to_owned(),
            });
        }
        if self.data_license.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "PackManifest.data_license".to_owned(),
            });
        }

        let mut seen_ns = BTreeSet::new();
        for ns in &self.namespaces {
            validate_reverse_dns("namespace", ns)?;
            if let Some(conflict) = find_overlapping_namespace_in_set(&seen_ns, ns) {
                return Err(CatalogError::NamespaceConflict {
                    namespace: ns.clone(),
                    reason: format!(
                        "namespace `{ns}` conflicts with `{conflict}` in pack `{}`",
                        self.pack_id
                    ),
                });
            }
            let _ = seen_ns.insert(ns.as_str());
        }

        let mut seen_jur = BTreeSet::new();
        for jur in &self.jurisdictions {
            let trimmed = jur.trim();
            if trimmed.is_empty() {
                return Err(CatalogError::MissingData {
                    item: "PackManifest.jurisdictions".to_owned(),
                });
            }
            if !seen_jur.insert(trimmed) {
                return Err(CatalogError::PackValidation {
                    pack: self.pack_id.clone(),
                    reason: format!("duplicate jurisdiction `{trimmed}` in manifest"),
                });
            }
        }

        let _ = normalize_locale_tag(&self.default_locale)?;
        let mut seen_locales = BTreeSet::new();
        for loc in &self.locales {
            let norm = normalize_locale_tag(loc)?;
            if seen_locales.contains(&norm) {
                return Err(CatalogError::PackValidation {
                    pack: self.pack_id.clone(),
                    reason: format!("duplicate locale `{norm}` in manifest"),
                });
            }
            let _ = seen_locales.insert(norm);
        }

        let mut seen_deps = BTreeSet::new();
        for dep in &self.dependencies {
            dep.validate()?;
            if !seen_deps.insert(dep.pack_id.as_str()) {
                return Err(CatalogError::PackValidation {
                    pack: self.pack_id.clone(),
                    reason: format!("duplicate dependency `{}` in manifest", dep.pack_id),
                });
            }
        }

        if let Some(ref digest) = self.digest {
            validate_sha256_digest(digest, "PackManifest.digest")?;
        }
        if let Some(ref desc) = self.description
            && desc.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "PackManifest.description".to_owned(),
            });
        }

        Ok(())
    }
}

/// Condition-scoped engineering property observation linked to an evidence record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropertyObservation {
    /// Semantic engineering quantity kind.
    pub property: QuantityKind,
    /// Statistical or normative basis of this observation.
    pub basis: ValueBasis,
    /// Property value preserving unit provenance or `Unknown`.
    pub value: PropertyValue,
    /// Condition and geometry domain over which this observation applies.
    pub applicability: Applicability,
    /// Key referencing an `EvidenceRecord` in `CatalogPack::evidence`.
    pub evidence_id: String,
    /// Optional jurisdiction code restricting applicability to a code region.
    pub jurisdiction: Option<String>,
}

impl PropertyObservation {
    /// Validates property value consistency, unit-quantity compatibility, applicability, and evidence reference.
    pub fn validate(&self) -> CatalogResult<()> {
        if let QuantityKind::Custom { name, .. } = &self.property
            && name.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "QuantityKind::Custom.name".to_owned(),
            });
        }
        self.value.validate()?;
        self.applicability.validate()?;
        if self.evidence_id.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "PropertyObservation.evidence_id".to_owned(),
            });
        }
        if let Some(ref jur) = self.jurisdiction
            && jur.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "PropertyObservation.jurisdiction".to_owned(),
            });
        }

        match &self.value {
            PropertyValue::Scalar(uv) => {
                UnitSpec::from_symbol(&uv.original_unit)?.check_quantity(&self.property)?;
            }
            PropertyValue::Range { min, max } => {
                UnitSpec::from_symbol(&min.original_unit)?.check_quantity(&self.property)?;
                UnitSpec::from_symbol(&max.original_unit)?.check_quantity(&self.property)?;
            }
            PropertyValue::OrderedArray(values) => {
                for uv in values {
                    UnitSpec::from_symbol(&uv.original_unit)?.check_quantity(&self.property)?;
                }
            }
            PropertyValue::Unknown => {}
        }

        Ok(())
    }
}

/// Schema definition for a structured custom extension property declared by a pack.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ExtensionPropertyDef {
    /// Extension map key expected in `CatalogRecord::extensions`.
    pub key: String,
    /// Localized display label for this extension property.
    pub label: LocalizedText,
    /// Optional physical SI dimension for numeric extensions.
    pub dimension: Option<Dimension>,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// Whether every record in the declaring pack must define this extension key.
    pub required: bool,
}

impl ExtensionPropertyDef {
    /// Validates key, localized label, and optional description.
    pub fn validate(&self) -> CatalogResult<()> {
        if self.key.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "ExtensionPropertyDef.key".to_owned(),
            });
        }
        self.label.validate()?;
        if let Some(ref desc) = self.description
            && desc.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "ExtensionPropertyDef.description".to_owned(),
            });
        }
        Ok(())
    }
}

/// Regional or code-body profile governing preferred value bases and required standards.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JurisdictionProfile {
    /// Unique short code identifying the jurisdiction (e.g. `EU`, `US`, `MY`).
    pub code: String,
    /// Human-readable jurisdiction name.
    pub name: String,
    /// Priority-ordered list of preferred statistical/normative value bases.
    pub preferred_basis: Vec<ValueBasis>,
    /// Required standard designations or organizations for compliance.
    pub required_standards: Vec<String>,
    /// Optional default unit system identifier (e.g. `SI`, `US_Customary`).
    pub default_unit_system: Option<String>,
}

impl JurisdictionProfile {
    /// Validates jurisdiction code, display name, required standards, and unit system.
    pub fn validate(&self) -> CatalogResult<()> {
        if self.code.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "JurisdictionProfile.code".to_owned(),
            });
        }
        if self.name.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "JurisdictionProfile.name".to_owned(),
            });
        }
        for std_code in &self.required_standards {
            if std_code.trim().is_empty() {
                return Err(CatalogError::MissingData {
                    item: "JurisdictionProfile.required_standards".to_owned(),
                });
            }
        }
        if let Some(ref unit_sys) = self.default_unit_system
            && unit_sys.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "JurisdictionProfile.default_unit_system".to_owned(),
            });
        }
        Ok(())
    }
}

/// Versioned catalog entry representing a single material grade/condition with observations and provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogRecord {
    /// Canonical reverse-DNS qualified identifier (`<namespace>:<slug>`).
    pub id: QualifiedId,
    /// Explicit record revision string.
    pub revision: RecordRevision,
    /// Engineering material grade or designation (e.g. `S355J2`, `6061-T6`).
    pub grade: String,
    /// High-level engineering material category.
    pub category: MaterialCategory,
    /// Default semi-finished product form.
    pub form: ProductForm,
    /// Publication and solver-readiness lifecycle state.
    pub lifecycle: LifecycleState,
    /// Localized material names and fallback label.
    pub labels: LocalizedText,
    /// Localized search synonyms and alternate designations.
    pub synonyms: LocalizedTerms,
    /// Normative, informative, and designation standard references.
    pub standards: Vec<StandardRef>,
    /// Directed cross-references and equivalence relationships.
    pub relationships: Vec<DesignationRelationship>,
    /// Condition-dependent property observations with evidence links.
    pub observations: Vec<PropertyObservation>,
    /// Structured custom extension metadata keyed by extension property key.
    pub extensions: BTreeMap<String, ExtensionValue>,
}

impl CatalogRecord {
    /// Validates record identity, revision, grade, lifecycle, localization, standards, relationships,
    /// observations, and extension payloads.
    pub fn validate(&self) -> CatalogResult<()> {
        self.id.validate()?;
        self.revision.validate()?;
        if self.grade.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "CatalogRecord.grade".to_owned(),
            });
        }
        self.form.validate()?;
        self.lifecycle.validate()?;
        self.labels.validate()?;
        self.synonyms.validate()?;
        for std_ref in &self.standards {
            std_ref.validate()?;
        }
        for rel in &self.relationships {
            rel.validate()?;
        }
        for obs in &self.observations {
            obs.validate()?;
        }
        for (key, val) in &self.extensions {
            if key.trim().is_empty() {
                return Err(CatalogError::MissingData {
                    item: "CatalogRecord.extensions key".to_owned(),
                });
            }
            val.validate()?;
        }
        Ok(())
    }
}

/// Self-contained redistributable material catalog pack with manifest, provenance, and records.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogPack {
    /// Pack manifest declaring ID, schema version, namespaces, locales, and dependencies.
    pub manifest: PackManifest,
    /// Provenance and evidence metadata keyed by `evidence_id`.
    pub evidence: BTreeMap<String, EvidenceRecord>,
    /// Custom extension property schema definitions keyed by extension key.
    pub extension_defs: BTreeMap<String, ExtensionPropertyDef>,
    /// Regional jurisdiction profiles keyed by jurisdiction code.
    pub jurisdictions: BTreeMap<String, JurisdictionProfile>,
    /// Catalog material records bundled in this pack.
    pub records: Vec<CatalogRecord>,
}

impl CatalogPack {
    /// Computes a canonical FIPS 180-4 SHA-256 content digest formatted as `"sha256:<64hex>"`.
    ///
    /// Traverses all pack fields deterministically with `records` sorted by `(id, revision)`,
    /// `manifest.digest` excluded, `-0.0` normalized to `+0.0`, and non-finite floats rejected.
    pub fn compute_digest(&self) -> CatalogResult<String> {
        let mut hasher = Sha256::new();
        hasher.update(b"matlr-catalog-pack-v1\0");

        let ctx = self.manifest.pack_id.as_str();
        hash_manifest(&mut hasher, &self.manifest);

        hasher.update_usize(self.evidence.len());
        for (key, ev) in &self.evidence {
            hasher.update_str(key);
            hash_evidence(&mut hasher, ev);
        }

        hasher.update_usize(self.extension_defs.len());
        for (key, def) in &self.extension_defs {
            hasher.update_str(key);
            hash_extension_def(&mut hasher, def);
        }

        hasher.update_usize(self.jurisdictions.len());
        for (key, jur) in &self.jurisdictions {
            hasher.update_str(key);
            hash_jurisdiction(&mut hasher, jur);
        }

        let mut sorted_records: Vec<&CatalogRecord> = self.records.iter().collect();
        sorted_records.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.revision.cmp(&b.revision)));

        hasher.update_usize(sorted_records.len());
        for record in sorted_records {
            hash_record(&mut hasher, record, ctx)?;
        }

        let digest_bytes = hasher.finalize();
        let mut hex = String::with_capacity(7 + 64);
        hex.push_str("sha256:");
        for byte in digest_bytes {
            let _ = write!(&mut hex, "{byte:02x}");
        }
        Ok(hex)
    }

    /// Validates schema compatibility, manifest, namespace ownership, uniqueness, evidence links,
    /// required extension definitions, and optional content digest.
    pub fn validate(&self) -> CatalogResult<()> {
        self.validate_and_digest().map(|_| ())
    }

    /// Validates the pack and returns its canonical SHA-256 content digest in a single pass.
    pub fn validate_and_digest(&self) -> CatalogResult<String> {
        self.manifest.validate()?;

        for (key, ev) in &self.evidence {
            if key.trim().is_empty() {
                return Err(CatalogError::MissingData {
                    item: "CatalogPack.evidence key".to_owned(),
                });
            }
            ev.validate()?;
        }

        for (key, def) in &self.extension_defs {
            def.validate()?;
            if key != &def.key {
                return Err(CatalogError::PackValidation {
                    pack: self.manifest.pack_id.clone(),
                    reason: format!(
                        "extension_defs key `{key}` does not match def.key `{}`",
                        def.key
                    ),
                });
            }
        }

        for (key, jur) in &self.jurisdictions {
            jur.validate()?;
            if key != &jur.code {
                return Err(CatalogError::PackValidation {
                    pack: self.manifest.pack_id.clone(),
                    reason: format!(
                        "jurisdictions key `{key}` does not match profile code `{}`",
                        jur.code
                    ),
                });
            }
        }

        let required_ext_keys: Vec<&str> = self
            .extension_defs
            .iter()
            .filter_map(|(k, def)| def.required.then_some(k.as_str()))
            .collect();

        let mut seen_records = BTreeSet::new();
        for record in &self.records {
            record.validate()?;

            let rec_ns = record.id.namespace();
            if !self
                .manifest
                .namespaces
                .iter()
                .any(|owned| namespace_covers(owned, rec_ns))
            {
                return Err(CatalogError::NamespaceConflict {
                    namespace: rec_ns.to_owned(),
                    reason: format!(
                        "record `{}` namespace `{rec_ns}` is not owned by pack `{}`",
                        record.id, self.manifest.pack_id
                    ),
                });
            }

            if !seen_records.insert((&record.id, &record.revision)) {
                return Err(CatalogError::DuplicateRecord {
                    id: format!("{}@{}", record.id, record.revision),
                });
            }

            for obs in &record.observations {
                if !self.evidence.contains_key(&obs.evidence_id) {
                    return Err(CatalogError::MissingData {
                        item: format!(
                            "evidence `{}` referenced by record `{}`",
                            obs.evidence_id, record.id
                        ),
                    });
                }
            }

            for req_key in &required_ext_keys {
                if !record.extensions.contains_key(*req_key) {
                    return Err(CatalogError::MissingData {
                        item: format!("required extension `{req_key}` on record `{}`", record.id),
                    });
                }
            }
        }

        let actual = self.compute_digest()?;
        if let Some(ref expected) = self.manifest.digest
            && expected != &actual
        {
            return Err(CatalogError::DigestMismatch {
                subject: self.manifest.pack_id.clone(),
                expected: expected.clone(),
                actual,
            });
        }

        Ok(actual)
    }

    /// Parses a `CatalogPack` from a JSON string.
    #[cfg(feature = "json")]
    pub fn from_json_str(json: &str) -> CatalogResult<Self> {
        serde_json::from_str(json).map_err(|err| CatalogError::PackValidation {
            pack: "json".to_owned(),
            reason: format!("failed to parse catalog pack JSON: {err}"),
        })
    }

    /// Serializes this `CatalogPack` to a compact JSON string.
    #[cfg(feature = "json")]
    pub fn to_json_string(&self) -> CatalogResult<String> {
        serde_json::to_string(self).map_err(|err| CatalogError::PackValidation {
            pack: self.manifest.pack_id.clone(),
            reason: format!("failed to serialize catalog pack JSON: {err}"),
        })
    }

    /// Serializes this `CatalogPack` to a pretty-printed JSON string.
    #[cfg(feature = "json")]
    pub fn to_json_string_pretty(&self) -> CatalogResult<String> {
        serde_json::to_string_pretty(self).map_err(|err| CatalogError::PackValidation {
            pack: self.manifest.pack_id.clone(),
            reason: format!("failed to serialize catalog pack JSON: {err}"),
        })
    }

    /// Reads and parses a `CatalogPack` from a JSON file on disk.
    #[cfg(feature = "json")]
    pub fn load_json_file(path: impl AsRef<std::path::Path>) -> CatalogResult<Self> {
        let path_ref = path.as_ref();
        let contents =
            std::fs::read_to_string(path_ref).map_err(|err| CatalogError::PackValidation {
                pack: path_ref.display().to_string(),
                reason: format!("failed to read catalog pack file: {err}"),
            })?;
        Self::from_json_str(&contents)
    }

    /// Serializes and writes this `CatalogPack` to a JSON file on disk.
    #[cfg(feature = "json")]
    pub fn save_json_file(&self, path: impl AsRef<std::path::Path>) -> CatalogResult<()> {
        let path_ref = path.as_ref();
        let json = self.to_json_string_pretty()?;
        std::fs::write(path_ref, json).map_err(|err| CatalogError::PackValidation {
            pack: self.manifest.pack_id.clone(),
            reason: format!(
                "failed to write catalog pack file `{}`: {err}",
                path_ref.display()
            ),
        })
    }
}

pub(crate) fn namespace_covers(owner_ns: &str, record_ns: &str) -> bool {
    owner_ns == record_ns
        || record_ns
            .strip_prefix(owner_ns)
            .is_some_and(|rest| rest.starts_with('.'))
}

fn find_overlapping_namespace_in_set<'a>(seen: &BTreeSet<&'a str>, ns: &str) -> Option<&'a str> {
    if let Some(&existing) = seen.get(ns) {
        return Some(existing);
    }
    for (idx, _) in ns.match_indices('.') {
        if let Some(&existing) = seen.get(&ns[..idx]) {
            return Some(existing);
        }
    }
    let desc_prefix = format!("{ns}.");
    if let Some(&existing) = seen
        .range::<str, _>((
            std::ops::Bound::Included(desc_prefix.as_str()),
            std::ops::Bound::Unbounded,
        ))
        .next()
        && existing.starts_with(&desc_prefix)
    {
        return Some(existing);
    }
    None
}

pub(crate) fn validate_sha256_digest(raw: &str, label: &str) -> CatalogResult<()> {
    if raw.trim().is_empty() {
        return Err(CatalogError::MissingData {
            item: label.to_owned(),
        });
    }
    let Some(hex) = raw.strip_prefix("sha256:") else {
        return Err(CatalogError::PackValidation {
            pack: label.to_owned(),
            reason: "digest must start with `sha256:`".to_owned(),
        });
    };
    if hex.len() != 64
        || !hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(CatalogError::PackValidation {
            pack: label.to_owned(),
            reason: "digest must be `sha256:` followed by 64 lowercase ASCII hex digits".to_owned(),
        });
    }
    Ok(())
}

pub(crate) fn validate_reverse_dns(kind: &str, value: &str) -> CatalogResult<()> {
    if value.is_empty() {
        return Err(CatalogError::PackValidation {
            pack: value.to_owned(),
            reason: format!("{kind} must not be empty"),
        });
    }
    if !value.contains('.') {
        return Err(CatalogError::PackValidation {
            pack: value.to_owned(),
            reason: format!("{kind} `{value}` must have at least two dot-separated segments"),
        });
    }
    for segment in value.split('.') {
        if segment.is_empty() {
            return Err(CatalogError::PackValidation {
                pack: value.to_owned(),
                reason: format!("{kind} `{value}` contains an empty dot-separated segment"),
            });
        }
        if !segment
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(CatalogError::PackValidation {
                pack: value.to_owned(),
                reason: format!("{kind} segment `{segment}` must match `[a-z0-9-]+`"),
            });
        }
    }
    Ok(())
}

// ============================================================================
// Pure-Rust FIPS 180-4 SHA-256 and Canonical Field Traversal
// ============================================================================

const SHA256_INIT: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: SHA256_INIT,
            buffer: [0u8; 64],
            buf_len: 0,
            total_bytes: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);

        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            let (head, rest) = data.split_at(take);
            self.buffer[self.buf_len..self.buf_len + take].copy_from_slice(head);
            self.buf_len += take;
            data = rest;

            if self.buf_len == 64 {
                compress(&mut self.state, &self.buffer);
                self.buf_len = 0;
            }
        }

        while let Some((block_slice, rest)) = data.split_at_checked(64) {
            let mut block = [0u8; 64];
            block.copy_from_slice(block_slice);
            compress(&mut self.state, &block);
            data = rest;
        }

        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let total_bits = self.total_bytes.wrapping_mul(8);
        self.update(&[0x80]);

        if self.buf_len > 56 {
            for slot in &mut self.buffer[self.buf_len..64] {
                *slot = 0;
            }
            compress(&mut self.state, &self.buffer);
            self.buf_len = 0;
        }

        for slot in &mut self.buffer[self.buf_len..56] {
            *slot = 0;
        }
        self.buffer[56..64].copy_from_slice(&total_bits.to_be_bytes());
        compress(&mut self.state, &self.buffer);

        let mut out = [0u8; 32];
        for (word, chunk) in self.state.iter().zip(out.as_chunks_mut::<4>().0.iter_mut()) {
            *chunk = word.to_be_bytes();
        }
        out
    }

    fn update_u8(&mut self, value: u8) {
        self.update(&[value]);
    }

    fn update_bool(&mut self, value: bool) {
        self.update_u8(u8::from(value));
    }

    fn update_u16(&mut self, value: u16) {
        self.update(&value.to_le_bytes());
    }

    fn update_u32(&mut self, value: u32) {
        self.update(&value.to_le_bytes());
    }

    fn update_i64(&mut self, value: i64) {
        self.update(&value.to_le_bytes());
    }

    fn update_usize(&mut self, value: usize) {
        self.update(&(value as u64).to_le_bytes());
    }

    fn update_str(&mut self, value: &str) {
        self.update_usize(value.len());
        self.update(value.as_bytes());
    }

    fn update_opt_str(&mut self, value: Option<&str>) {
        match value {
            None => self.update_u8(0),
            Some(s) => {
                self.update_u8(1);
                self.update_str(s);
            }
        }
    }

    fn update_f64(&mut self, value: f64, context: &str) -> CatalogResult<()> {
        if value.is_nan() {
            return Err(CatalogError::PackValidation {
                pack: context.to_owned(),
                reason: "cannot compute digest with NaN float".to_owned(),
            });
        }
        if !value.is_finite() {
            return Err(CatalogError::PackValidation {
                pack: context.to_owned(),
                reason: format!("cannot compute digest with non-finite float {value}"),
            });
        }
        let normalized = if value == 0.0 { 0.0_f64 } else { value };
        self.update(&normalized.to_le_bytes());
        Ok(())
    }
}

fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (idx, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
        w[idx] = u32::from_be_bytes(*chunk);
    }
    for t in 16..64 {
        let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
        let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
        w[t] = w[t - 16]
            .wrapping_add(s0)
            .wrapping_add(w[t - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for t in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[t])
            .wrapping_add(w[t]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

fn hash_release_version(hasher: &mut Sha256, ver: &PackReleaseVersion) {
    hasher.update_u32(ver.major);
    hasher.update_u32(ver.minor);
    hasher.update_u32(ver.patch);
    hasher.update_opt_str(ver.pre.as_deref());
}

fn hash_manifest(hasher: &mut Sha256, manifest: &PackManifest) {
    hasher.update_str(&manifest.pack_id);
    hasher.update_u16(manifest.schema_version.major);
    hasher.update_u16(manifest.schema_version.minor);
    hash_release_version(hasher, &manifest.version);
    hasher.update_str(&manifest.publisher);

    hasher.update_usize(manifest.namespaces.len());
    for ns in &manifest.namespaces {
        hasher.update_str(ns);
    }

    hasher.update_usize(manifest.jurisdictions.len());
    for jur in &manifest.jurisdictions {
        hasher.update_str(jur);
    }

    hasher.update_usize(manifest.locales.len());
    for loc in &manifest.locales {
        hasher.update_str(loc);
    }

    hasher.update_str(&manifest.default_locale);
    hasher.update_str(&manifest.data_license);

    hasher.update_usize(manifest.dependencies.len());
    for dep in &manifest.dependencies {
        hasher.update_str(&dep.pack_id);
        hash_release_version(hasher, &dep.min_version);
        match &dep.max_version {
            None => hasher.update_u8(0),
            Some(v) => {
                hasher.update_u8(1);
                hash_release_version(hasher, v);
            }
        }
        match &dep.pinned_version {
            None => hasher.update_u8(0),
            Some(v) => {
                hasher.update_u8(1);
                hash_release_version(hasher, v);
            }
        }
        hasher.update_opt_str(dep.pinned_digest.as_deref());
    }

    // manifest.digest is intentionally excluded from content hashing.
    hasher.update_opt_str(manifest.description.as_deref());
}

fn hash_standard_ref(hasher: &mut Sha256, s: &StandardRef) {
    hasher.update_str(&s.organization);
    hasher.update_str(&s.code);
    hasher.update_opt_str(s.edition.as_deref());
    hasher.update_opt_str(s.clause.as_deref());
    let role_tag = match s.role {
        StandardRole::Normative => 0,
        StandardRole::Informative => 1,
        StandardRole::Designation => 2,
        StandardRole::TestMethod => 3,
        StandardRole::Safety => 4,
        StandardRole::Reference => 5,
    };
    hasher.update_u8(role_tag);
}

fn hash_value_basis(hasher: &mut Sha256, basis: ValueBasis) {
    let tag = match basis {
        ValueBasis::Nominal => 0,
        ValueBasis::MinimumGuaranteed => 1,
        ValueBasis::MaximumGuaranteed => 2,
        ValueBasis::ABasis => 3,
        ValueBasis::BBasis => 4,
        ValueBasis::Mean => 5,
        ValueBasis::Median => 6,
        ValueBasis::Measured => 7,
        ValueBasis::Derived => 8,
    };
    hasher.update_u8(tag);
}

fn hash_evidence(hasher: &mut Sha256, ev: &EvidenceRecord) {
    hasher.update_str(&ev.source_id);
    match &ev.standard {
        None => hasher.update_u8(0),
        Some(std_ref) => {
            hasher.update_u8(1);
            hash_standard_ref(hasher, std_ref);
        }
    }
    hash_value_basis(hasher, ev.basis);
    let red_tag = match ev.redistribution {
        RedistributionStatus::Open => 0,
        RedistributionStatus::Restricted => 1,
        RedistributionStatus::Proprietary => 2,
        RedistributionStatus::StandardExcerpt => 3,
        RedistributionStatus::Unknown => 4,
    };
    hasher.update_u8(red_tag);
    match ev.sample_count {
        None => hasher.update_u8(0),
        Some(count) => {
            hasher.update_u8(1);
            hasher.update_u32(count);
        }
    }
    hasher.update_opt_str(ev.test_method.as_deref());
    hasher.update_opt_str(ev.citation.as_deref());
    hasher.update_opt_str(ev.notes.as_deref());
}

fn hash_localized_text(hasher: &mut Sha256, text: &LocalizedText) {
    hasher.update_str(&text.default);
    hasher.update_usize(text.translations.len());
    for (k, v) in &text.translations {
        hasher.update_str(k);
        hasher.update_str(v);
    }
}

fn hash_localized_terms(hasher: &mut Sha256, terms: &LocalizedTerms) {
    hasher.update_usize(terms.default.len());
    for t in &terms.default {
        hasher.update_str(t);
    }
    hasher.update_usize(terms.translations.len());
    for (k, list) in &terms.translations {
        hasher.update_str(k);
        hasher.update_usize(list.len());
        for t in list {
            hasher.update_str(t);
        }
    }
}

fn hash_dimension(hasher: &mut Sha256, dim: Dimension) {
    for exp in dim.exponents() {
        hasher.update_u8(exp as u8);
    }
}

fn hash_extension_def(hasher: &mut Sha256, def: &ExtensionPropertyDef) {
    hasher.update_str(&def.key);
    hash_localized_text(hasher, &def.label);
    match def.dimension {
        None => hasher.update_u8(0),
        Some(dim) => {
            hasher.update_u8(1);
            hash_dimension(hasher, dim);
        }
    }
    hasher.update_opt_str(def.description.as_deref());
    hasher.update_bool(def.required);
}

fn hash_jurisdiction(hasher: &mut Sha256, jur: &JurisdictionProfile) {
    hasher.update_str(&jur.code);
    hasher.update_str(&jur.name);
    hasher.update_usize(jur.preferred_basis.len());
    for basis in &jur.preferred_basis {
        hash_value_basis(hasher, *basis);
    }
    hasher.update_usize(jur.required_standards.len());
    for s in &jur.required_standards {
        hasher.update_str(s);
    }
    hasher.update_opt_str(jur.default_unit_system.as_deref());
}

fn hash_product_form(hasher: &mut Sha256, form: &ProductForm) {
    match form {
        ProductForm::Plate => hasher.update_u8(0),
        ProductForm::Sheet => hasher.update_u8(1),
        ProductForm::Bar => hasher.update_u8(2),
        ProductForm::Rod => hasher.update_u8(3),
        ProductForm::Tube => hasher.update_u8(4),
        ProductForm::Pipe => hasher.update_u8(5),
        ProductForm::Section => hasher.update_u8(6),
        ProductForm::Forging => hasher.update_u8(7),
        ProductForm::Casting => hasher.update_u8(8),
        ProductForm::Extrusion => hasher.update_u8(9),
        ProductForm::Wire => hasher.update_u8(10),
        ProductForm::Powder => hasher.update_u8(11),
        ProductForm::Filament => hasher.update_u8(12),
        ProductForm::Pellet => hasher.update_u8(13),
        ProductForm::MoldedOrCast => hasher.update_u8(14),
        ProductForm::TimberMember => hasher.update_u8(15),
        ProductForm::Liquid => hasher.update_u8(16),
        ProductForm::Gas => hasher.update_u8(17),
        ProductForm::Bulk => hasher.update_u8(18),
        ProductForm::Custom(s) => {
            hasher.update_u8(19);
            hasher.update_str(s);
        }
    }
}

fn hash_quantity_kind(hasher: &mut Sha256, kind: &QuantityKind) {
    match kind {
        QuantityKind::CompressiveStrengthCylinder => hasher.update_u8(0),
        QuantityKind::CompressiveStrengthCube => hasher.update_u8(1),
        QuantityKind::AbsoluteTemperature => hasher.update_u8(2),
        QuantityKind::TemperatureDifference => hasher.update_u8(3),
        QuantityKind::Strain => hasher.update_u8(4),
        QuantityKind::PoissonRatio => hasher.update_u8(5),
        QuantityKind::FrictionCoefficient => hasher.update_u8(6),
        QuantityKind::YieldStrength => hasher.update_u8(7),
        QuantityKind::TensileStrength => hasher.update_u8(8),
        QuantityKind::ElasticModulus => hasher.update_u8(9),
        QuantityKind::ShearModulus => hasher.update_u8(10),
        QuantityKind::BulkModulus => hasher.update_u8(11),
        QuantityKind::Pressure => hasher.update_u8(12),
        QuantityKind::Density => hasher.update_u8(13),
        QuantityKind::Thickness => hasher.update_u8(14),
        QuantityKind::Diameter => hasher.update_u8(15),
        QuantityKind::ThermalConductivity => hasher.update_u8(16),
        QuantityKind::SpecificHeat => hasher.update_u8(17),
        QuantityKind::ThermalExpansion => hasher.update_u8(18),
        QuantityKind::DynamicViscosity => hasher.update_u8(19),
        QuantityKind::KinematicViscosity => hasher.update_u8(20),
        QuantityKind::Energy => hasher.update_u8(21),
        QuantityKind::Duration => hasher.update_u8(22),
        QuantityKind::EmbodiedCarbon => hasher.update_u8(23),
        QuantityKind::MassFraction => hasher.update_u8(24),
        QuantityKind::Custom { name, dimension } => {
            hasher.update_u8(25);
            hasher.update_str(name);
            hash_dimension(hasher, *dimension);
        }
    }
}

fn hash_unit_value(hasher: &mut Sha256, uv: &UnitValue, ctx: &str) -> CatalogResult<()> {
    hasher.update_f64(uv.si_value, ctx)?;
    hasher.update_f64(uv.original_value, ctx)?;
    hasher.update_str(&uv.original_unit);
    match uv.precision_digits {
        None => hasher.update_u8(0),
        Some(digits) => {
            hasher.update_u8(1);
            hasher.update_u8(digits);
        }
    }
    Ok(())
}

fn hash_bound(hasher: &mut Sha256, bound: Bound, ctx: &str) -> CatalogResult<()> {
    match bound {
        Bound::Inclusive(v) => {
            hasher.update_u8(0);
            hasher.update_f64(v, ctx)?;
        }
        Bound::Exclusive(v) => {
            hasher.update_u8(1);
            hasher.update_f64(v, ctx)?;
        }
        Bound::Unbounded => hasher.update_u8(2),
    }
    Ok(())
}

fn hash_opt_interval(
    hasher: &mut Sha256,
    interval: Option<&Interval>,
    ctx: &str,
) -> CatalogResult<()> {
    match interval {
        None => hasher.update_u8(0),
        Some(iv) => {
            hasher.update_u8(1);
            hash_bound(hasher, iv.lower, ctx)?;
            hash_bound(hasher, iv.upper, ctx)?;
        }
    }
    Ok(())
}

fn hash_applicability(hasher: &mut Sha256, app: &Applicability, ctx: &str) -> CatalogResult<()> {
    match &app.form {
        None => hasher.update_u8(0),
        Some(form) => {
            hasher.update_u8(1);
            hash_product_form(hasher, form);
        }
    }
    hash_opt_interval(hasher, app.thickness_m.as_ref(), ctx)?;
    hash_opt_interval(hasher, app.diameter_m.as_ref(), ctx)?;
    hasher.update_opt_str(app.direction.as_deref());
    hash_opt_interval(hasher, app.temperature_k.as_ref(), ctx)?;
    hash_opt_interval(hasher, app.pressure_pa.as_ref(), ctx)?;
    hash_opt_interval(hasher, app.moisture_fraction.as_ref(), ctx)?;
    hash_opt_interval(hasher, app.reference_age_days.as_ref(), ctx)?;
    hasher.update_opt_str(app.specimen_geometry.as_deref());
    hasher.update_opt_str(app.heat_treatment.as_deref());
    hasher.update_opt_str(app.manufacturing_process.as_deref());

    hasher.update_usize(app.extra.len());
    for (k, v) in &app.extra {
        hasher.update_str(k);
        hasher.update_str(v);
    }
    Ok(())
}

fn hash_property_value(hasher: &mut Sha256, val: &PropertyValue, ctx: &str) -> CatalogResult<()> {
    match val {
        PropertyValue::Scalar(uv) => {
            hasher.update_u8(0);
            hash_unit_value(hasher, uv, ctx)?;
        }
        PropertyValue::Range { min, max } => {
            hasher.update_u8(1);
            hash_unit_value(hasher, min, ctx)?;
            hash_unit_value(hasher, max, ctx)?;
        }
        PropertyValue::OrderedArray(arr) => {
            hasher.update_u8(2);
            hasher.update_usize(arr.len());
            for uv in arr {
                hash_unit_value(hasher, uv, ctx)?;
            }
        }
        PropertyValue::Unknown => hasher.update_u8(3),
    }
    Ok(())
}

fn hash_extension_value(hasher: &mut Sha256, val: &ExtensionValue, ctx: &str) -> CatalogResult<()> {
    match val {
        ExtensionValue::Null => hasher.update_u8(0),
        ExtensionValue::Bool(b) => {
            hasher.update_u8(1);
            hasher.update_bool(*b);
        }
        ExtensionValue::Int(i) => {
            hasher.update_u8(2);
            hasher.update_i64(*i);
        }
        ExtensionValue::Float(f) => {
            hasher.update_u8(3);
            hasher.update_f64(*f, ctx)?;
        }
        ExtensionValue::String(s) => {
            hasher.update_u8(4);
            hasher.update_str(s);
        }
        ExtensionValue::Array(items) => {
            hasher.update_u8(5);
            hasher.update_usize(items.len());
            for item in items {
                hash_extension_value(hasher, item, ctx)?;
            }
        }
        ExtensionValue::Object(map) => {
            hasher.update_u8(6);
            hasher.update_usize(map.len());
            for (k, v) in map {
                hasher.update_str(k);
                hash_extension_value(hasher, v, ctx)?;
            }
        }
    }
    Ok(())
}

fn hash_record(hasher: &mut Sha256, record: &CatalogRecord, ctx: &str) -> CatalogResult<()> {
    hasher.update_str(record.id.as_str());
    hasher.update_str(record.revision.as_str());
    hasher.update_str(&record.grade);

    let cat_tag = match record.category {
        MaterialCategory::Metal => 0,
        MaterialCategory::PolymerAdditive => 1,
        MaterialCategory::Elastomer => 2,
        MaterialCategory::AecBim => 3,
        MaterialCategory::Composite => 4,
        MaterialCategory::Ceramic => 5,
        MaterialCategory::Other => 6,
    };
    hasher.update_u8(cat_tag);
    hash_product_form(hasher, &record.form);

    match &record.lifecycle {
        LifecycleState::Generic => hasher.update_u8(0),
        LifecycleState::Indexed => hasher.update_u8(1),
        LifecycleState::SolverReady => hasher.update_u8(2),
        LifecycleState::Deprecated {
            superseded_by,
            reason,
        } => {
            hasher.update_u8(3);
            hasher.update_opt_str(superseded_by.as_ref().map(QualifiedId::as_str));
            hasher.update_str(reason);
        }
    }

    hash_localized_text(hasher, &record.labels);
    hash_localized_terms(hasher, &record.synonyms);

    hasher.update_usize(record.standards.len());
    for std_ref in &record.standards {
        hash_standard_ref(hasher, std_ref);
    }

    hasher.update_usize(record.relationships.len());
    for rel in &record.relationships {
        hasher.update_str(rel.target.as_str());
        let kind_tag = match rel.kind {
            RelationshipKind::Equivalent => 0,
            RelationshipKind::NearEquivalent => 1,
            RelationshipKind::Supersedes => 2,
            RelationshipKind::SupersededBy => 3,
            RelationshipKind::DerivedFrom => 4,
            RelationshipKind::VariantOf => 5,
            RelationshipKind::CrossReference => 6,
        };
        hasher.update_u8(kind_tag);
        hasher.update_opt_str(rel.notes.as_deref());
    }

    hasher.update_usize(record.observations.len());
    for obs in &record.observations {
        hash_quantity_kind(hasher, &obs.property);
        hash_value_basis(hasher, obs.basis);
        hash_property_value(hasher, &obs.value, ctx)?;
        hash_applicability(hasher, &obs.applicability, ctx)?;
        hasher.update_str(&obs.evidence_id);
        hasher.update_opt_str(obs.jurisdiction.as_deref());
    }

    hasher.update_usize(record.extensions.len());
    for (k, v) in &record.extensions {
        hasher.update_str(k);
        hash_extension_value(hasher, v, ctx)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha256_hex(input: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(input);
        let bytes = h.finalize();
        let mut out = String::with_capacity(64);
        for b in bytes {
            let _ = write!(&mut out, "{b:02x}");
        }
        out
    }

    fn sample_pack() -> Result<CatalogPack, Box<dyn std::error::Error>> {
        let mut evidence = BTreeMap::new();
        let _ = evidence.insert(
            "ev_en10025".to_owned(),
            EvidenceRecord {
                source_id: "cen_en10025_2_2019".to_owned(),
                standard: Some(StandardRef {
                    organization: "CEN".to_owned(),
                    code: "EN 10025-2".to_owned(),
                    edition: Some("2019".to_owned()),
                    clause: Some("Table 7".to_owned()),
                    role: StandardRole::Normative,
                }),
                basis: ValueBasis::MinimumGuaranteed,
                redistribution: RedistributionStatus::StandardExcerpt,
                sample_count: None,
                test_method: Some("ISO 6892-1".to_owned()),
                citation: None,
                notes: None,
            },
        );

        let mut ext_defs = BTreeMap::new();
        let _ = ext_defs.insert(
            "ceq_max".to_owned(),
            ExtensionPropertyDef {
                key: "ceq_max".to_owned(),
                label: LocalizedText {
                    default: "Maximum Carbon Equivalent".to_owned(),
                    translations: BTreeMap::new(),
                },
                dimension: Some(Dimension::DIMENSIONLESS),
                description: None,
                required: true,
            },
        );

        let mut extensions = BTreeMap::new();
        let _ = extensions.insert("ceq_max".to_owned(), ExtensionValue::Float(0.45));

        let mpa = UnitSpec::from_symbol("MPa")?;
        let record = CatalogRecord {
            id: QualifiedId::new("org.mlrust.steels:en10025_s355j2_plate")?,
            revision: RecordRevision::new("2019.1")?,
            grade: "S355J2".to_owned(),
            category: MaterialCategory::Metal,
            form: ProductForm::Plate,
            lifecycle: LifecycleState::SolverReady,
            labels: LocalizedText {
                default: "Structural Steel S355J2".to_owned(),
                translations: BTreeMap::new(),
            },
            synonyms: LocalizedTerms {
                default: vec!["1.0577".to_owned()],
                translations: BTreeMap::new(),
            },
            standards: vec![StandardRef {
                organization: "CEN".to_owned(),
                code: "EN 10025-2".to_owned(),
                edition: Some("2019".to_owned()),
                clause: Some("Table 7".to_owned()),
                role: StandardRole::Normative,
            }],
            relationships: Vec::new(),
            observations: vec![PropertyObservation {
                property: QuantityKind::YieldStrength,
                basis: ValueBasis::MinimumGuaranteed,
                value: PropertyValue::Scalar(UnitValue::from_unit(355.0, &mpa, Some(3))?),
                applicability: Applicability {
                    form: Some(ProductForm::Plate),
                    thickness_m: Some(Interval::half_open_left(0.0, 0.016)?),
                    ..Applicability::default()
                },
                evidence_id: "ev_en10025".to_owned(),
                jurisdiction: None,
            }],
            extensions,
        };

        Ok(CatalogPack {
            manifest: PackManifest {
                pack_id: "org.mlrust.steels".to_owned(),
                schema_version: CURRENT_SCHEMA_VERSION,
                version: PackReleaseVersion::new(1, 0, 0, None)?,
                publisher: "ML-Rust".to_owned(),
                namespaces: vec!["org.mlrust.steels".to_owned()],
                jurisdictions: vec!["EU".to_owned()],
                locales: vec!["en".to_owned()],
                default_locale: "en".to_owned(),
                data_license: "Apache-2.0".to_owned(),
                dependencies: Vec::new(),
                digest: None,
                description: Some("Structural steel pack".to_owned()),
            },
            evidence,
            extension_defs: ext_defs,
            jurisdictions: BTreeMap::new(),
            records: vec![record],
        })
    }

    #[test]
    fn fips_180_4_sha256_vectors() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        Ok(())
    }

    #[test]
    fn digest_determinism_float_normalization_and_validation()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut pack = sample_pack()?;
        let digest_a = pack.compute_digest()?;
        assert!(digest_a.starts_with("sha256:"));
        assert_eq!(digest_a.len(), 71);

        // manifest.digest is excluded from digest calculation.
        pack.manifest.digest = Some(digest_a.clone());
        pack.validate()?;
        assert_eq!(pack.validate_and_digest()?, digest_a);

        // Mismatched digest fails with DigestMismatch.
        let mut bad_digest_pack = pack.clone();
        bad_digest_pack.manifest.digest = Some(format!("sha256:{}", "0".repeat(64)));
        assert!(matches!(
            bad_digest_pack.validate(),
            Err(CatalogError::DigestMismatch { .. })
        ));

        // Malformed digests fail validation before digest comparison.
        for bad_fmt in [
            "sha256:0000".to_owned(),
            format!("sha256:{}", "A".repeat(64)),
            format!("md5:{}", "a".repeat(32)),
            "   ".to_owned(),
        ] {
            let mut malformed = pack.clone();
            malformed.manifest.digest = Some(bad_fmt);
            assert!(matches!(
                malformed.validate(),
                Err(CatalogError::PackValidation { .. } | CatalogError::MissingData { .. })
            ));
        }

        // -0.0 normalizes to +0.0 for canonical digest calculation.
        let mut pack_pos_zero = sample_pack()?;
        let _ = pack_pos_zero.records[0]
            .extensions
            .insert("zero_ext".to_owned(), ExtensionValue::Float(0.0));
        let mut pack_neg_zero = sample_pack()?;
        let _ = pack_neg_zero.records[0]
            .extensions
            .insert("zero_ext".to_owned(), ExtensionValue::Float(-0.0));
        assert_eq!(
            pack_pos_zero.compute_digest()?,
            pack_neg_zero.compute_digest()?
        );

        // NaN fails digest computation.
        let mut pack_nan = sample_pack()?;
        let _ = pack_nan.records[0]
            .extensions
            .insert("nan_ext".to_owned(), ExtensionValue::Float(f64::NAN));
        assert!(matches!(
            pack_nan.compute_digest(),
            Err(CatalogError::PackValidation { .. })
        ));
        Ok(())
    }

    #[test]
    fn pack_validation_error_cases() -> Result<(), Box<dyn std::error::Error>> {
        // Unsupported major schema version.
        let mut bad_schema = sample_pack()?;
        bad_schema.manifest.schema_version = SchemaVersion::new(2, 0);
        assert!(matches!(
            bad_schema.validate(),
            Err(CatalogError::UnsupportedSchema { .. })
        ));

        // Invalid reverse-DNS pack_id.
        let mut bad_id = sample_pack()?;
        bad_id.manifest.pack_id = "steels".to_owned();
        assert!(matches!(
            bad_id.validate(),
            Err(CatalogError::PackValidation { .. })
        ));

        // Record namespace not owned by pack.
        let mut bad_ns = sample_pack()?;
        bad_ns.manifest.namespaces = vec!["org.mlrust.aluminum".to_owned()];
        assert!(matches!(
            bad_ns.validate(),
            Err(CatalogError::NamespaceConflict { .. })
        ));

        // Duplicate (id, revision).
        let mut dup_rec = sample_pack()?;
        let cloned = dup_rec.records[0].clone();
        dup_rec.records.push(cloned);
        assert!(matches!(
            dup_rec.validate(),
            Err(CatalogError::DuplicateRecord { .. })
        ));

        // Missing evidence reference.
        let mut missing_ev = sample_pack()?;
        missing_ev.records[0].observations[0].evidence_id = "nonexistent".to_owned();
        assert!(matches!(
            missing_ev.validate(),
            Err(CatalogError::MissingData { .. })
        ));

        // Missing required extension definition.
        let mut missing_ext = sample_pack()?;
        let _ = missing_ext.records[0].extensions.remove("ceq_max");
        assert!(matches!(
            missing_ext.validate(),
            Err(CatalogError::MissingData { .. })
        ));

        // Wrong physical unit for quantity kind.
        let mut wrong_unit = sample_pack()?;
        let mm = UnitSpec::from_symbol("mm")?;
        wrong_unit.records[0].observations[0].value =
            PropertyValue::Scalar(UnitValue::from_unit(10.0, &mm, None)?);
        assert!(matches!(
            wrong_unit.validate(),
            Err(CatalogError::DimensionMismatch { .. })
        ));

        // Unknown property value is valid in PropertyObservation.
        let mut unknown_val = sample_pack()?;
        unknown_val.records[0].observations[0].value = PropertyValue::Unknown;
        unknown_val.validate()?;

        // Self-overlapping parent-child namespaces in manifest fail with NamespaceConflict.
        for pair in [
            vec![
                "org.mlrust.steels".to_owned(),
                "org.mlrust.steels.sub".to_owned(),
            ],
            vec![
                "org.mlrust.steels.sub".to_owned(),
                "org.mlrust.steels".to_owned(),
            ],
        ] {
            let mut self_overlap = sample_pack()?;
            self_overlap.manifest.namespaces = pair;
            assert!(matches!(
                self_overlap.validate(),
                Err(CatalogError::NamespaceConflict { .. })
            ));
        }

        // Malformed pinned_digest on dependency fails validation.
        let mut bad_dep = sample_pack()?;
        bad_dep.manifest.dependencies.push(PackDependency {
            pack_id: "org.mlrust.base".to_owned(),
            min_version: PackReleaseVersion::new(1, 0, 0, None)?,
            max_version: None,
            pinned_version: None,
            pinned_digest: Some("sha256:short".to_owned()),
        });
        assert!(matches!(
            bad_dep.validate(),
            Err(CatalogError::PackValidation { .. })
        ));

        // Blank ProductForm::Custom on CatalogRecord fails validation.
        let mut bad_form = sample_pack()?;
        bad_form.records[0].form = ProductForm::Custom("  ".to_owned());
        assert!(matches!(
            bad_form.validate(),
            Err(CatalogError::MissingData { .. })
        ));
        Ok(())
    }

    #[cfg(feature = "json")]
    #[test]
    fn json_round_trip_with_custom_extensions() -> Result<(), Box<dyn std::error::Error>> {
        let mut pack = sample_pack()?;
        let mut nested = BTreeMap::new();
        let _ = nested.insert(
            "standard".to_owned(),
            ExtensionValue::String("EN 10025-2".to_owned()),
        );
        let _ = nested.insert("verified".to_owned(), ExtensionValue::Bool(true));
        let _ = nested.insert("coupon_count".to_owned(), ExtensionValue::Int(12));
        let _ = nested.insert("note".to_owned(), ExtensionValue::Null);
        let _ = nested.insert(
            "samples".to_owned(),
            ExtensionValue::Array(vec![
                ExtensionValue::Float(358.5),
                ExtensionValue::Float(361.0),
            ]),
        );
        let _ = pack.records[0]
            .extensions
            .insert("custom_audit".to_owned(), ExtensionValue::Object(nested));
        pack.manifest.digest = Some(pack.compute_digest()?);

        let json_compact = pack.to_json_string()?;
        let from_str = CatalogPack::from_json_str(&json_compact)?;
        from_str.validate()?;
        assert_eq!(from_str, pack);

        let file_path =
            std::env::temp_dir().join(format!("matlr_pack_roundtrip_{}.json", std::process::id()));
        pack.save_json_file(&file_path)?;
        let from_file = CatalogPack::load_json_file(&file_path);
        let _ = std::fs::remove_file(&file_path);
        let loaded = from_file?;
        loaded.validate()?;
        assert_eq!(loaded, pack);
        Ok(())
    }
}
