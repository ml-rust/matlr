//! Reproducible project material snapshots, pack pinning, overrides, and catalog diffing.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::catalog::applicability::{ApplicabilityMatch, QueryContext};
use crate::catalog::error::{CatalogError, CatalogResult};
use crate::catalog::evidence::{EvidenceRecord, PropertyValue, ValueBasis};
use crate::catalog::identity::{
    LifecycleState, PackReleaseVersion, QualifiedId, RecordRevision, SchemaVersion,
};
use crate::catalog::pack::{
    PropertyObservation, namespace_covers, validate_reverse_dns, validate_sha256_digest,
};
use crate::catalog::quantity::{QuantityKind, UnitSpec};
use crate::catalog::resolver::{
    MaterialCatalog, ObservationSource, ResolvedProperty, property_values_agree,
    resolve_observations,
};

/// Current project snapshot format schema version supported by this reader.
pub const SNAPSHOT_SCHEMA_VERSION: SchemaVersion = SchemaVersion::new(1, 0);

const OVERRIDE_PACK_ID: &str = "project.override";

/// Pinned catalog pack release version and content digest recorded in a [`ProjectSnapshot`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PinnedPack {
    /// Reverse-DNS identifier of the pinned catalog pack.
    pub pack_id: String,
    /// Exact pinned semantic release version.
    pub version: PackReleaseVersion,
    /// Exact pinned canonical SHA-256 content digest (`sha256:<64hex>`).
    pub digest: String,
}

impl PinnedPack {
    /// Validates the pinned pack identifier, release version, and canonical SHA-256 digest string.
    pub fn validate(&self) -> CatalogResult<()> {
        validate_reverse_dns("pinned pack_id", &self.pack_id)?;
        self.version.validate()?;
        validate_sha256_digest(
            &self.digest,
            &format!("PinnedPack[{}].digest", self.pack_id),
        )?;
        Ok(())
    }
}

/// Recorded property resolution entry stored inside a [`ProjectSnapshot`] for offline reproducibility.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotPropertyEntry {
    /// Operating and geometric query conditions used to resolve this property.
    pub context: QueryContext,
    /// Optional preferred statistical/normative basis passed at resolution time.
    pub preferred_basis: Option<ValueBasis>,
    /// Optional jurisdiction code passed at resolution time.
    pub jurisdiction: Option<String>,
    /// Resolved property value, applicability, evidence, and record identity.
    pub resolved: ResolvedProperty,
}

impl SnapshotPropertyEntry {
    /// Validates query context, record identity, unit compatibility, property value, applicability, and evidence.
    pub fn validate(&self) -> CatalogResult<()> {
        self.context.validate()?;
        self.resolved.record_id.validate()?;
        self.resolved.record_revision.validate()?;
        if let QuantityKind::Custom { name, .. } = &self.resolved.property
            && name.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "QuantityKind::Custom.name".to_owned(),
            });
        }
        if self.resolved.pack_id.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: format!(
                    "SnapshotPropertyEntry[{}].resolved.pack_id",
                    self.resolved.record_id
                ),
            });
        }
        if let Some(ref jur) = self.jurisdiction
            && jur.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: format!(
                    "SnapshotPropertyEntry[{}].jurisdiction",
                    self.resolved.record_id
                ),
            });
        }
        self.resolved.value.validate()?;
        self.resolved.applicability.validate()?;
        self.resolved.evidence.validate()?;
        validate_property_value_units(&self.resolved.property, &self.resolved.value)?;
        Ok(())
    }
}

/// Project-local override derived from a parent catalog material with distinct identity and provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialOverride {
    /// Distinct qualified identifier for this overridden material (must differ from `parent_id`).
    pub id: QualifiedId,
    /// Revision identifier for this override.
    pub revision: RecordRevision,
    /// Parent catalog material identifier used for fallback on un-overridden properties.
    pub parent_id: QualifiedId,
    /// Optional pinned revision of the parent catalog material.
    pub parent_revision: Option<RecordRevision>,
    /// Engineering justification explaining why the parent material was overridden.
    pub reason: String,
    /// Author or responsible engineer for this override.
    pub author: String,
    /// Overriding condition-scoped property observations evaluated before falling back to parent.
    pub observations: Vec<PropertyObservation>,
    /// Supporting provenance records referenced by `observations`.
    pub evidence: BTreeMap<String, EvidenceRecord>,
}

impl MaterialOverride {
    /// Validates distinct override identity, parent reference, metadata, observations, and evidence links.
    pub fn validate(&self) -> CatalogResult<()> {
        self.id.validate()?;
        self.revision.validate()?;
        self.parent_id.validate()?;
        if let Some(ref parent_rev) = self.parent_revision {
            parent_rev.validate()?;
        }
        if self.id == self.parent_id {
            return Err(CatalogError::PackValidation {
                pack: self.id.to_string(),
                reason: "material override id must differ from parent_id".to_owned(),
            });
        }
        if self.reason.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: format!("MaterialOverride[{}].reason", self.id),
            });
        }
        if self.author.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: format!("MaterialOverride[{}].author", self.id),
            });
        }
        for (key, ev) in &self.evidence {
            if key.trim().is_empty() {
                return Err(CatalogError::MissingData {
                    item: format!("MaterialOverride[{}].evidence key", self.id),
                });
            }
            ev.validate()?;
        }
        for obs in &self.observations {
            obs.validate()?;
            if !self.evidence.contains_key(&obs.evidence_id) {
                return Err(CatalogError::MissingData {
                    item: format!(
                        "evidence `{}` referenced by override `{}`",
                        obs.evidence_id, self.id
                    ),
                });
            }
        }
        Ok(())
    }
}

/// Classification of how a catalog pack changed between a [`ProjectSnapshot`] and a [`MaterialCatalog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PackDiffKind {
    /// Loaded pack version and digest match the snapshot pin.
    Unchanged,
    /// Loaded pack version or content digest changed relative to the snapshot pin.
    Updated,
    /// Pinned pack is absent from the target catalog.
    MissingFromCatalog,
    /// Pack is loaded in the target catalog but is not pinned in the snapshot.
    UnpinnedInCatalog,
}

/// Pack-level version and digest delta between a [`ProjectSnapshot`] and a [`MaterialCatalog`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackDiff {
    /// Reverse-DNS pack identifier.
    pub pack_id: String,
    /// Classification of the pack-level difference.
    pub kind: PackDiffKind,
    /// Pack release version pinned in the snapshot, if pinned.
    pub snapshot_version: Option<PackReleaseVersion>,
    /// Pack release version loaded in the target catalog, if present.
    pub catalog_version: Option<PackReleaseVersion>,
    /// Canonical SHA-256 content digest pinned in the snapshot, if pinned.
    pub snapshot_digest: Option<String>,
    /// Canonical SHA-256 content digest in the target catalog, if present.
    pub catalog_digest: Option<String>,
}

/// Classification of how a snapshotted property resolution differs in a target [`MaterialCatalog`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PropertyDiffKind {
    /// Resolved value, basis, applicability, evidence, and record revision match identically.
    Unchanged,
    /// Property value changed in the target catalog.
    ValueChanged,
    /// Property value stayed equivalent, while basis, applicability, evidence, or pack changed.
    MetadataChanged,
    /// Original record revision is absent in the target catalog, and another revision resolved identically.
    RevisionChanged,
    /// Record or property is no longer present in the target catalog.
    MissingInCatalog,
    /// Target catalog record is marked `LifecycleState::Deprecated`.
    RecordDeprecated {
        /// Deprecation reason reported on the target catalog record.
        reason: String,
    },
    /// Re-resolution in the target catalog failed with a conflict, ambiguity, or condition error.
    ResolutionError,
}

/// Property-level difference between a [`SnapshotPropertyEntry`] and a [`MaterialCatalog`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropertyDiff {
    /// Qualified identifier of the evaluated material record.
    pub record_id: QualifiedId,
    /// Record revision captured in the snapshot.
    pub snapshot_revision: RecordRevision,
    /// Record revision resolved in the target catalog, if any.
    pub catalog_revision: Option<RecordRevision>,
    /// Engineering quantity kind evaluated.
    pub property: QuantityKind,
    /// Query context captured in the snapshot entry.
    pub context: QueryContext,
    /// Classification of the property-level delta.
    pub kind: PropertyDiffKind,
    /// Value recorded in the snapshot.
    pub snapshot_value: PropertyValue,
    /// Value resolved in the target catalog, if available.
    pub catalog_value: Option<PropertyValue>,
    /// Optional diagnostic detail explaining revision shifts or resolution errors.
    pub detail: Option<String>,
}

/// Status of a [`MaterialOverride`]'s parent record inside a target [`MaterialCatalog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum OverrideParentStatus {
    /// Parent record is present and active (`SolverReady`, `Generic`, or `Indexed`).
    Active,
    /// Parent record is present in the catalog but marked `LifecycleState::Deprecated`.
    Deprecated,
    /// Specific pinned `parent_revision` is absent from the catalog while other revisions exist.
    RevisionMissing,
    /// Multiple revisions exist for `parent_id` without a pinned `parent_revision`.
    Ambiguous,
    /// Parent record `parent_id` is not present in the target catalog.
    Missing,
}

/// Impact summary for one [`MaterialOverride`] evaluated against a target [`MaterialCatalog`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverrideImpact {
    /// Identifier of the project override.
    pub override_id: QualifiedId,
    /// Revision of the project override.
    pub override_revision: RecordRevision,
    /// Parent catalog material identifier.
    pub parent_id: QualifiedId,
    /// Optional pinned parent revision from the override.
    pub parent_revision: Option<RecordRevision>,
    /// Status of the parent record in the target catalog.
    pub parent_status: OverrideParentStatus,
    /// Lifecycle state of the parent record when uniquely located in the target catalog.
    pub parent_lifecycle: Option<LifecycleState>,
    /// Sorted deduplicated list of quantities overridden by this override.
    pub overridden_properties: Vec<QuantityKind>,
    /// Optional diagnostic detail (such as deprecation reason or replacement ID).
    pub detail: Option<String>,
}

/// Complete comparison report produced by [`ProjectSnapshot::diff`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotDiff {
    /// Pack-level version and digest differences ordered by `pack_id`.
    pub pack_diffs: Vec<PackDiff>,
    /// Property-level value, provenance, and revision differences in snapshot entry order.
    pub property_diffs: Vec<PropertyDiff>,
    /// Parent-record status and impact summary for every override.
    pub override_impacts: Vec<OverrideImpact>,
}

impl SnapshotDiff {
    /// Returns `true` when any pack changed, any snapshotted property changed/failed, or any
    /// override parent is not [`OverrideParentStatus::Active`].
    pub fn has_changes(&self) -> bool {
        self.pack_diffs
            .iter()
            .any(|p| p.kind != PackDiffKind::Unchanged)
            || self
                .property_diffs
                .iter()
                .any(|p| p.kind != PropertyDiffKind::Unchanged)
            || self
                .override_impacts
                .iter()
                .any(|o| o.parent_status != OverrideParentStatus::Active)
    }

    /// Returns `true` when all packs, properties, and override parents match cleanly without drift.
    pub fn is_clean(&self) -> bool {
        !self.has_changes()
    }
}

/// Reproducible project-level material lockfile pinning pack releases, digests, resolved values,
/// query conditions, evidence, and project-local material overrides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectSnapshot {
    /// Snapshot format schema version (`major.minor`).
    pub schema_version: SchemaVersion,
    /// Pinned catalog packs keyed by `pack_id`.
    pub pinned_packs: BTreeMap<String, PinnedPack>,
    /// Saved property resolutions ordered deterministically by `(record_id, record_revision, property)`.
    pub entries: Vec<SnapshotPropertyEntry>,
    /// Project-local material overrides ordered deterministically by `(id, revision)`.
    pub overrides: Vec<MaterialOverride>,
}

impl Default for ProjectSnapshot {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectSnapshot {
    /// Creates an empty [`ProjectSnapshot`] at [`SNAPSHOT_SCHEMA_VERSION`].
    pub fn new() -> Self {
        Self {
            schema_version: SNAPSHOT_SCHEMA_VERSION,
            pinned_packs: BTreeMap::new(),
            entries: Vec::new(),
            overrides: Vec::new(),
        }
    }

    /// Creates a [`ProjectSnapshot`] pinning every pack currently loaded in `catalog`.
    pub fn from_catalog(catalog: &MaterialCatalog) -> CatalogResult<Self> {
        let mut snapshot = Self::new();
        for (pack_id, pack) in catalog.packs() {
            let digest = catalog
                .pack_digest(pack_id)
                .ok_or_else(|| CatalogError::MissingData {
                    item: format!("digest for loaded pack `{pack_id}`"),
                })?
                .to_owned();
            snapshot.pin_pack(PinnedPack {
                pack_id: pack_id.clone(),
                version: pack.manifest.version.clone(),
                digest,
            })?;
        }
        Ok(snapshot)
    }

    /// Validates and pins a catalog pack release and digest.
    ///
    /// Rejects conflicting pins for the same `pack_id`.
    pub fn pin_pack(&mut self, pack: PinnedPack) -> CatalogResult<()> {
        pack.validate()?;
        if let Some(existing) = self.pinned_packs.get(&pack.pack_id) {
            if existing == &pack {
                return Ok(());
            }
            return Err(CatalogError::PackValidation {
                pack: pack.pack_id,
                reason: "conflicting pin for already-pinned pack_id".to_owned(),
            });
        }
        let _ = self.pinned_packs.insert(pack.pack_id.clone(), pack);
        Ok(())
    }

    /// Validates schema compatibility, pinned packs, saved entries, and overrides.
    pub fn validate(&self) -> CatalogResult<()> {
        if !self
            .schema_version
            .is_compatible_with(SNAPSHOT_SCHEMA_VERSION)
        {
            return Err(CatalogError::UnsupportedSchema {
                version: self.schema_version.to_string(),
                supported: SNAPSHOT_SCHEMA_VERSION.to_string(),
            });
        }

        for (key, pinned) in &self.pinned_packs {
            pinned.validate()?;
            if key != &pinned.pack_id {
                return Err(CatalogError::PackValidation {
                    pack: pinned.pack_id.clone(),
                    reason: format!(
                        "pinned_packs key `{key}` does not match pack_id `{}`",
                        pinned.pack_id
                    ),
                });
            }
        }

        for entry in &self.entries {
            entry.validate()?;
        }

        let mut seen_overrides = BTreeSet::new();
        for ov in &self.overrides {
            ov.validate()?;
            if !seen_overrides.insert((&ov.id, &ov.revision)) {
                return Err(CatalogError::DuplicateRecord {
                    id: format!("{}@{}", ov.id, ov.revision),
                });
            }
        }

        self.validate_override_cycles()?;

        Ok(())
    }

    /// Records a resolved property entry in the snapshot, replacing any existing entry with the
    /// same `(record_id, record_revision, property, context, preferred_basis, jurisdiction)`.
    pub fn record_resolution(
        &mut self,
        context: QueryContext,
        preferred_basis: Option<ValueBasis>,
        jurisdiction: Option<String>,
        resolved: ResolvedProperty,
    ) -> CatalogResult<()> {
        let entry = SnapshotPropertyEntry {
            context,
            preferred_basis,
            jurisdiction,
            resolved,
        };
        entry.validate()?;

        let key = (
            &entry.resolved.record_id,
            &entry.resolved.record_revision,
            &entry.resolved.property,
        );
        let lo = self.entries.partition_point(|e| entry_sort_key(e) < key);
        let hi = lo + self.entries[lo..].partition_point(|e| entry_sort_key(e) == key);

        if let Some(existing) = self.entries[lo..hi].iter_mut().find(|existing| {
            existing.context == entry.context
                && existing.preferred_basis == entry.preferred_basis
                && existing.jurisdiction == entry.jurisdiction
        }) {
            *existing = entry;
        } else {
            self.entries.insert(hi, entry);
        }
        Ok(())
    }

    /// Resolves a property against `self` and `catalog` and records the resolved entry.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_and_record(
        &mut self,
        catalog: &MaterialCatalog,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
        property: &QuantityKind,
        ctx: &QueryContext,
        preferred_basis: Option<ValueBasis>,
        jurisdiction: Option<&str>,
    ) -> CatalogResult<ResolvedProperty> {
        let resolved = self.resolve_from_snapshot(
            Some(catalog),
            id,
            revision,
            property,
            ctx,
            preferred_basis,
            jurisdiction,
        )?;
        self.record_resolution(
            ctx.clone(),
            preferred_basis,
            jurisdiction.map(str::to_owned),
            resolved.clone(),
        )?;
        Ok(resolved)
    }

    /// Validates and adds a [`MaterialOverride`] in deterministic `(id, revision)` order.
    pub fn add_override(&mut self, material_override: MaterialOverride) -> CatalogResult<()> {
        material_override.validate()?;
        let key = (&material_override.id, &material_override.revision);
        let pos = self
            .overrides
            .partition_point(|ov| override_sort_key(ov) < key);
        if let Some(existing) = self.overrides.get(pos)
            && override_sort_key(existing) == key
        {
            return Err(CatalogError::DuplicateRecord {
                id: format!("{}@{}", material_override.id, material_override.revision),
            });
        }
        self.overrides.insert(pos, material_override);
        Ok(())
    }

    /// Verifies that every pinned pack in `self.pinned_packs` is loaded in `catalog` with the
    /// exact pinned release version and canonical SHA-256 content digest.
    pub fn verify_pinned_packs(&self, catalog: &MaterialCatalog) -> CatalogResult<()> {
        for (pack_id, pinned) in &self.pinned_packs {
            let Some(loaded_pack) = catalog.packs().get(pack_id) else {
                return Err(CatalogError::MissingPinnedPack {
                    pack: pack_id.clone(),
                    constraint: format!("expected {} ({})", pinned.version, pinned.digest),
                });
            };
            if loaded_pack.manifest.version != pinned.version {
                return Err(CatalogError::MissingPinnedPack {
                    pack: pack_id.clone(),
                    constraint: format!(
                        "pinned {}, found {}",
                        pinned.version, loaded_pack.manifest.version
                    ),
                });
            }
            let actual_digest =
                catalog
                    .pack_digest(pack_id)
                    .ok_or_else(|| CatalogError::MissingData {
                        item: format!("digest for loaded pack `{pack_id}`"),
                    })?;
            if actual_digest != pinned.digest {
                return Err(CatalogError::DigestMismatch {
                    subject: pack_id.clone(),
                    expected: pinned.digest.clone(),
                    actual: actual_digest.to_owned(),
                });
            }
        }
        Ok(())
    }

    /// Computes pack, property, and override-parent deltas between `self` and `catalog`.
    pub fn diff(&self, catalog: &MaterialCatalog) -> SnapshotDiff {
        let mut all_pack_ids = BTreeSet::new();
        for pid in self.pinned_packs.keys() {
            let _ = all_pack_ids.insert(pid.as_str());
        }
        for pid in catalog.packs().keys() {
            let _ = all_pack_ids.insert(pid.as_str());
        }

        let mut pack_diffs = Vec::with_capacity(all_pack_ids.len());
        for pid in all_pack_ids {
            let snap_pin = self.pinned_packs.get(pid);
            let cat_pack = catalog.packs().get(pid);
            let cat_digest = catalog.pack_digest(pid).map(str::to_owned);

            let (kind, snapshot_version, catalog_version, snapshot_digest, catalog_digest) =
                match (snap_pin, cat_pack) {
                    (Some(pin), Some(pack)) => {
                        let same_ver = pack.manifest.version == pin.version;
                        let same_dig = cat_digest.as_deref() == Some(pin.digest.as_str());
                        let kind = if same_ver && same_dig {
                            PackDiffKind::Unchanged
                        } else {
                            PackDiffKind::Updated
                        };
                        (
                            kind,
                            Some(pin.version.clone()),
                            Some(pack.manifest.version.clone()),
                            Some(pin.digest.clone()),
                            cat_digest,
                        )
                    }
                    (Some(pin), None) => (
                        PackDiffKind::MissingFromCatalog,
                        Some(pin.version.clone()),
                        None,
                        Some(pin.digest.clone()),
                        None,
                    ),
                    (None, Some(pack)) => (
                        PackDiffKind::UnpinnedInCatalog,
                        None,
                        Some(pack.manifest.version.clone()),
                        None,
                        cat_digest,
                    ),
                    (None, None) => continue,
                };

            pack_diffs.push(PackDiff {
                pack_id: pid.to_owned(),
                kind,
                snapshot_version,
                catalog_version,
                snapshot_digest,
                catalog_digest,
            });
        }

        let property_diffs = self
            .entries
            .iter()
            .map(|entry| self.diff_property_entry(entry, catalog))
            .collect();

        let override_impacts = self
            .overrides
            .iter()
            .map(|ov| diff_override_impact(ov, catalog))
            .collect();

        SnapshotDiff {
            pack_diffs,
            property_diffs,
            override_impacts,
        }
    }

    /// Resolves a property using snapshot overrides, saved snapshot entries, and optional pinned catalog fallback.
    ///
    /// Resolution order:
    /// 1. Matching [`MaterialOverride`] in `self.overrides`, falling back to `parent_id` if the
    ///    override does not define `property`.
    /// 2. Matching saved [`SnapshotPropertyEntry`] in `self.entries` (works offline with
    ///    `catalog == None` or when the pack is absent/upgraded).
    /// 3. If not cached in `self.entries`, requires `catalog == Some(...)`, verifies
    ///    [`Self::verify_pinned_packs`], and resolves from `catalog`.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_from_snapshot(
        &self,
        catalog: Option<&MaterialCatalog>,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
        property: &QuantityKind,
        ctx: &QueryContext,
        preferred_basis: Option<ValueBasis>,
        jurisdiction: Option<&str>,
    ) -> CatalogResult<ResolvedProperty> {
        if !self
            .schema_version
            .is_compatible_with(SNAPSHOT_SCHEMA_VERSION)
        {
            return Err(CatalogError::UnsupportedSchema {
                version: self.schema_version.to_string(),
                supported: SNAPSHOT_SCHEMA_VERSION.to_string(),
            });
        }
        ctx.validate()?;

        let mut visited = BTreeSet::new();
        let mut order = Vec::new();
        self.resolve_recursive(
            catalog,
            id,
            revision,
            property,
            ctx,
            preferred_basis,
            jurisdiction,
            &mut visited,
            &mut order,
        )
    }

    /// Parses and validates a [`ProjectSnapshot`] from a JSON string.
    #[cfg(feature = "json")]
    pub fn from_json_str(json: &str) -> CatalogResult<Self> {
        let mut snapshot: Self =
            serde_json::from_str(json).map_err(|err| CatalogError::PackValidation {
                pack: "snapshot".to_owned(),
                reason: format!("failed to parse project snapshot JSON: {err}"),
            })?;
        snapshot.validate()?;
        snapshot.sort_storage();
        Ok(snapshot)
    }

    /// Serializes this [`ProjectSnapshot`] to a compact JSON string.
    #[cfg(feature = "json")]
    pub fn to_json_string(&self) -> CatalogResult<String> {
        serde_json::to_string(self).map_err(|err| CatalogError::PackValidation {
            pack: "snapshot".to_owned(),
            reason: format!("failed to serialize project snapshot JSON: {err}"),
        })
    }

    /// Serializes this [`ProjectSnapshot`] to a pretty-printed JSON string.
    #[cfg(feature = "json")]
    pub fn to_json_string_pretty(&self) -> CatalogResult<String> {
        serde_json::to_string_pretty(self).map_err(|err| CatalogError::PackValidation {
            pack: "snapshot".to_owned(),
            reason: format!("failed to serialize project snapshot JSON: {err}"),
        })
    }

    /// Reads and parses a [`ProjectSnapshot`] from a JSON file on disk.
    #[cfg(feature = "json")]
    pub fn load_json_file(path: impl AsRef<std::path::Path>) -> CatalogResult<Self> {
        let path_ref = path.as_ref();
        let contents =
            std::fs::read_to_string(path_ref).map_err(|err| CatalogError::PackValidation {
                pack: path_ref.display().to_string(),
                reason: format!("failed to read project snapshot file: {err}"),
            })?;
        Self::from_json_str(&contents)
    }

    /// Serializes and writes this [`ProjectSnapshot`] to a pretty JSON file on disk.
    #[cfg(feature = "json")]
    pub fn save_json_file(&self, path: impl AsRef<std::path::Path>) -> CatalogResult<()> {
        let path_ref = path.as_ref();
        let json = self.to_json_string_pretty()?;
        std::fs::write(path_ref, json).map_err(|err| CatalogError::PackValidation {
            pack: "snapshot".to_owned(),
            reason: format!(
                "failed to write project snapshot file `{}`: {err}",
                path_ref.display()
            ),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_recursive(
        &self,
        catalog: Option<&MaterialCatalog>,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
        property: &QuantityKind,
        ctx: &QueryContext,
        preferred_basis: Option<ValueBasis>,
        jurisdiction: Option<&str>,
        visited_overrides: &mut BTreeSet<(QualifiedId, RecordRevision)>,
        visit_order: &mut Vec<String>,
    ) -> CatalogResult<ResolvedProperty> {
        let (target_id, target_rev) = match self.resolve_override_chain(
            catalog,
            id,
            revision,
            property,
            ctx,
            preferred_basis,
            jurisdiction,
            visited_overrides,
            visit_order,
        )? {
            OverrideStep::Resolved(resolved) => return Ok(*resolved),
            OverrideStep::FallThrough { id, revision } => (id, revision),
        };

        if let Some(saved) = self.find_saved_entry(
            target_id,
            target_rev,
            property,
            ctx,
            preferred_basis,
            jurisdiction,
        )? {
            return Ok(saved.resolved.clone());
        }

        let Some(cat) = catalog else {
            return Err(self.missing_pinned_pack_offline(target_id));
        };

        self.verify_pinned_packs(cat)?;
        cat.resolve_property(
            target_id,
            target_rev,
            property,
            ctx,
            preferred_basis,
            jurisdiction,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_override_chain<'a>(
        &'a self,
        catalog: Option<&MaterialCatalog>,
        id: &'a QualifiedId,
        revision: Option<&'a RecordRevision>,
        property: &QuantityKind,
        ctx: &QueryContext,
        preferred_basis: Option<ValueBasis>,
        jurisdiction: Option<&str>,
        visited_overrides: &mut BTreeSet<(QualifiedId, RecordRevision)>,
        visit_order: &mut Vec<String>,
    ) -> CatalogResult<OverrideStep<'a>> {
        let Some(ov) = self.find_override(id, revision)? else {
            return Ok(OverrideStep::FallThrough { id, revision });
        };

        if ov.id == ov.parent_id {
            return Err(CatalogError::PackValidation {
                pack: ov.id.to_string(),
                reason: "material override id must differ from parent_id".to_owned(),
            });
        }
        let label = format!("{}@{}", ov.id, ov.revision);
        if !visited_overrides.insert((ov.id.clone(), ov.revision.clone())) {
            return Err(build_cycle_error(visit_order, &label));
        }
        visit_order.push(label);

        let empty_jurisdictions = BTreeMap::new();
        let jurisdictions = catalog.map_or(&empty_jurisdictions, MaterialCatalog::jurisdictions);
        let source = ObservationSource {
            record_id: &ov.id,
            record_revision: &ov.revision,
            pack_id: OVERRIDE_PACK_ID,
            default_form: None,
            observations: &ov.observations,
            evidence: &ov.evidence,
        };

        match resolve_observations(
            source,
            jurisdictions,
            property,
            ctx,
            preferred_basis,
            jurisdiction,
        ) {
            Ok(resolved) => Ok(OverrideStep::Resolved(Box::new(resolved))),
            Err(CatalogError::MissingData { .. } | CatalogError::UnsupportedCondition { .. }) => {
                self.resolve_override_chain(
                    catalog,
                    &ov.parent_id,
                    ov.parent_revision.as_ref(),
                    property,
                    ctx,
                    preferred_basis,
                    jurisdiction,
                    visited_overrides,
                    visit_order,
                )
            }
            Err(err) => Err(err),
        }
    }

    #[cfg(feature = "json")]
    fn sort_storage(&mut self) {
        self.overrides
            .sort_by(|a, b| override_sort_key(a).cmp(&override_sort_key(b)));
        self.entries
            .sort_by(|a, b| entry_sort_key(a).cmp(&entry_sort_key(b)));
    }

    fn validate_override_cycles(&self) -> CatalogResult<()> {
        if self.overrides.is_empty() {
            return Ok(());
        }
        let mut by_id: BTreeMap<&QualifiedId, Vec<&MaterialOverride>> = BTreeMap::new();
        for ov in &self.overrides {
            by_id.entry(&ov.id).or_default().push(ov);
        }

        let mut safe: BTreeSet<(&QualifiedId, &RecordRevision)> = BTreeSet::new();
        for start in &self.overrides {
            let start_key = (&start.id, &start.revision);
            if safe.contains(&start_key) {
                continue;
            }

            let mut visiting: BTreeSet<(&QualifiedId, &RecordRevision)> = BTreeSet::new();
            let mut order: Vec<String> = Vec::new();
            let mut current = start;

            loop {
                let key = (&current.id, &current.revision);
                if safe.contains(&key) {
                    break;
                }
                let label = format!("{}@{}", current.id, current.revision);
                if !visiting.insert(key) {
                    return Err(build_cycle_error(&order, &label));
                }
                order.push(label);

                match lookup_override_in_map(
                    &by_id,
                    &current.parent_id,
                    current.parent_revision.as_ref(),
                )? {
                    Some(parent_ov) => current = parent_ov,
                    None => break,
                }
            }

            safe.extend(visiting);
        }
        Ok(())
    }

    pub(crate) fn find_override(
        &self,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
    ) -> CatalogResult<Option<&MaterialOverride>> {
        match revision {
            Some(rev) => {
                let key = (id, rev);
                let pos = self
                    .overrides
                    .partition_point(|ov| override_sort_key(ov) < key);
                Ok(self
                    .overrides
                    .get(pos)
                    .filter(|ov| override_sort_key(ov) == key))
            }
            None => {
                let lo = self.overrides.partition_point(|ov| &ov.id < id);
                let hi = lo + self.overrides[lo..].partition_point(|ov| &ov.id == id);
                let matches = &self.overrides[lo..hi];
                match matches.len() {
                    0 => Ok(None),
                    1 => Ok(matches.first()),
                    count => Err(CatalogError::AmbiguousMatch {
                        subject: id.to_string(),
                        count,
                    }),
                }
            }
        }
    }

    pub(crate) fn override_root_parent<'a>(
        &'a self,
        ov: &'a MaterialOverride,
    ) -> CatalogResult<(&'a QualifiedId, Option<&'a RecordRevision>)> {
        let mut visited = BTreeSet::new();
        let mut order = Vec::new();
        let mut current = ov;
        loop {
            if current.id == current.parent_id {
                return Err(CatalogError::PackValidation {
                    pack: current.id.to_string(),
                    reason: "material override id must differ from parent_id".to_owned(),
                });
            }
            let label = format!("{}@{}", current.id, current.revision);
            if !visited.insert((current.id.clone(), current.revision.clone())) {
                return Err(build_cycle_error(&order, &label));
            }
            order.push(label);

            match self.find_override(&current.parent_id, current.parent_revision.as_ref())? {
                Some(parent_ov) => current = parent_ov,
                None => return Ok((&current.parent_id, current.parent_revision.as_ref())),
            }
        }
    }

    pub(crate) fn saved_entry_revision(
        &self,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
    ) -> CatalogResult<Option<RecordRevision>> {
        match revision {
            Some(rev) => {
                let lo = self.entries.partition_point(|e| {
                    (&e.resolved.record_id, &e.resolved.record_revision) < (id, rev)
                });
                let exists = self.entries.get(lo).is_some_and(|e| {
                    &e.resolved.record_id == id && &e.resolved.record_revision == rev
                });
                Ok(exists.then(|| rev.clone()))
            }
            None => {
                let lo = self.entries.partition_point(|e| &e.resolved.record_id < id);
                let hi = lo + self.entries[lo..].partition_point(|e| &e.resolved.record_id == id);
                let slice = &self.entries[lo..hi];
                let Some(first) = slice.first() else {
                    return Ok(None);
                };
                let first_rev = &first.resolved.record_revision;
                let mut distinct_revs = BTreeSet::new();
                let _ = distinct_revs.insert(first_rev);
                let mut cursor =
                    slice.partition_point(|e| &e.resolved.record_revision == first_rev);
                while let Some(entry) = slice.get(cursor) {
                    let next_rev = &entry.resolved.record_revision;
                    let _ = distinct_revs.insert(next_rev);
                    let step = slice[cursor..]
                        .partition_point(|e| &e.resolved.record_revision == next_rev);
                    cursor += step;
                }
                if distinct_revs.len() > 1 {
                    return Err(CatalogError::AmbiguousMatch {
                        subject: id.to_string(),
                        count: distinct_revs.len(),
                    });
                }
                Ok(Some(first_rev.clone()))
            }
        }
    }

    fn matching_entries_for_key(
        &self,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
        property: &QuantityKind,
    ) -> Vec<&SnapshotPropertyEntry> {
        match revision {
            Some(rev) => {
                let key = (id, rev, property);
                let lo = self.entries.partition_point(|e| entry_sort_key(e) < key);
                let hi = lo + self.entries[lo..].partition_point(|e| entry_sort_key(e) == key);
                self.entries[lo..hi].iter().collect()
            }
            None => {
                let lo = self.entries.partition_point(|e| &e.resolved.record_id < id);
                let hi = lo + self.entries[lo..].partition_point(|e| &e.resolved.record_id == id);
                let id_slice = &self.entries[lo..hi];
                let mut matches = Vec::new();
                let mut cursor = 0;
                while let Some(entry) = id_slice.get(cursor) {
                    let rev = &entry.resolved.record_revision;
                    let rev_len =
                        id_slice[cursor..].partition_point(|e| &e.resolved.record_revision == rev);
                    let rev_slice = &id_slice[cursor..cursor + rev_len];
                    let p_lo = rev_slice.partition_point(|e| &e.resolved.property < property);
                    let p_hi = p_lo
                        + rev_slice[p_lo..].partition_point(|e| &e.resolved.property == property);
                    matches.extend(&rev_slice[p_lo..p_hi]);
                    cursor += rev_len;
                }
                matches
            }
        }
    }

    fn find_saved_entry(
        &self,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
        property: &QuantityKind,
        ctx: &QueryContext,
        preferred_basis: Option<ValueBasis>,
        jurisdiction: Option<&str>,
    ) -> CatalogResult<Option<&SnapshotPropertyEntry>> {
        let candidates = self.matching_entries_for_key(id, revision, property);
        if candidates.is_empty() {
            return Ok(None);
        }

        let exact: Vec<&SnapshotPropertyEntry> = candidates
            .iter()
            .copied()
            .filter(|entry| {
                entry_matches_query(
                    entry,
                    id,
                    revision,
                    property,
                    ctx,
                    preferred_basis,
                    jurisdiction,
                )
            })
            .collect();
        if !exact.is_empty() {
            return select_saved_entry(id, revision, property, &exact);
        }

        let fallback: Vec<&SnapshotPropertyEntry> = candidates
            .iter()
            .copied()
            .filter(|entry| {
                entry.resolved.applicability.evaluate(ctx) == ApplicabilityMatch::Applies
                    && preferred_basis.is_none_or(|b| b == entry.resolved.basis)
                    && entry.jurisdiction.as_deref() == jurisdiction
            })
            .collect();
        if fallback.is_empty() {
            return Ok(None);
        }
        select_saved_entry(id, revision, property, &fallback)
    }

    pub(crate) fn missing_pinned_pack_offline(&self, target_id: &QualifiedId) -> CatalogError {
        if let Some(pin) = self
            .pinned_packs
            .values()
            .find(|p| namespace_covers(&p.pack_id, target_id.namespace()))
            .or_else(|| self.pinned_packs.values().next())
        {
            return CatalogError::MissingPinnedPack {
                pack: pin.pack_id.clone(),
                constraint: format!(
                    "pinned {} ({}) unavailable offline without catalog",
                    pin.version, pin.digest
                ),
            };
        }
        CatalogError::MissingPinnedPack {
            pack: target_id.namespace().to_owned(),
            constraint: "offline without catalog and property not present in snapshot".to_owned(),
        }
    }

    fn diff_property_entry(
        &self,
        entry: &SnapshotPropertyEntry,
        catalog: &MaterialCatalog,
    ) -> PropertyDiff {
        let snap_id = &entry.resolved.record_id;
        let snap_rev = &entry.resolved.record_revision;
        let mut visited = BTreeSet::new();
        let mut order = Vec::new();

        let (target_id, target_rev) = match self.resolve_override_chain(
            Some(catalog),
            snap_id,
            Some(snap_rev),
            &entry.resolved.property,
            &entry.context,
            entry.preferred_basis,
            entry.jurisdiction.as_deref(),
            &mut visited,
            &mut order,
        ) {
            Ok(OverrideStep::Resolved(cat_res)) => {
                return compare_resolution(entry, Ok(*cat_res), None);
            }
            Ok(OverrideStep::FallThrough { id, revision }) => (id, revision),
            Err(err) => return compare_resolution(entry, Err(err), None),
        };

        let exact_res = catalog.resolve_property(
            target_id,
            target_rev,
            &entry.resolved.property,
            &entry.context,
            entry.preferred_basis,
            entry.jurisdiction.as_deref(),
        );

        if let Some(req_rev) = target_rev
            && let Err(CatalogError::MissingData { .. }) = &exact_res
            && catalog.get_exact(target_id, req_rev).is_none()
        {
            let fallback_res = catalog.resolve_property(
                target_id,
                None,
                &entry.resolved.property,
                &entry.context,
                entry.preferred_basis,
                entry.jurisdiction.as_deref(),
            );
            return match fallback_res {
                Ok(new_res) => {
                    let rev_detail = format!(
                        "record revision changed from {req_rev} to {}",
                        new_res.record_revision
                    );
                    let mut diff = compare_resolution(entry, Ok(new_res), Some(rev_detail));
                    if diff.kind == PropertyDiffKind::MetadataChanged
                        || diff.kind == PropertyDiffKind::Unchanged
                    {
                        diff.kind = PropertyDiffKind::RevisionChanged;
                    }
                    diff
                }
                Err(CatalogError::AmbiguousMatch { count, .. }) => PropertyDiff {
                    record_id: snap_id.clone(),
                    snapshot_revision: snap_rev.clone(),
                    catalog_revision: None,
                    property: entry.resolved.property.clone(),
                    context: entry.context.clone(),
                    kind: PropertyDiffKind::RevisionChanged,
                    snapshot_value: entry.resolved.value.clone(),
                    catalog_value: None,
                    detail: Some(format!(
                        "snapshot revision `{req_rev}` absent; {count} candidate revisions exist in catalog"
                    )),
                },
                Err(other) => compare_resolution(entry, Err(other), None),
            };
        }

        let deprecated = exact_res
            .as_ref()
            .ok()
            .and_then(|cat_res| catalog.get_exact(&cat_res.record_id, &cat_res.record_revision))
            .and_then(|rec| match &rec.lifecycle {
                LifecycleState::Deprecated {
                    superseded_by,
                    reason,
                } => Some((superseded_by.clone(), reason.clone())),
                _ => None,
            });

        let mut diff = compare_resolution(entry, exact_res, None);
        if let Some((superseded_by, reason)) = deprecated {
            diff.kind = PropertyDiffKind::RecordDeprecated { reason };
            if let Some(rep) = superseded_by {
                let note = format!("superseded by `{rep}`");
                diff.detail = Some(match diff.detail {
                    Some(existing) => format!("{existing}; {note}"),
                    None => note,
                });
            }
        }
        diff
    }
}

enum OverrideStep<'a> {
    Resolved(Box<ResolvedProperty>),
    FallThrough {
        id: &'a QualifiedId,
        revision: Option<&'a RecordRevision>,
    },
}

fn override_sort_key(ov: &MaterialOverride) -> (&QualifiedId, &RecordRevision) {
    (&ov.id, &ov.revision)
}

fn entry_sort_key(entry: &SnapshotPropertyEntry) -> (&QualifiedId, &RecordRevision, &QuantityKind) {
    (
        &entry.resolved.record_id,
        &entry.resolved.record_revision,
        &entry.resolved.property,
    )
}

fn build_cycle_error(order: &[String], repeated_label: &str) -> CatalogError {
    let mut cycle = match order.iter().position(|item| item == repeated_label) {
        Some(start) => order[start..].to_vec(),
        None => order.to_vec(),
    };
    cycle.push(repeated_label.to_owned());
    CatalogError::DependencyCycle { cycle }
}

fn lookup_override_in_map<'a>(
    by_id: &BTreeMap<&'a QualifiedId, Vec<&'a MaterialOverride>>,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
) -> CatalogResult<Option<&'a MaterialOverride>> {
    let Some(candidates) = by_id.get(id) else {
        return Ok(None);
    };
    match revision {
        Some(rev) => Ok(candidates.iter().copied().find(|ov| &ov.revision == rev)),
        None => match candidates.len() {
            0 => Ok(None),
            1 => Ok(candidates.first().copied()),
            count => Err(CatalogError::AmbiguousMatch {
                subject: id.to_string(),
                count,
            }),
        },
    }
}

fn select_saved_entry<'a>(
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    property: &QuantityKind,
    matches: &[&'a SnapshotPropertyEntry],
) -> CatalogResult<Option<&'a SnapshotPropertyEntry>> {
    if revision.is_none() {
        let mut distinct_revs = BTreeSet::new();
        for entry in matches {
            let _ = distinct_revs.insert(&entry.resolved.record_revision);
        }
        if distinct_revs.len() > 1 {
            return Err(CatalogError::AmbiguousMatch {
                subject: id.to_string(),
                count: distinct_revs.len(),
            });
        }
    }

    let mut distinct_bases = BTreeSet::new();
    for entry in matches {
        let _ = distinct_bases.insert(entry.resolved.basis);
    }
    if distinct_bases.len() > 1 {
        return Err(CatalogError::AmbiguousMatch {
            subject: format!("{id}:{property:?}"),
            count: distinct_bases.len(),
        });
    }

    let Some(&winner) = matches.iter().min_by(|a, b| {
        a.resolved
            .evidence
            .source_id
            .cmp(&b.resolved.evidence.source_id)
            .then_with(|| a.resolved.pack_id.cmp(&b.resolved.pack_id))
    }) else {
        return Ok(None);
    };

    for &other in matches {
        if !property_values_agree(&winner.resolved.value, &other.resolved.value) {
            return Err(CatalogError::ConflictingSources {
                subject: format!("{id}:{property:?}"),
                detail: format!(
                    "saved snapshot entries `{}` and `{}` disagree under basis `{:?}`",
                    winner.resolved.evidence.source_id,
                    other.resolved.evidence.source_id,
                    winner.resolved.basis
                ),
            });
        }
    }

    Ok(Some(winner))
}

fn compare_resolution(
    entry: &SnapshotPropertyEntry,
    res: CatalogResult<ResolvedProperty>,
    detail: Option<String>,
) -> PropertyDiff {
    let (catalog_revision, kind, catalog_value, detail) = match res {
        Ok(cat_res) => {
            let values_same = property_values_agree(&entry.resolved.value, &cat_res.value);
            let kind = if !values_same {
                PropertyDiffKind::ValueChanged
            } else if entry.resolved != cat_res {
                PropertyDiffKind::MetadataChanged
            } else {
                PropertyDiffKind::Unchanged
            };
            (
                Some(cat_res.record_revision),
                kind,
                Some(cat_res.value),
                detail,
            )
        }
        Err(CatalogError::MissingData { .. }) => {
            (None, PropertyDiffKind::MissingInCatalog, None, detail)
        }
        Err(err) => (
            None,
            PropertyDiffKind::ResolutionError,
            None,
            Some(err.to_string()),
        ),
    };

    PropertyDiff {
        record_id: entry.resolved.record_id.clone(),
        snapshot_revision: entry.resolved.record_revision.clone(),
        catalog_revision,
        property: entry.resolved.property.clone(),
        context: entry.context.clone(),
        kind,
        snapshot_value: entry.resolved.value.clone(),
        catalog_value,
        detail,
    }
}

fn diff_override_impact(ov: &MaterialOverride, catalog: &MaterialCatalog) -> OverrideImpact {
    let mut prop_set = BTreeSet::new();
    for obs in &ov.observations {
        let _ = prop_set.insert(obs.property.clone());
    }
    let overridden_properties: Vec<QuantityKind> = prop_set.into_iter().collect();

    let (parent_status, parent_lifecycle, detail) = match &ov.parent_revision {
        Some(pinned_rev) => {
            if let Some(rec) = catalog.get_exact(&ov.parent_id, pinned_rev) {
                lifecycle_to_override_status(rec.lifecycle.clone())
            } else {
                match catalog.get_unique(&ov.parent_id) {
                    Ok(other_rec) => (
                        OverrideParentStatus::RevisionMissing,
                        Some(other_rec.lifecycle.clone()),
                        Some(format!(
                            "parent revision `{pinned_rev}` absent; catalog has `{}`",
                            other_rec.revision
                        )),
                    ),
                    Err(CatalogError::AmbiguousMatch { count, .. }) => (
                        OverrideParentStatus::RevisionMissing,
                        None,
                        Some(format!(
                            "parent revision `{pinned_rev}` absent; {count} other revisions present"
                        )),
                    ),
                    Err(_) => (
                        OverrideParentStatus::Missing,
                        None,
                        Some(format!("parent `{}` not found in catalog", ov.parent_id)),
                    ),
                }
            }
        }
        None => match catalog.get_unique(&ov.parent_id) {
            Ok(rec) => lifecycle_to_override_status(rec.lifecycle.clone()),
            Err(CatalogError::AmbiguousMatch { count, .. }) => (
                OverrideParentStatus::Ambiguous,
                None,
                Some(format!(
                    "parent `{}` matches {count} revisions in catalog",
                    ov.parent_id
                )),
            ),
            Err(_) => (
                OverrideParentStatus::Missing,
                None,
                Some(format!("parent `{}` not found in catalog", ov.parent_id)),
            ),
        },
    };

    OverrideImpact {
        override_id: ov.id.clone(),
        override_revision: ov.revision.clone(),
        parent_id: ov.parent_id.clone(),
        parent_revision: ov.parent_revision.clone(),
        parent_status,
        parent_lifecycle,
        overridden_properties,
        detail,
    }
}

fn lifecycle_to_override_status(
    lifecycle: LifecycleState,
) -> (OverrideParentStatus, Option<LifecycleState>, Option<String>) {
    if let LifecycleState::Deprecated {
        superseded_by,
        reason,
    } = &lifecycle
    {
        let suffix = superseded_by
            .as_ref()
            .map_or_else(String::new, |id| format!(" (superseded by `{id}`)"));
        let detail = Some(format!("{reason}{suffix}"));
        return (OverrideParentStatus::Deprecated, Some(lifecycle), detail);
    }
    (OverrideParentStatus::Active, Some(lifecycle), None)
}

fn entry_matches_query(
    entry: &SnapshotPropertyEntry,
    id: &QualifiedId,
    revision: Option<&RecordRevision>,
    property: &QuantityKind,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> bool {
    &entry.resolved.record_id == id
        && revision.is_none_or(|rev| &entry.resolved.record_revision == rev)
        && &entry.resolved.property == property
        && &entry.context == ctx
        && entry.preferred_basis == preferred_basis
        && entry.jurisdiction.as_deref() == jurisdiction
}

fn validate_property_value_units(
    property: &QuantityKind,
    value: &PropertyValue,
) -> CatalogResult<()> {
    match value {
        PropertyValue::Scalar(uv) => {
            UnitSpec::from_symbol(&uv.original_unit)?.check_quantity(property)?;
        }
        PropertyValue::Range { min, max } => {
            UnitSpec::from_symbol(&min.original_unit)?.check_quantity(property)?;
            UnitSpec::from_symbol(&max.original_unit)?.check_quantity(property)?;
        }
        PropertyValue::OrderedArray(values) => {
            for uv in values {
                UnitSpec::from_symbol(&uv.original_unit)?.check_quantity(property)?;
            }
        }
        PropertyValue::Unknown => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::applicability::Applicability;
    use crate::catalog::evidence::RedistributionStatus;
    use crate::catalog::identity::{ProductForm, StandardRef, StandardRole};
    use crate::catalog::localization::{LocalizedTerms, LocalizedText};
    use crate::catalog::pack::{CURRENT_SCHEMA_VERSION, CatalogPack, CatalogRecord, PackManifest};
    use crate::catalog::quantity::{Interval, UnitValue};
    use crate::solid::MaterialCategory;

    fn make_steel_pack(
        version: PackReleaseVersion,
        record_rev: &str,
        yield_mpa: f64,
        lifecycle: LifecycleState,
    ) -> Result<CatalogPack, Box<dyn std::error::Error>> {
        let mpa = UnitSpec::from_symbol("MPa")?;
        let gpa = UnitSpec::from_symbol("GPa")?;
        let kgm3 = UnitSpec::from_symbol("kg/m3")?;

        let mut evidence = BTreeMap::new();
        let _ = evidence.insert(
            "ev_en10025".to_owned(),
            EvidenceRecord {
                source_id: "cen_en10025_2".to_owned(),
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

        let s355 = CatalogRecord {
            id: QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?,
            revision: RecordRevision::new(record_rev)?,
            grade: "S355J2".to_owned(),
            category: MaterialCategory::Metal,
            form: ProductForm::Plate,
            lifecycle,
            labels: LocalizedText {
                default: "Structural Steel S355J2".to_owned(),
                translations: BTreeMap::new(),
            },
            synonyms: LocalizedTerms::default(),
            standards: vec![StandardRef {
                organization: "CEN".to_owned(),
                code: "EN 10025-2".to_owned(),
                edition: Some("2019".to_owned()),
                clause: Some("Table 7".to_owned()),
                role: StandardRole::Normative,
            }],
            relationships: Vec::new(),
            observations: vec![
                PropertyObservation {
                    property: QuantityKind::YieldStrength,
                    basis: ValueBasis::MinimumGuaranteed,
                    value: PropertyValue::Scalar(UnitValue::from_unit(yield_mpa, &mpa, Some(3))?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        thickness_m: Some(Interval::half_open_left(0.0, 0.016)?),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_en10025".to_owned(),
                    jurisdiction: None,
                },
                PropertyObservation {
                    property: QuantityKind::ElasticModulus,
                    basis: ValueBasis::MinimumGuaranteed,
                    value: PropertyValue::Scalar(UnitValue::from_unit(210.0, &gpa, Some(3))?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_en10025".to_owned(),
                    jurisdiction: None,
                },
                PropertyObservation {
                    property: QuantityKind::Density,
                    basis: ValueBasis::MinimumGuaranteed,
                    value: PropertyValue::Scalar(UnitValue::from_unit(7_850.0, &kgm3, Some(3))?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_en10025".to_owned(),
                    jurisdiction: None,
                },
            ],
            extensions: BTreeMap::new(),
        };

        Ok(CatalogPack {
            manifest: PackManifest {
                pack_id: "org.mlrust.steels".to_owned(),
                schema_version: CURRENT_SCHEMA_VERSION,
                version,
                publisher: "ML-Rust".to_owned(),
                namespaces: vec!["org.mlrust.steels".to_owned()],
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
            records: vec![s355],
        })
    }

    fn make_override(
        parent_id: QualifiedId,
        parent_revision: Option<RecordRevision>,
    ) -> Result<MaterialOverride, Box<dyn std::error::Error>> {
        let mpa = UnitSpec::from_symbol("MPa")?;
        let mut evidence = BTreeMap::new();
        let _ = evidence.insert(
            "ev_mill".to_owned(),
            EvidenceRecord {
                source_id: "mill_cert_2026_001".to_owned(),
                standard: None,
                basis: ValueBasis::Measured,
                redistribution: RedistributionStatus::Proprietary,
                sample_count: Some(5),
                test_method: Some("ISO 6892-1".to_owned()),
                citation: None,
                notes: None,
            },
        );
        Ok(MaterialOverride {
            id: QualifiedId::new("com.acme.project:s355j2_mill_cert")?,
            revision: RecordRevision::new("1")?,
            parent_id,
            parent_revision,
            reason: "Project mill certificate measured higher yield".to_owned(),
            author: "A. Engineer".to_owned(),
            observations: vec![PropertyObservation {
                property: QuantityKind::YieldStrength,
                basis: ValueBasis::Measured,
                value: PropertyValue::Scalar(UnitValue::from_unit(392.0, &mpa, Some(3))?),
                applicability: Applicability {
                    form: Some(ProductForm::Plate),
                    thickness_m: Some(Interval::half_open_left(0.0, 0.016)?),
                    ..Applicability::default()
                },
                evidence_id: "ev_mill".to_owned(),
                jurisdiction: None,
            }],
            evidence,
        })
    }

    #[test]
    fn offline_resolution_and_survival_across_newer_pack_release()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut cat_v1 = MaterialCatalog::new();
        cat_v1.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?)?;

        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };

        let mut snapshot = ProjectSnapshot::from_catalog(&cat_v1)?;
        let saved_yield = snapshot.resolve_and_record(
            &cat_v1,
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        )?;
        let saved_e = snapshot.resolve_and_record(
            &cat_v1,
            &id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;
        snapshot.validate()?;
        snapshot.verify_pinned_packs(&cat_v1)?;

        // Offline resolution from complete snapshot succeeds with catalog = None.
        let offline_yield = snapshot.resolve_from_snapshot(
            None,
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        )?;
        assert_eq!(offline_yield, saved_yield);
        let offline_e = snapshot.resolve_from_snapshot(
            None,
            &id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;
        assert_eq!(offline_e, saved_e);

        // Missing property not saved in snapshot returns MissingPinnedPack offline.
        assert!(matches!(
            snapshot.resolve_from_snapshot(
                None,
                &id,
                None,
                &QuantityKind::Density,
                &ctx,
                None,
                None
            ),
            Err(CatalogError::MissingPinnedPack { .. })
        ));

        // Newer pack release (1.1.0, YieldStrength changed 355 -> 360 MPa) still resolves
        // cached snapshot values identically, while uncached properties fail pin check.
        let mut cat_v2 = MaterialCatalog::new();
        cat_v2.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 1, 0, None)?,
            "2019.1",
            360.0,
            LifecycleState::SolverReady,
        )?)?;

        let survived = snapshot.resolve_from_snapshot(
            Some(&cat_v2),
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        )?;
        match survived.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 355.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        assert!(matches!(
            snapshot.resolve_from_snapshot(
                Some(&cat_v2),
                &id,
                None,
                &QuantityKind::Density,
                &ctx,
                None,
                None
            ),
            Err(CatalogError::MissingPinnedPack { .. })
        ));
        Ok(())
    }

    #[test]
    fn missing_pinned_pack_and_digest_mismatch() -> Result<(), Box<dyn std::error::Error>> {
        let mut cat_v1 = MaterialCatalog::new();
        cat_v1.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?)?;
        let snapshot = ProjectSnapshot::from_catalog(&cat_v1)?;

        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };

        // Empty catalog -> MissingPinnedPack.
        let empty_cat = MaterialCatalog::new();
        assert!(matches!(
            snapshot.verify_pinned_packs(&empty_cat),
            Err(CatalogError::MissingPinnedPack { .. })
        ));
        assert!(matches!(
            snapshot.resolve_from_snapshot(
                Some(&empty_cat),
                &id,
                None,
                &QuantityKind::YieldStrength,
                &ctx,
                None,
                None
            ),
            Err(CatalogError::MissingPinnedPack { .. })
        ));

        // Same version 1.0.0 with altered contents -> DigestMismatch.
        let mut cat_tampered = MaterialCatalog::new();
        cat_tampered.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            358.0,
            LifecycleState::SolverReady,
        )?)?;
        assert!(matches!(
            snapshot.verify_pinned_packs(&cat_tampered),
            Err(CatalogError::DigestMismatch { .. })
        ));
        assert!(matches!(
            snapshot.resolve_from_snapshot(
                Some(&cat_tampered),
                &id,
                None,
                &QuantityKind::YieldStrength,
                &ctx,
                None,
                None
            ),
            Err(CatalogError::DigestMismatch { .. })
        ));
        Ok(())
    }

    #[test]
    fn override_precedence_parent_fallback_and_validation() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut cat = MaterialCatalog::new();
        cat.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?)?;
        let parent_id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let parent_rev = RecordRevision::new("2019.1")?;

        let mut snapshot = ProjectSnapshot::from_catalog(&cat)?;
        let ov = make_override(parent_id.clone(), Some(parent_rev.clone()))?;
        let ov_id = ov.id.clone();

        // Reject override whose id == parent_id.
        let mut bad_ov = ov.clone();
        bad_ov.id = parent_id.clone();
        assert!(matches!(
            snapshot.add_override(bad_ov),
            Err(CatalogError::PackValidation { .. })
        ));

        snapshot.add_override(ov)?;
        snapshot.validate()?;

        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };

        // YieldStrength is defined on override -> 392 MPa with override record_id.
        let ov_yield = snapshot.resolve_from_snapshot(
            Some(&cat),
            &ov_id,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        )?;
        assert_eq!(ov_yield.record_id, ov_id);
        assert_eq!(ov_yield.pack_id, OVERRIDE_PACK_ID);
        match ov_yield.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 392.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // ElasticModulus is omitted from override -> falls back to parent (210 GPa).
        let fallback_e = snapshot.resolve_from_snapshot(
            Some(&cat),
            &ov_id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;
        assert_eq!(fallback_e.record_id, parent_id);
        match fallback_e.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 210.0e9).abs() < 1.0),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // Offline fallback also works when parent's property was recorded in snapshot entries.
        let _ = snapshot.resolve_and_record(
            &cat,
            &parent_id,
            Some(&parent_rev),
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;
        let offline_fallback = snapshot.resolve_from_snapshot(
            None,
            &ov_id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;
        assert_eq!(offline_fallback.record_id, parent_id);
        Ok(())
    }

    #[test]
    fn diff_detects_value_version_digest_and_override_parent_status()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut cat_v1 = MaterialCatalog::new();
        cat_v1.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?)?;
        let parent_id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };

        let mut snapshot = ProjectSnapshot::from_catalog(&cat_v1)?;
        let _ = snapshot.resolve_and_record(
            &cat_v1,
            &parent_id,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        )?;
        let _ = snapshot.resolve_and_record(
            &cat_v1,
            &parent_id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;
        snapshot.add_override(make_override(
            parent_id.clone(),
            Some(RecordRevision::new("2019.1")?),
        )?)?;

        let clean_diff = snapshot.diff(&cat_v1);
        assert!(clean_diff.is_clean());
        assert!(!clean_diff.has_changes());

        // Newer pack (v2.0.0) bumps record revision to 2025.1, changes YieldStrength (355 -> 365 MPa),
        // keeps ElasticModulus unchanged at 210 GPa, and marks parent Deprecated.
        let mut cat_v2 = MaterialCatalog::new();
        cat_v2.load_pack(make_steel_pack(
            PackReleaseVersion::new(2, 0, 0, None)?,
            "2025.1",
            365.0,
            LifecycleState::Deprecated {
                superseded_by: None,
                reason: "Replaced by 2025 edition".to_owned(),
            },
        )?)?;

        let diff = snapshot.diff(&cat_v2);
        assert!(diff.has_changes());
        assert_eq!(diff.pack_diffs.len(), 1);
        assert_eq!(diff.pack_diffs[0].kind, PackDiffKind::Updated);
        assert_ne!(
            diff.pack_diffs[0].snapshot_version,
            diff.pack_diffs[0].catalog_version
        );
        assert_ne!(
            diff.pack_diffs[0].snapshot_digest,
            diff.pack_diffs[0].catalog_digest
        );

        assert_eq!(diff.property_diffs.len(), 2);
        assert_eq!(diff.property_diffs[0].kind, PropertyDiffKind::ValueChanged);
        assert_eq!(
            diff.property_diffs[1].kind,
            PropertyDiffKind::RevisionChanged
        );

        assert_eq!(diff.override_impacts.len(), 1);
        assert_eq!(
            diff.override_impacts[0].parent_status,
            OverrideParentStatus::RevisionMissing
        );

        // When override has parent_revision = None and catalog has Deprecated parent -> Deprecated.
        let mut snap_unpinned_rev = ProjectSnapshot::from_catalog(&cat_v1)?;
        snap_unpinned_rev.add_override(make_override(parent_id, None)?)?;
        let dep_diff = snap_unpinned_rev.diff(&cat_v2);
        assert_eq!(
            dep_diff.override_impacts[0].parent_status,
            OverrideParentStatus::Deprecated
        );
        Ok(())
    }

    #[cfg(feature = "json")]
    #[test]
    fn json_round_trip_preserves_pins_entries_and_overrides()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut cat = MaterialCatalog::new();
        cat.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?)?;
        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };

        let mut snapshot = ProjectSnapshot::from_catalog(&cat)?;
        let _ = snapshot.resolve_and_record(
            &cat,
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        )?;
        snapshot.add_override(make_override(id.clone(), None)?)?;

        let json = snapshot.to_json_string_pretty()?;
        let decoded = ProjectSnapshot::from_json_str(&json)?;
        decoded.validate()?;
        assert_eq!(decoded, snapshot);

        let file_path = std::env::temp_dir().join(format!(
            "matlr_snapshot_roundtrip_{}.json",
            std::process::id()
        ));
        snapshot.save_json_file(&file_path)?;
        let from_file = ProjectSnapshot::load_json_file(&file_path);
        let _ = std::fs::remove_file(&file_path);
        let loaded = from_file?;
        loaded.validate()?;
        assert_eq!(loaded, snapshot);
        Ok(())
    }

    #[test]
    fn pinned_pack_rejects_malformed_digest() -> Result<(), Box<dyn std::error::Error>> {
        let bad_prefix = PinnedPack {
            pack_id: "org.mlrust.steels".to_owned(),
            version: PackReleaseVersion::new(1, 0, 0, None)?,
            digest: "md5:0123456789abcdef".to_owned(),
        };
        assert!(matches!(
            bad_prefix.validate(),
            Err(CatalogError::PackValidation { .. })
        ));

        let bad_hex = PinnedPack {
            pack_id: "org.mlrust.steels".to_owned(),
            version: PackReleaseVersion::new(1, 0, 0, None)?,
            digest: format!("sha256:{}", "A".repeat(64)),
        };
        assert!(matches!(
            bad_hex.validate(),
            Err(CatalogError::PackValidation { .. })
        ));
        Ok(())
    }

    #[cfg(feature = "json")]
    #[test]
    fn from_json_str_rejects_malformed_digest_nan_and_invalid_entries()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut cat = MaterialCatalog::new();
        cat.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?)?;
        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };

        let mut base = ProjectSnapshot::from_catalog(&cat)?;
        let _ = base.resolve_and_record(
            &cat,
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        )?;

        // 1. Malformed digest in pinned_packs.
        let mut bad_digest_snap = base.clone();
        if let Some(pin) = bad_digest_snap.pinned_packs.get_mut("org.mlrust.steels") {
            pin.digest = "sha256:not_hex".to_owned();
        }
        let bad_digest_json = bad_digest_snap.to_json_string()?;
        assert!(matches!(
            ProjectSnapshot::from_json_str(&bad_digest_json),
            Err(CatalogError::PackValidation { .. })
        ));

        // 2. NaN literal in JSON.
        let valid_json = base.to_json_string()?;
        let nan_json = valid_json.replacen("0.012", "NaN", 1);
        assert!(matches!(
            ProjectSnapshot::from_json_str(&nan_json),
            Err(CatalogError::PackValidation { .. })
        ));

        // 3. Invalid entry (negative QueryContext thickness, tampered si_value, or empty pack_id).
        let mut bad_ctx_snap = base.clone();
        bad_ctx_snap.entries[0].context.thickness_m = Some(-0.01);
        let bad_ctx_json = bad_ctx_snap.to_json_string()?;
        assert!(matches!(
            ProjectSnapshot::from_json_str(&bad_ctx_json),
            Err(CatalogError::UnsupportedCondition { .. })
        ));

        let mut bad_si_snap = base.clone();
        if let PropertyValue::Scalar(ref mut uv) = bad_si_snap.entries[0].resolved.value {
            uv.si_value = 1.0;
        }
        let bad_si_json = bad_si_snap.to_json_string()?;
        assert!(matches!(
            ProjectSnapshot::from_json_str(&bad_si_json),
            Err(CatalogError::InvalidUnit { .. })
        ));

        let mut empty_pack_snap = base;
        empty_pack_snap.entries[0].resolved.pack_id = "   ".to_owned();
        let empty_pack_json = empty_pack_snap.to_json_string()?;
        assert!(matches!(
            ProjectSnapshot::from_json_str(&empty_pack_json),
            Err(CatalogError::MissingData { .. })
        ));
        Ok(())
    }

    #[test]
    fn override_cycle_detected_in_validate_and_resolve_with_traversal_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut base_ov = make_override(
            QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?,
            None,
        )?;
        base_ov.observations.clear();

        let id_x = QualifiedId::new("com.acme.project:x_entry")?;
        let id_z = QualifiedId::new("com.acme.project:z_node")?;
        let id_a = QualifiedId::new("com.acme.project:a_node")?;
        let rev1 = RecordRevision::new("1")?;

        let mut ov_x = base_ov.clone();
        ov_x.id = id_x.clone();
        ov_x.revision = rev1.clone();
        ov_x.parent_id = id_z.clone();
        ov_x.parent_revision = Some(rev1.clone());

        let mut ov_z = base_ov.clone();
        ov_z.id = id_z.clone();
        ov_z.revision = rev1.clone();
        ov_z.parent_id = id_a.clone();
        ov_z.parent_revision = Some(rev1.clone());

        let mut ov_a = base_ov;
        ov_a.id = id_a.clone();
        ov_a.revision = rev1.clone();
        ov_a.parent_id = id_z.clone();
        ov_a.parent_revision = Some(rev1);

        let mut snapshot = ProjectSnapshot::new();
        snapshot.add_override(ov_x)?;
        snapshot.add_override(ov_z)?;
        snapshot.add_override(ov_a)?;

        // validate() catches the cycle starting from sorted first node (a -> z -> a).
        let val_err = snapshot.validate();
        match val_err {
            Err(CatalogError::DependencyCycle { cycle }) => {
                assert_eq!(
                    cycle,
                    vec![
                        "com.acme.project:a_node@1".to_owned(),
                        "com.acme.project:z_node@1".to_owned(),
                        "com.acme.project:a_node@1".to_owned(),
                    ]
                );
            }
            other => return Err(format!("expected DependencyCycle, got {other:?}").into()),
        }

        // resolve_from_snapshot from x_entry traverses x -> z -> a -> z and reports z -> a -> z.
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };
        let res_err = snapshot.resolve_from_snapshot(
            None,
            &id_x,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        );
        match res_err {
            Err(CatalogError::DependencyCycle { cycle }) => {
                assert_eq!(
                    cycle,
                    vec![
                        "com.acme.project:z_node@1".to_owned(),
                        "com.acme.project:a_node@1".to_owned(),
                        "com.acme.project:z_node@1".to_owned(),
                    ]
                );
            }
            other => return Err(format!("expected DependencyCycle, got {other:?}").into()),
        }
        Ok(())
    }

    #[test]
    fn diff_flags_record_deprecated_without_value_changes() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut cat_v1 = MaterialCatalog::new();
        cat_v1.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?)?;
        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };

        let mut snapshot = ProjectSnapshot::from_catalog(&cat_v1)?;
        let _ = snapshot.resolve_and_record(
            &cat_v1,
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        )?;
        let _ = snapshot.resolve_and_record(
            &cat_v1,
            &id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;

        let mut cat_deprecated = MaterialCatalog::new();
        cat_deprecated.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::Deprecated {
                superseded_by: Some(QualifiedId::new("org.mlrust.steels:s420m_plate")?),
                reason: "Withdrawn without numerical revision".to_owned(),
            },
        )?)?;

        let diff = snapshot.diff(&cat_deprecated);
        assert!(diff.has_changes());
        assert!(!diff.is_clean());
        assert_eq!(diff.property_diffs.len(), 2);
        for prop_diff in &diff.property_diffs {
            assert_eq!(
                prop_diff.kind,
                PropertyDiffKind::RecordDeprecated {
                    reason: "Withdrawn without numerical revision".to_owned(),
                }
            );
            assert!(
                prop_diff
                    .detail
                    .as_deref()
                    .is_some_and(|d| d.contains("org.mlrust.steels:s420m_plate"))
            );
        }
        Ok(())
    }

    #[test]
    fn offline_resolve_from_snapshot_applicability_and_basis_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut cat = MaterialCatalog::new();
        cat.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?)?;
        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;

        let rich_ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            temperature_k: Some(293.15),
            direction: Some("L".to_owned()),
            ..QueryContext::default()
        };

        let mut snapshot = ProjectSnapshot::from_catalog(&cat)?;
        let saved_e = snapshot.resolve_and_record(
            &cat,
            &id,
            None,
            &QuantityKind::ElasticModulus,
            &rich_ctx,
            Some(ValueBasis::MinimumGuaranteed),
            None,
        )?;

        // Sparse query omitting unrelated thickness/temperature/direction and passing preferred_basis: None.
        let sparse_ctx = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };
        let offline_e = snapshot.resolve_from_snapshot(
            None,
            &id,
            None,
            &QuantityKind::ElasticModulus,
            &sparse_ctx,
            None,
            None,
        )?;
        assert_eq!(offline_e, saved_e);

        // Passing a different preferred_basis must not silently return MinimumGuaranteed.
        assert!(matches!(
            snapshot.resolve_from_snapshot(
                None,
                &id,
                None,
                &QuantityKind::ElasticModulus,
                &sparse_ctx,
                Some(ValueBasis::ABasis),
                None,
            ),
            Err(CatalogError::MissingPinnedPack { .. })
        ));

        // Incompatible jurisdiction misses offline.
        assert!(matches!(
            snapshot.resolve_from_snapshot(
                None,
                &id,
                None,
                &QuantityKind::ElasticModulus,
                &sparse_ctx,
                None,
                Some("US"),
            ),
            Err(CatalogError::MissingPinnedPack { .. })
        ));

        // Ambiguous bases across saved entries reject with AmbiguousMatch when preferred_basis is None.
        let mut alt_basis = saved_e.clone();
        alt_basis.basis = ValueBasis::Measured;
        snapshot.record_resolution(
            rich_ctx,
            Some(ValueBasis::Measured),
            None,
            alt_basis.clone(),
        )?;
        assert!(matches!(
            snapshot.resolve_from_snapshot(
                None,
                &id,
                None,
                &QuantityKind::ElasticModulus,
                &sparse_ctx,
                None,
                None,
            ),
            Err(CatalogError::AmbiguousMatch { count: 2, .. })
        ));
        let by_basis = snapshot.resolve_from_snapshot(
            None,
            &id,
            None,
            &QuantityKind::ElasticModulus,
            &sparse_ctx,
            Some(ValueBasis::Measured),
            None,
        )?;
        assert_eq!(by_basis, alt_basis);

        // Disagreeing saved values under the same basis reject with ConflictingSources.
        let mut conflict_entry = saved_e;
        let gpa = UnitSpec::from_symbol("GPa")?;
        conflict_entry.value = PropertyValue::Scalar(UnitValue::from_unit(205.0, &gpa, Some(3))?);
        let alt_ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.015),
            ..QueryContext::default()
        };
        snapshot.record_resolution(
            alt_ctx,
            Some(ValueBasis::MinimumGuaranteed),
            None,
            conflict_entry,
        )?;
        assert!(matches!(
            snapshot.resolve_from_snapshot(
                None,
                &id,
                None,
                &QuantityKind::ElasticModulus,
                &sparse_ctx,
                Some(ValueBasis::MinimumGuaranteed),
                None,
            ),
            Err(CatalogError::ConflictingSources { .. })
        ));
        Ok(())
    }

    #[test]
    fn partial_override_falls_back_on_unsupported_condition_in_resolve_and_diff()
    -> Result<(), Box<dyn std::error::Error>> {
        let mpa = UnitSpec::from_symbol("MPa")?;
        let mut pack = make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?;
        // Parent also covers (0.016, 0.040] m at 345 MPa.
        pack.records[0].observations.push(PropertyObservation {
            property: QuantityKind::YieldStrength,
            basis: ValueBasis::MinimumGuaranteed,
            value: PropertyValue::Scalar(UnitValue::from_unit(345.0, &mpa, Some(3))?),
            applicability: Applicability {
                form: Some(ProductForm::Plate),
                thickness_m: Some(Interval::half_open_left(0.016, 0.040)?),
                ..Applicability::default()
            },
            evidence_id: "ev_en10025".to_owned(),
            jurisdiction: None,
        });

        let mut cat = MaterialCatalog::new();
        cat.load_pack(pack)?;

        let parent_id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let parent_rev = RecordRevision::new("2019.1")?;
        let ov = make_override(parent_id.clone(), Some(parent_rev))?;
        let ov_id = ov.id.clone();

        let mut snapshot = ProjectSnapshot::from_catalog(&cat)?;
        snapshot.add_override(ov.clone())?;

        // Inside override band (12 mm): resolves override value (392 MPa).
        let ctx_12 = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };
        let res_12 = snapshot.resolve_from_snapshot(
            Some(&cat),
            &ov_id,
            None,
            &QuantityKind::YieldStrength,
            &ctx_12,
            None,
            None,
        )?;
        assert_eq!(res_12.record_id, ov_id);
        match res_12.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 392.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // Outside override band (25 mm): override yields UnsupportedCondition -> falls back to parent (345 MPa).
        let ctx_25 = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.025),
            ..QueryContext::default()
        };
        let res_25 = snapshot.resolve_from_snapshot(
            Some(&cat),
            &ov_id,
            None,
            &QuantityKind::YieldStrength,
            &ctx_25,
            None,
            None,
        )?;
        assert_eq!(res_25.record_id, parent_id);
        match res_25.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 345.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // In diff(), an entry recorded against the override at 25 mm also falls back to parent on
        // UnsupportedCondition instead of failing with ResolutionError.
        snapshot.record_resolution(
            ctx_25,
            None,
            None,
            ResolvedProperty {
                property: QuantityKind::YieldStrength,
                basis: ValueBasis::Measured,
                value: PropertyValue::Scalar(UnitValue::from_unit(340.0, &mpa, Some(3))?),
                applicability: Applicability {
                    form: Some(ProductForm::Plate),
                    thickness_m: Some(Interval::half_open_left(0.016, 0.040)?),
                    ..Applicability::default()
                },
                evidence: ov
                    .evidence
                    .get("ev_mill")
                    .ok_or("missing ev_mill evidence")?
                    .clone(),
                record_id: ov_id,
                record_revision: ov.revision,
                pack_id: OVERRIDE_PACK_ID.to_owned(),
            },
        )?;

        let diff = snapshot.diff(&cat);
        assert_eq!(diff.property_diffs.len(), 1);
        assert_eq!(diff.property_diffs[0].kind, PropertyDiffKind::ValueChanged);
        match &diff.property_diffs[0].catalog_value {
            Some(PropertyValue::Scalar(uv)) => assert!((uv.si_value - 345.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar catalog_value, got {other:?}").into()),
        }
        Ok(())
    }

    #[test]
    fn sorted_entries_and_overrides_binary_lookup_and_dedup()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut cat = MaterialCatalog::new();
        cat.load_pack(make_steel_pack(
            PackReleaseVersion::new(1, 0, 0, None)?,
            "2019.1",
            355.0,
            LifecycleState::SolverReady,
        )?)?;
        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };

        // Insert out of QuantityKind Ord order (Density > ElasticModulus > YieldStrength).
        let mut snapshot = ProjectSnapshot::from_catalog(&cat)?;
        let _ = snapshot.resolve_and_record(
            &cat,
            &id,
            None,
            &QuantityKind::Density,
            &ctx,
            None,
            None,
        )?;
        let _ = snapshot.resolve_and_record(
            &cat,
            &id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;
        let _ = snapshot.resolve_and_record(
            &cat,
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx,
            None,
            None,
        )?;
        // Recording same key replaces rather than duplicating.
        let _ = snapshot.resolve_and_record(
            &cat,
            &id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx,
            None,
            None,
        )?;

        assert_eq!(snapshot.entries.len(), 3);
        assert_eq!(
            snapshot.entries[0].resolved.property,
            QuantityKind::YieldStrength
        );
        assert_eq!(
            snapshot.entries[1].resolved.property,
            QuantityKind::ElasticModulus
        );
        assert_eq!(snapshot.entries[2].resolved.property, QuantityKind::Density);

        // Insert overrides out of (id, revision) order.
        let mut ov_b = make_override(id.clone(), None)?;
        ov_b.id = QualifiedId::new("com.acme.project:b_ov")?;
        let mut ov_a2 = make_override(id.clone(), None)?;
        ov_a2.id = QualifiedId::new("com.acme.project:a_ov")?;
        ov_a2.revision = RecordRevision::new("2")?;
        let mut ov_a1 = make_override(id, None)?;
        ov_a1.id = QualifiedId::new("com.acme.project:a_ov")?;
        ov_a1.revision = RecordRevision::new("1")?;

        snapshot.add_override(ov_b)?;
        snapshot.add_override(ov_a2)?;
        snapshot.add_override(ov_a1)?;
        assert_eq!(snapshot.overrides.len(), 3);
        assert_eq!(snapshot.overrides[0].id.slug(), "a_ov");
        assert_eq!(snapshot.overrides[0].revision.as_str(), "1");
        assert_eq!(snapshot.overrides[1].id.slug(), "a_ov");
        assert_eq!(snapshot.overrides[1].revision.as_str(), "2");
        assert_eq!(snapshot.overrides[2].id.slug(), "b_ov");
        Ok(())
    }
}
