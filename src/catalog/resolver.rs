//! Deterministic `BTreeMap`-backed catalog loader, topological dependency resolver, search, and property resolution.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::catalog::applicability::{Applicability, ApplicabilityMatch, QueryContext};
use crate::catalog::error::{CatalogError, CatalogResult};
use crate::catalog::evidence::{EvidenceRecord, PropertyValue, ValueBasis};
use crate::catalog::identity::{
    DesignationRelationship, LifecycleState, PackReleaseVersion, ProductForm, QualifiedId,
    RecordRevision,
};
use crate::catalog::localization::{collect_search_terms, resolve_localized};
use crate::catalog::pack::{
    CatalogPack, CatalogRecord, JurisdictionProfile, PackDependency, PropertyObservation,
    namespace_covers,
};
use crate::catalog::quantity::QuantityKind;
use crate::solid::MaterialCategory;

/// Filter and localization parameters for [`MaterialCatalog::search`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CatalogSearchQuery {
    /// Free-text query matched across grade, ID, localized labels/synonyms, and standards.
    pub text: Option<String>,
    /// Requested BCP 47 locale tag for resolving `SearchHit::display_name`.
    pub locale: Option<String>,
    /// Optional filter on material category.
    pub category: Option<MaterialCategory>,
    /// Optional filter on product form.
    pub form: Option<ProductForm>,
    /// Optional filter on pack publisher or standard organization.
    pub publisher: Option<String>,
    /// Optional filter on standard designation code (e.g. `EN 10025-2`).
    pub standard_designation: Option<String>,
    /// Optional filter on standard edition string (e.g. `2019`).
    pub edition: Option<String>,
    /// Optional filter on reverse-DNS namespace prefix.
    pub namespace: Option<String>,
    /// Whether `LifecycleState::Deprecated` records are included in search results.
    pub include_deprecated: bool,
    /// Optional operating/geometric context filter evaluated against record observations.
    pub context: Option<QueryContext>,
}

/// Deterministic search hit returned by [`MaterialCatalog::search`].
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit<'a> {
    /// Matched material record.
    pub record: &'a CatalogRecord,
    /// Display name resolved with BCP 47 fallback for the queried locale.
    pub display_name: &'a str,
    /// Pack identifier owning this record.
    pub pack_id: &'a str,
}

/// Resolved property observation along with provenance, applicability, and record identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedProperty {
    /// Quantity kind resolved.
    pub property: QuantityKind,
    /// Statistical or normative basis of the resolved observation.
    pub basis: ValueBasis,
    /// Resolved property value (`Scalar`, `Range`, `OrderedArray`, or `Unknown`).
    pub value: PropertyValue,
    /// Applicability specification of the resolved observation.
    pub applicability: Applicability,
    /// Supporting evidence record from the owning pack.
    pub evidence: EvidenceRecord,
    /// Canonical identifier of the resolved record.
    pub record_id: QualifiedId,
    /// Revision of the resolved record.
    pub record_revision: RecordRevision,
    /// Pack identifier owning the resolved record.
    pub pack_id: String,
}

#[derive(Debug, Clone, PartialEq)]
struct PrecomputedStandard {
    code: String,
    organization: String,
    edition: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct PrecomputedSearchIndex {
    id: String,
    slug: String,
    grade: String,
    publisher: String,
    standards: Vec<PrecomputedStandard>,
    terms: Vec<String>,
}

impl PrecomputedSearchIndex {
    fn from_pack_record(pack: &CatalogPack, record: &CatalogRecord) -> Self {
        let id = normalize_search_text(record.id.as_str());
        let slug = normalize_search_text(record.id.slug());
        let grade = normalize_search_text(&record.grade);
        let publisher = normalize_search_text(&pack.manifest.publisher);
        let standards = record
            .standards
            .iter()
            .map(|s| PrecomputedStandard {
                code: normalize_search_text(&s.code),
                organization: normalize_search_text(&s.organization),
                edition: s.edition.as_deref().map(normalize_search_text),
            })
            .collect();
        let terms: BTreeSet<String> = collect_search_terms(&record.labels, &record.synonyms)
            .into_iter()
            .map(|term| normalize_search_text(&term))
            .filter(|term| !term.is_empty())
            .collect();
        Self {
            id,
            slug,
            grade,
            publisher,
            standards,
            terms: terms.into_iter().collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct IndexedRecord {
    pack_id: String,
    record_idx: usize,
    search: PrecomputedSearchIndex,
}

/// Deterministic, `BTreeMap`-backed multi-pack material catalog with atomic loading and resolution.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MaterialCatalog {
    packs: BTreeMap<String, CatalogPack>,
    pack_digests: BTreeMap<String, String>,
    namespace_owners: BTreeMap<String, String>,
    records_index: BTreeMap<QualifiedId, BTreeMap<RecordRevision, IndexedRecord>>,
    jurisdictions: BTreeMap<String, JurisdictionProfile>,
}

impl MaterialCatalog {
    /// Creates an empty `MaterialCatalog`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Atomically validates and loads a single [`CatalogPack`].
    ///
    /// If validation, dependency checks, namespace ownership, or uniqueness checks fail,
    /// `self` remains completely unchanged.
    pub fn load_pack(&mut self, pack: CatalogPack) -> CatalogResult<()> {
        self.load_packs(std::iter::once(pack))
    }

    /// Atomically validates, topologically sorts by `(pack_id, version)`, and loads a batch of packs.
    ///
    /// Load order is invariant across input permutations. On any error (`DependencyCycle`,
    /// `MissingDependency`, `DigestMismatch`, `NamespaceConflict`, `DuplicateRecord`, etc.),
    /// `self` remains completely unchanged.
    pub fn load_packs(
        &mut self,
        packs: impl IntoIterator<Item = CatalogPack>,
    ) -> CatalogResult<()> {
        let incoming_vec: Vec<CatalogPack> = packs.into_iter().collect();
        if incoming_vec.is_empty() {
            return Ok(());
        }

        let mut incoming: BTreeMap<String, (CatalogPack, String)> = BTreeMap::new();
        for pack in incoming_vec {
            let pid = pack.manifest.pack_id.clone();
            if self.packs.contains_key(&pid) {
                return Err(CatalogError::PackValidation {
                    pack: pid,
                    reason: "pack_id is already loaded in catalog".to_owned(),
                });
            }
            if incoming.contains_key(&pid) {
                return Err(CatalogError::PackValidation {
                    pack: pid,
                    reason: "duplicate pack_id in load batch".to_owned(),
                });
            }
            let digest = pack.validate_and_digest()?;
            let _ = incoming.insert(pid, (pack, digest));
        }

        let topo_order = topological_sort_incoming(&self.packs, &incoming)?;

        for pid in &topo_order {
            let Some((pack, _)) = incoming.get(pid) else {
                continue;
            };
            for dep in &pack.manifest.dependencies {
                let (target_ver, target_digest) = if let Some(loaded) = self.packs.get(&dep.pack_id)
                {
                    let Some(dig) = self.pack_digests.get(&dep.pack_id) else {
                        return Err(CatalogError::MissingData {
                            item: format!("digest for loaded pack `{}`", dep.pack_id),
                        });
                    };
                    (&loaded.manifest.version, dig.as_str())
                } else if let Some((staged_pack, staged_dig)) = incoming.get(&dep.pack_id) {
                    (&staged_pack.manifest.version, staged_dig.as_str())
                } else {
                    return Err(CatalogError::MissingDependency {
                        pack: pid.clone(),
                        dependency: dep.pack_id.clone(),
                    });
                };

                verify_dependency(pid, dep, target_ver, target_digest)?;
            }
        }

        let mut staged_namespaces: BTreeMap<String, String> = BTreeMap::new();
        let mut staged_records: BTreeMap<(QualifiedId, RecordRevision), IndexedRecord> =
            BTreeMap::new();
        let mut staged_jurisdictions: BTreeMap<String, JurisdictionProfile> = BTreeMap::new();

        for pid in &topo_order {
            let Some((pack, _)) = incoming.get(pid) else {
                continue;
            };

            for ns in &pack.manifest.namespaces {
                if let Some((existing_ns, owner_pack)) =
                    find_overlapping_namespace(&self.namespace_owners, ns)
                {
                    return Err(CatalogError::NamespaceConflict {
                        namespace: ns.clone(),
                        reason: format!(
                            "conflicts with `{existing_ns}` owned by pack `{owner_pack}`"
                        ),
                    });
                }
                if let Some((existing_ns, owner_pack)) =
                    find_overlapping_namespace(&staged_namespaces, ns)
                {
                    return Err(CatalogError::NamespaceConflict {
                        namespace: ns.clone(),
                        reason: format!(
                            "conflicts with `{existing_ns}` owned by pack `{owner_pack}`"
                        ),
                    });
                }
                let _ = staged_namespaces.insert(ns.clone(), pid.clone());
            }

            for (idx, record) in pack.records.iter().enumerate() {
                if self
                    .records_index
                    .get(&record.id)
                    .is_some_and(|revs| revs.contains_key(&record.revision))
                {
                    return Err(CatalogError::DuplicateRecord {
                        id: format!("{}@{}", record.id, record.revision),
                    });
                }
                let key = (record.id.clone(), record.revision.clone());
                if staged_records.contains_key(&key) {
                    return Err(CatalogError::DuplicateRecord {
                        id: format!("{}@{}", record.id, record.revision),
                    });
                }
                let _ = staged_records.insert(
                    key,
                    IndexedRecord {
                        pack_id: pid.clone(),
                        record_idx: idx,
                        search: PrecomputedSearchIndex::from_pack_record(pack, record),
                    },
                );
            }

            for (code, profile) in &pack.jurisdictions {
                if self.jurisdictions.contains_key(code) || staged_jurisdictions.contains_key(code)
                {
                    return Err(CatalogError::PackValidation {
                        pack: pid.clone(),
                        reason: format!("duplicate jurisdiction profile `{code}`"),
                    });
                }
                let _ = staged_jurisdictions.insert(code.clone(), profile.clone());
            }
        }

        // All validation passed; commit atomically without fallible operations.
        for (ns, owner) in staged_namespaces {
            let _ = self.namespace_owners.insert(ns, owner);
        }
        for (code, profile) in staged_jurisdictions {
            let _ = self.jurisdictions.insert(code, profile);
        }
        for ((id, rev), loc) in staged_records {
            let _ = self.records_index.entry(id).or_default().insert(rev, loc);
        }
        for (pid, (pack, digest)) in incoming {
            let _ = self.packs.insert(pid.clone(), pack);
            let _ = self.pack_digests.insert(pid, digest);
        }

        Ok(())
    }

    /// Looks up a record by exact `(QualifiedId, RecordRevision)`.
    pub fn get_exact(&self, id: &QualifiedId, revision: &RecordRevision) -> Option<&CatalogRecord> {
        let entry = self.records_index.get(id)?.get(revision)?;
        self.packs
            .get(&entry.pack_id)?
            .records
            .get(entry.record_idx)
    }

    /// Looks up the sole revision of a record by `QualifiedId`.
    ///
    /// Returns `MissingData` when no revision exists and `AmbiguousMatch` when multiple revisions exist.
    pub fn get_unique(&self, id: &QualifiedId) -> CatalogResult<&CatalogRecord> {
        self.locate_record_with_pack(id, None)
            .map(|(_, _, record)| record)
    }

    /// Searches catalog records using normalized text and structured filters.
    ///
    /// Results are ordered deterministically by `(match_tier, id, revision)`.
    pub fn search(&self, query: &CatalogSearchQuery) -> Vec<SearchHit<'_>> {
        if let Some(ref ctx) = query.context
            && ctx.validate().is_err()
        {
            return Vec::new();
        }

        let needle = query
            .text
            .as_deref()
            .map(normalize_search_text)
            .filter(|s| !s.is_empty());
        let std_query = NormalizedStandardQuery::from_query(query);

        let mut scored: Vec<(u8, SearchHit<'_>)> = Vec::new();

        for revisions in self.records_index.values() {
            for entry in revisions.values() {
                let Some(pack) = self.packs.get(&entry.pack_id) else {
                    continue;
                };
                let Some(record) = pack.records.get(entry.record_idx) else {
                    continue;
                };

                if !query.include_deprecated
                    && matches!(record.lifecycle, LifecycleState::Deprecated { .. })
                {
                    continue;
                }
                if let Some(cat) = query.category
                    && record.category != cat
                {
                    continue;
                }
                if let Some(ref form) = query.form
                    && &record.form != form
                {
                    continue;
                }
                if let Some(ref ns) = query.namespace {
                    let ns_trimmed = ns.trim();
                    if !ns_trimmed.is_empty()
                        && !namespace_covers(ns_trimmed, record.id.namespace())
                    {
                        continue;
                    }
                }
                if !matches_standard_and_publisher(&entry.search, &std_query) {
                    continue;
                }
                if let Some(ref ctx) = query.context
                    && !matches_search_context(record, ctx)
                {
                    continue;
                }

                let tier = match needle.as_deref() {
                    Some(q) => {
                        let Some(t) = compute_match_tier(&entry.search, q) else {
                            continue;
                        };
                        t
                    }
                    None => 0,
                };

                let display_name = resolve_localized(
                    &record.labels,
                    query.locale.as_deref(),
                    &pack.manifest.default_locale,
                    &record.id,
                );

                scored.push((
                    tier,
                    SearchHit {
                        record,
                        display_name,
                        pack_id: entry.pack_id.as_str(),
                    },
                ));
            }
        }

        scored.sort_by(|(tier_a, hit_a), (tier_b, hit_b)| {
            tier_a
                .cmp(tier_b)
                .then_with(|| hit_a.record.id.cmp(&hit_b.record.id))
                .then_with(|| hit_a.record.revision.cmp(&hit_b.record.revision))
        });

        scored.into_iter().map(|(_, hit)| hit).collect()
    }

    /// Resolves a single property observation for `(id, revision)` under `ctx`, `preferred_basis`,
    /// and `jurisdiction`.
    ///
    /// Returns distinct errors for `MissingData`, `MissingContext`, `UnsupportedCondition`,
    /// `AmbiguousMatch`, and `ConflictingSources`.
    pub fn resolve_property(
        &self,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
        property: &QuantityKind,
        ctx: &QueryContext,
        preferred_basis: Option<ValueBasis>,
        jurisdiction: Option<&str>,
    ) -> CatalogResult<ResolvedProperty> {
        ctx.validate()?;
        let (pack_id, pack, record) = self.locate_record_with_pack(id, revision)?;
        resolve_observations(
            ObservationSource {
                record_id: &record.id,
                record_revision: &record.revision,
                pack_id,
                default_form: Some(&record.form),
                observations: &record.observations,
                evidence: &pack.evidence,
            },
            &self.jurisdictions,
            property,
            ctx,
            preferred_basis,
            jurisdiction,
        )
    }

    /// Returns a reference to all loaded packs keyed by `pack_id`.
    pub fn packs(&self) -> &BTreeMap<String, CatalogPack> {
        &self.packs
    }

    /// Returns the SHA-256 content digest of a loaded pack, if present.
    pub fn pack_digest(&self, pack_id: &str) -> Option<&str> {
        self.pack_digests.get(pack_id).map(String::as_str)
    }

    /// Returns the deterministic map of loaded pack identifiers to SHA-256 content digests.
    pub fn pack_digests(&self) -> &BTreeMap<String, String> {
        &self.pack_digests
    }

    /// Returns all loaded records ordered deterministically by `(QualifiedId, RecordRevision)`.
    pub fn records(&self) -> Vec<&CatalogRecord> {
        let mut out = Vec::new();
        for revisions in self.records_index.values() {
            for entry in revisions.values() {
                if let Some(record) = self
                    .packs
                    .get(&entry.pack_id)
                    .and_then(|p| p.records.get(entry.record_idx))
                {
                    out.push(record);
                }
            }
        }
        out
    }

    /// Looks up a loaded [`JurisdictionProfile`] by code.
    pub fn jurisdiction(&self, code: &str) -> Option<&JurisdictionProfile> {
        self.jurisdictions.get(code)
    }

    /// Returns all loaded jurisdiction profiles keyed by jurisdiction code.
    pub fn jurisdictions(&self) -> &BTreeMap<String, JurisdictionProfile> {
        &self.jurisdictions
    }

    /// Looks up an [`EvidenceRecord`] inside a specific loaded pack.
    pub fn evidence_for(&self, pack_id: &str, evidence_id: &str) -> Option<&EvidenceRecord> {
        self.packs.get(pack_id)?.evidence.get(evidence_id)
    }

    /// Returns the cross-references and equivalence relationships declared on `(id, revision)`.
    ///
    /// Returns `MissingData` when no matching record exists and `AmbiguousMatch` when `revision`
    /// is `None` and multiple revisions are loaded for `id`.
    pub fn relationships_for(
        &self,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
    ) -> CatalogResult<&[DesignationRelationship]> {
        let (_, _, record) = self.locate_record_with_pack(id, revision)?;
        Ok(&record.relationships)
    }

    pub(crate) fn locate_record_with_pack(
        &self,
        id: &QualifiedId,
        revision: Option<&RecordRevision>,
    ) -> CatalogResult<(&str, &CatalogPack, &CatalogRecord)> {
        let entry = match revision {
            Some(rev) => self
                .records_index
                .get(id)
                .and_then(|revs| revs.get(rev))
                .ok_or_else(|| CatalogError::MissingData {
                    item: format!("catalog record `{id}@{rev}`"),
                })?,
            None => {
                let Some(revs) = self.records_index.get(id) else {
                    return Err(CatalogError::MissingData {
                        item: format!("catalog record `{id}`"),
                    });
                };
                if revs.len() > 1 {
                    return Err(CatalogError::AmbiguousMatch {
                        subject: id.to_string(),
                        count: revs.len(),
                    });
                }
                revs.values()
                    .next()
                    .ok_or_else(|| CatalogError::MissingData {
                        item: format!("catalog record `{id}`"),
                    })?
            }
        };

        let pack = self
            .packs
            .get(&entry.pack_id)
            .ok_or_else(|| CatalogError::MissingData {
                item: format!("pack `{}`", entry.pack_id),
            })?;
        let record =
            pack.records
                .get(entry.record_idx)
                .ok_or_else(|| CatalogError::MissingData {
                    item: format!("catalog record `{id}`"),
                })?;

        Ok((entry.pack_id.as_str(), pack, record))
    }
}

fn find_overlapping_namespace<'a>(
    owners: &'a BTreeMap<String, String>,
    ns: &str,
) -> Option<(&'a str, &'a str)> {
    for (idx, _) in ns.match_indices('.') {
        if let Some((existing_ns, owner_pack)) = owners.get_key_value(&ns[..idx]) {
            return Some((existing_ns.as_str(), owner_pack.as_str()));
        }
    }
    if let Some((existing_ns, owner_pack)) = owners.get_key_value(ns) {
        return Some((existing_ns.as_str(), owner_pack.as_str()));
    }
    let desc_prefix = format!("{ns}.");
    if let Some((existing_ns, owner_pack)) = owners
        .range::<str, _>((
            std::ops::Bound::Included(desc_prefix.as_str()),
            std::ops::Bound::Unbounded,
        ))
        .next()
        && existing_ns.starts_with(&desc_prefix)
    {
        return Some((existing_ns.as_str(), owner_pack.as_str()));
    }
    None
}

fn topological_sort_incoming(
    existing_packs: &BTreeMap<String, CatalogPack>,
    incoming: &BTreeMap<String, (CatalogPack, String)>,
) -> CatalogResult<Vec<String>> {
    let mut in_degree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut dep_edges: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();

    for pid in incoming.keys() {
        let _ = in_degree.insert(pid.as_str(), 0);
    }

    for (pid, (pack, _)) in incoming {
        let pid_str = pid.as_str();
        for dep in &pack.manifest.dependencies {
            let dep_str = dep.pack_id.as_str();
            if dep_str == pid_str {
                return Err(CatalogError::DependencyCycle {
                    cycle: vec![pid.clone(), pid.clone()],
                });
            }
            if incoming.contains_key(dep_str) {
                let inserted = dependents.entry(dep_str).or_default().insert(pid_str);
                if inserted && let Some(deg) = in_degree.get_mut(pid_str) {
                    *deg += 1;
                }
                let _ = dep_edges.entry(pid_str).or_default().insert(dep_str);
            } else if !existing_packs.contains_key(dep_str) {
                return Err(CatalogError::MissingDependency {
                    pack: pid.clone(),
                    dependency: dep.pack_id.clone(),
                });
            }
        }
    }

    let mut ready: BTreeSet<(&str, &PackReleaseVersion)> = BTreeSet::new();
    for (&pid, &deg) in &in_degree {
        if deg == 0
            && let Some((pack, _)) = incoming.get(pid)
        {
            let _ = ready.insert((pid, &pack.manifest.version));
        }
    }

    let mut topo_order = Vec::with_capacity(incoming.len());
    while let Some((pid, _)) = ready.pop_first() {
        topo_order.push(pid.to_owned());
        if let Some(children) = dependents.get(pid) {
            for &child in children {
                if let Some(deg) = in_degree.get_mut(child) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0
                        && let Some((child_pack, _)) = incoming.get(child)
                    {
                        let _ = ready.insert((child, &child_pack.manifest.version));
                    }
                }
            }
        }
    }

    if topo_order.len() != incoming.len() {
        let remaining: BTreeSet<&str> = in_degree
            .iter()
            .filter_map(|(&pid, &deg)| (deg > 0).then_some(pid))
            .collect();
        let cycle = extract_cycle(&remaining, &dep_edges);
        return Err(CatalogError::DependencyCycle { cycle });
    }

    Ok(topo_order)
}

fn extract_cycle(
    remaining: &BTreeSet<&str>,
    dep_edges: &BTreeMap<&str, BTreeSet<&str>>,
) -> Vec<String> {
    let Some(&start) = remaining.iter().next() else {
        return Vec::new();
    };
    let mut current = start;
    let mut path: Vec<&str> = Vec::new();
    let mut positions: BTreeMap<&str, usize> = BTreeMap::new();

    loop {
        if let Some(&start_idx) = positions.get(current) {
            let mut cycle: Vec<String> = path[start_idx..].iter().map(|&s| s.to_owned()).collect();
            cycle.push(current.to_owned());
            return cycle;
        }
        let _ = positions.insert(current, path.len());
        path.push(current);

        let next = dep_edges
            .get(current)
            .and_then(|deps| deps.iter().copied().find(|d| remaining.contains(d)));
        match next {
            Some(dep) => current = dep,
            None => return path.into_iter().map(str::to_owned).collect(),
        }
    }
}

fn verify_dependency(
    dependent_pack_id: &str,
    dep: &PackDependency,
    target_version: &PackReleaseVersion,
    target_digest: &str,
) -> CatalogResult<()> {
    if target_version < &dep.min_version {
        return Err(CatalogError::MissingDependency {
            pack: dependent_pack_id.to_owned(),
            dependency: format!(
                "{} (requires >= {}, found {})",
                dep.pack_id, dep.min_version, target_version
            ),
        });
    }
    if let Some(ref max_ver) = dep.max_version
        && target_version > max_ver
    {
        return Err(CatalogError::MissingDependency {
            pack: dependent_pack_id.to_owned(),
            dependency: format!(
                "{} (requires <= {}, found {})",
                dep.pack_id, max_ver, target_version
            ),
        });
    }
    if let Some(ref pinned_ver) = dep.pinned_version
        && target_version != pinned_ver
    {
        return Err(CatalogError::MissingPinnedPack {
            pack: dep.pack_id.clone(),
            constraint: format!("pinned {pinned_ver}, found {target_version}"),
        });
    }
    if let Some(ref expected_digest) = dep.pinned_digest
        && target_digest != expected_digest
    {
        return Err(CatalogError::DigestMismatch {
            subject: dep.pack_id.clone(),
            expected: expected_digest.clone(),
            actual: target_digest.to_owned(),
        });
    }
    Ok(())
}

pub(crate) struct ObservationSource<'a> {
    pub(crate) record_id: &'a QualifiedId,
    pub(crate) record_revision: &'a RecordRevision,
    pub(crate) pack_id: &'a str,
    pub(crate) default_form: Option<&'a ProductForm>,
    pub(crate) observations: &'a [PropertyObservation],
    pub(crate) evidence: &'a BTreeMap<String, EvidenceRecord>,
}

fn effective_applicability<'a>(
    app: &'a Applicability,
    default_form: Option<&ProductForm>,
) -> Cow<'a, Applicability> {
    if app.form.is_none()
        && let Some(df) = default_form
    {
        let mut eff = app.clone();
        eff.form = Some(df.clone());
        Cow::Owned(eff)
    } else {
        Cow::Borrowed(app)
    }
}

pub(crate) fn resolve_observations(
    source: ObservationSource<'_>,
    jurisdictions: &BTreeMap<String, JurisdictionProfile>,
    property: &QuantityKind,
    ctx: &QueryContext,
    preferred_basis: Option<ValueBasis>,
    jurisdiction: Option<&str>,
) -> CatalogResult<ResolvedProperty> {
    ctx.validate()?;

    let prop_obs: Vec<&PropertyObservation> = source
        .observations
        .iter()
        .filter(|obs| &obs.property == property)
        .collect();
    if prop_obs.is_empty() {
        return Err(CatalogError::MissingData {
            item: format!("property `{property:?}` on record `{}`", source.record_id),
        });
    }

    let candidates: Vec<&PropertyObservation> = match jurisdiction {
        Some(req_jur) => prop_obs
            .into_iter()
            .filter(|obs| obs.jurisdiction.as_deref().is_none_or(|j| j == req_jur))
            .collect(),
        None => prop_obs,
    };
    if let Some(req_jur) = jurisdiction
        && candidates.is_empty()
    {
        return Err(CatalogError::UnsupportedCondition {
            condition: format!(
                "no observation for `{property:?}` applies to jurisdiction `{req_jur}`"
            ),
        });
    }

    let mut applies: Vec<&PropertyObservation> = Vec::new();
    let mut missing_fields = BTreeSet::new();
    let mut mismatches = BTreeSet::new();

    for obs in candidates {
        let eff_app = effective_applicability(&obs.applicability, source.default_form);
        match eff_app.evaluate(ctx) {
            ApplicabilityMatch::Applies => applies.push(obs),
            ApplicabilityMatch::MissingContext { missing_fields: mf } => {
                for field in mf {
                    let _ = missing_fields.insert(field);
                }
            }
            ApplicabilityMatch::DoesNotApply { mismatches: mm } => {
                for reason in mm {
                    let _ = mismatches.insert(reason);
                }
            }
        }
    }

    if applies.is_empty() {
        if !missing_fields.is_empty() {
            return Err(CatalogError::MissingContext {
                fields: missing_fields.into_iter().collect(),
            });
        }
        return Err(CatalogError::UnsupportedCondition {
            condition: mismatches.into_iter().collect::<Vec<_>>().join("; "),
        });
    }

    scope_by_jurisdiction(&mut applies, jurisdiction);

    if let Some(pref) = preferred_basis
        && applies.iter().any(|obs| obs.basis == pref)
    {
        applies.retain(|obs| obs.basis == pref);
    }

    if has_multiple_bases(&applies)
        && let Some(jur_code) = jurisdiction
        && let Some(profile) = jurisdictions.get(jur_code)
        && let Some(&jur_basis) = profile
            .preferred_basis
            .iter()
            .find(|&&jb| applies.iter().any(|obs| obs.basis == jb))
    {
        applies.retain(|obs| obs.basis == jur_basis);
    }

    if has_multiple_bases(&applies) {
        return Err(CatalogError::AmbiguousMatch {
            subject: format!("{}:{property:?}", source.record_id),
            count: applies.len(),
        });
    }

    applies.sort_by(|a, b| {
        a.evidence_id
            .cmp(&b.evidence_id)
            .then_with(|| a.jurisdiction.cmp(&b.jurisdiction))
    });

    let Some(&winner) = applies.first() else {
        return Err(CatalogError::MissingData {
            item: format!("property `{property:?}` on record `{}`", source.record_id),
        });
    };

    for &other in applies.iter().skip(1) {
        if !property_values_agree(&winner.value, &other.value) {
            return Err(CatalogError::ConflictingSources {
                subject: format!("{}:{property:?}", source.record_id),
                detail: format!(
                    "observations `{}` and `{}` disagree under basis `{:?}`",
                    winner.evidence_id, other.evidence_id, winner.basis
                ),
            });
        }
    }

    let evidence = source
        .evidence
        .get(&winner.evidence_id)
        .cloned()
        .ok_or_else(|| CatalogError::MissingData {
            item: format!(
                "evidence `{}` for record `{}` in pack `{}`",
                winner.evidence_id, source.record_id, source.pack_id
            ),
        })?;

    Ok(ResolvedProperty {
        property: winner.property.clone(),
        basis: winner.basis,
        value: winner.value.clone(),
        applicability: effective_applicability(&winner.applicability, source.default_form)
            .into_owned(),
        evidence,
        record_id: source.record_id.clone(),
        record_revision: source.record_revision.clone(),
        pack_id: source.pack_id.to_owned(),
    })
}

fn scope_by_jurisdiction(applies: &mut Vec<&PropertyObservation>, jurisdiction: Option<&str>) {
    match jurisdiction {
        Some(req_jur) => {
            if applies
                .iter()
                .any(|obs| obs.jurisdiction.as_deref() == Some(req_jur))
            {
                applies.retain(|obs| obs.jurisdiction.as_deref() == Some(req_jur));
            }
        }
        None => {
            if applies.iter().any(|obs| obs.jurisdiction.is_none()) {
                applies.retain(|obs| obs.jurisdiction.is_none());
            }
        }
    }
}

fn has_multiple_bases(observations: &[&PropertyObservation]) -> bool {
    let Some(&first) = observations.first() else {
        return false;
    };
    observations.iter().any(|obs| obs.basis != first.basis)
}

pub(crate) fn property_values_agree(a: &PropertyValue, b: &PropertyValue) -> bool {
    match (a, b) {
        (PropertyValue::Scalar(ua), PropertyValue::Scalar(ub)) => unit_values_close(ua, ub),
        (PropertyValue::Range { min: a0, max: a1 }, PropertyValue::Range { min: b0, max: b1 }) => {
            unit_values_close(a0, b0) && unit_values_close(a1, b1)
        }
        (PropertyValue::OrderedArray(va), PropertyValue::OrderedArray(vb)) => {
            va.len() == vb.len()
                && va
                    .iter()
                    .zip(vb.iter())
                    .all(|(ua, ub)| unit_values_close(ua, ub))
        }
        (PropertyValue::Unknown, PropertyValue::Unknown) => true,
        _ => false,
    }
}

fn unit_values_close(
    a: &crate::catalog::quantity::UnitValue,
    b: &crate::catalog::quantity::UnitValue,
) -> bool {
    let scale = a.si_value.abs().max(b.si_value.abs());
    let tol = 1e-9 * (1.0 + scale);
    (a.si_value - b.si_value).abs() <= tol
}

fn normalize_search_text(input: &str) -> String {
    let mut out = String::new();
    for word in input.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        for ch in word.chars().flat_map(char::to_lowercase) {
            out.push(ch);
        }
    }
    out
}

struct NormalizedStandardQuery {
    publisher: Option<String>,
    designation: Option<String>,
    edition: Option<String>,
}

impl NormalizedStandardQuery {
    fn from_query(query: &CatalogSearchQuery) -> Self {
        let normalize_opt =
            |opt: Option<&str>| opt.map(normalize_search_text).filter(|s| !s.is_empty());
        Self {
            publisher: normalize_opt(query.publisher.as_deref()),
            designation: normalize_opt(query.standard_designation.as_deref()),
            edition: normalize_opt(query.edition.as_deref()),
        }
    }
}

fn matches_standard_and_publisher(
    index: &PrecomputedSearchIndex,
    query: &NormalizedStandardQuery,
) -> bool {
    let pub_q = query.publisher.as_deref();
    let des_q = query.designation.as_deref();
    let ed_q = query.edition.as_deref();

    let pack_pub_matches = pub_q.is_some_and(|pq| index.publisher == pq);

    if des_q.is_some() || ed_q.is_some() {
        return index.standards.iter().any(|std_ref| {
            let des_ok = des_q.is_none_or(|dq| std_ref.code == dq);
            let ed_ok = ed_q.is_none_or(|eq| std_ref.edition.as_deref() == Some(eq));
            let pub_ok = pub_q.is_none_or(|pq| pack_pub_matches || std_ref.organization == pq);
            des_ok && ed_ok && pub_ok
        });
    }

    if let Some(pq) = pub_q {
        return pack_pub_matches
            || index
                .standards
                .iter()
                .any(|std_ref| std_ref.organization == pq);
    }

    true
}

fn matches_search_context(record: &CatalogRecord, ctx: &QueryContext) -> bool {
    if record.observations.is_empty() {
        return ctx.form.as_ref().is_none_or(|req| &record.form == req);
    }

    record.observations.iter().any(|obs| {
        if obs.applicability.form.is_none()
            && let Some(ref req_form) = ctx.form
            && &record.form != req_form
        {
            return false;
        }
        !matches!(
            obs.applicability.evaluate(ctx),
            ApplicabilityMatch::DoesNotApply { .. }
        )
    })
}

fn compute_match_tier(index: &PrecomputedSearchIndex, needle: &str) -> Option<u8> {
    if index.id == needle || index.slug == needle || index.grade == needle {
        return Some(0);
    }

    if index.terms.iter().any(|t| t == needle) || index.standards.iter().any(|s| s.code == needle) {
        return Some(1);
    }

    if index.grade.starts_with(needle)
        || index.slug.starts_with(needle)
        || index.terms.iter().any(|t| t.starts_with(needle))
        || index.standards.iter().any(|s| s.code.starts_with(needle))
    {
        return Some(2);
    }

    if index.id.contains(needle)
        || index.grade.contains(needle)
        || index.terms.iter().any(|t| t.contains(needle))
        || index.standards.iter().any(|s| {
            s.code.contains(needle)
                || s.organization.contains(needle)
                || s.edition.as_deref().is_some_and(|e| e.contains(needle))
        })
        || index.publisher.contains(needle)
    {
        return Some(3);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::evidence::RedistributionStatus;
    use crate::catalog::identity::{SchemaVersion, StandardRef, StandardRole};
    use crate::catalog::localization::{LocalizedTerms, LocalizedText};
    use crate::catalog::pack::{CURRENT_SCHEMA_VERSION, PackManifest};
    use crate::catalog::quantity::{Interval, UnitSpec, UnitValue};

    fn make_evidence(source_id: &str, basis: ValueBasis) -> EvidenceRecord {
        EvidenceRecord {
            source_id: source_id.to_owned(),
            standard: Some(StandardRef {
                organization: "CEN".to_owned(),
                code: "EN 10025-2".to_owned(),
                edition: Some("2019".to_owned()),
                clause: Some("Table 7".to_owned()),
                role: StandardRole::Normative,
            }),
            basis,
            redistribution: RedistributionStatus::StandardExcerpt,
            sample_count: None,
            test_method: Some("ISO 6892-1".to_owned()),
            citation: None,
            notes: None,
        }
    }

    fn base_manifest(
        pack_id: &str,
        namespaces: Vec<&str>,
        deps: Vec<PackDependency>,
    ) -> Result<PackManifest, Box<dyn std::error::Error>> {
        Ok(PackManifest {
            pack_id: pack_id.to_owned(),
            schema_version: CURRENT_SCHEMA_VERSION,
            version: PackReleaseVersion::new(1, 0, 0, None)?,
            publisher: "ML-Rust".to_owned(),
            namespaces: namespaces.into_iter().map(str::to_owned).collect(),
            jurisdictions: Vec::new(),
            locales: vec!["en".to_owned(), "ms".to_owned()],
            default_locale: "en".to_owned(),
            data_license: "Apache-2.0".to_owned(),
            dependencies: deps,
            digest: None,
            description: None,
        })
    }

    fn build_steel_pack() -> Result<CatalogPack, Box<dyn std::error::Error>> {
        let mpa = UnitSpec::from_symbol("MPa")?;
        let j = UnitSpec::from_symbol("J")?;

        let mut evidence = BTreeMap::new();
        let _ = evidence.insert(
            "ev_min".to_owned(),
            make_evidence("en10025_min", ValueBasis::MinimumGuaranteed),
        );
        let _ = evidence.insert(
            "ev_nom".to_owned(),
            make_evidence("handbook_nom", ValueBasis::Nominal),
        );
        let _ = evidence.insert(
            "ev_abasis".to_owned(),
            make_evidence("mmpds_a", ValueBasis::ABasis),
        );
        let _ = evidence.insert(
            "ev_bbasis".to_owned(),
            make_evidence("mmpds_b", ValueBasis::BBasis),
        );

        let mut jurisdictions = BTreeMap::new();
        let _ = jurisdictions.insert(
            "EU".to_owned(),
            JurisdictionProfile {
                code: "EU".to_owned(),
                name: "European Union (Eurocode)".to_owned(),
                preferred_basis: vec![ValueBasis::MinimumGuaranteed, ValueBasis::Nominal],
                required_standards: vec!["EN 10025-2".to_owned()],
                default_unit_system: Some("SI".to_owned()),
            },
        );
        let _ = jurisdictions.insert(
            "AERO".to_owned(),
            JurisdictionProfile {
                code: "AERO".to_owned(),
                name: "Aerospace".to_owned(),
                preferred_basis: vec![ValueBasis::ABasis, ValueBasis::BBasis],
                required_standards: vec!["MMPDS".to_owned()],
                default_unit_system: Some("SI".to_owned()),
            },
        );

        let mut label_trans = BTreeMap::new();
        let _ = label_trans.insert("ms".to_owned(), "Keluli Struktur S355J2".to_owned());
        let mut syn_trans = BTreeMap::new();
        let _ = syn_trans.insert("ms".to_owned(), vec!["keluli karbon".to_owned()]);

        let s355 = CatalogRecord {
            id: QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?,
            revision: RecordRevision::new("2019.1")?,
            grade: "S355J2".to_owned(),
            category: MaterialCategory::Metal,
            form: ProductForm::Plate,
            lifecycle: LifecycleState::SolverReady,
            labels: LocalizedText {
                default: "Structural Steel S355J2".to_owned(),
                translations: label_trans,
            },
            synonyms: LocalizedTerms {
                default: vec!["1.0577".to_owned(), "Fe 510 D2".to_owned()],
                translations: syn_trans,
            },
            standards: vec![StandardRef {
                organization: "CEN".to_owned(),
                code: "EN 10025-2".to_owned(),
                edition: Some("2019".to_owned()),
                clause: Some("Table 7".to_owned()),
                role: StandardRole::Normative,
            }],
            relationships: Vec::new(),
            observations: vec![
                // Thickness band <= 16 mm
                PropertyObservation {
                    property: QuantityKind::YieldStrength,
                    basis: ValueBasis::MinimumGuaranteed,
                    value: PropertyValue::Scalar(UnitValue::from_unit(355.0, &mpa, Some(3))?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        thickness_m: Some(Interval::half_open_left(0.0, 0.016)?),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_min".to_owned(),
                    jurisdiction: None,
                },
                // Thickness band > 16 mm .. <= 40 mm
                PropertyObservation {
                    property: QuantityKind::YieldStrength,
                    basis: ValueBasis::MinimumGuaranteed,
                    value: PropertyValue::Scalar(UnitValue::from_unit(345.0, &mpa, Some(3))?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        thickness_m: Some(Interval::half_open_left(0.016, 0.040)?),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_min".to_owned(),
                    jurisdiction: None,
                },
                // Tied bases on TensileStrength (ABasis vs BBasis)
                PropertyObservation {
                    property: QuantityKind::TensileStrength,
                    basis: ValueBasis::ABasis,
                    value: PropertyValue::Scalar(UnitValue::from_unit(470.0, &mpa, Some(3))?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_abasis".to_owned(),
                    jurisdiction: None,
                },
                PropertyObservation {
                    property: QuantityKind::TensileStrength,
                    basis: ValueBasis::BBasis,
                    value: PropertyValue::Scalar(UnitValue::from_unit(490.0, &mpa, Some(3))?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_bbasis".to_owned(),
                    jurisdiction: None,
                },
                // Conflicting overlapping observations under same basis on ElasticModulus
                PropertyObservation {
                    property: QuantityKind::ElasticModulus,
                    basis: ValueBasis::Nominal,
                    value: PropertyValue::Scalar(UnitValue::from_unit(210_000.0, &mpa, Some(3))?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        thickness_m: Some(Interval::closed(0.0, 0.025)?),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_nom".to_owned(),
                    jurisdiction: None,
                },
                PropertyObservation {
                    property: QuantityKind::ElasticModulus,
                    basis: ValueBasis::Nominal,
                    value: PropertyValue::Scalar(UnitValue::from_unit(200_000.0, &mpa, Some(3))?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        thickness_m: Some(Interval::closed(0.010, 0.040)?),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_min".to_owned(),
                    jurisdiction: None,
                },
                // Explicit Unknown observation at -40 C vs known 27 J at -20 C
                PropertyObservation {
                    property: QuantityKind::Energy,
                    basis: ValueBasis::MinimumGuaranteed,
                    value: PropertyValue::Scalar(UnitValue::from_unit(27.0, &j, None)?),
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        temperature_k: Some(Interval::closed(253.15, 253.15)?),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_min".to_owned(),
                    jurisdiction: None,
                },
                PropertyObservation {
                    property: QuantityKind::Energy,
                    basis: ValueBasis::MinimumGuaranteed,
                    value: PropertyValue::Unknown,
                    applicability: Applicability {
                        form: Some(ProductForm::Plate),
                        temperature_k: Some(Interval::closed(233.15, 233.15)?),
                        ..Applicability::default()
                    },
                    evidence_id: "ev_min".to_owned(),
                    jurisdiction: None,
                },
            ],
            extensions: BTreeMap::new(),
        };

        Ok(CatalogPack {
            manifest: base_manifest("org.mlrust.steels", vec!["org.mlrust.steels"], Vec::new())?,
            evidence,
            extension_defs: BTreeMap::new(),
            jurisdictions,
            records: vec![s355],
        })
    }

    fn build_aluminum_pack(
        deps: Vec<PackDependency>,
    ) -> Result<CatalogPack, Box<dyn std::error::Error>> {
        let mut evidence = BTreeMap::new();
        let _ = evidence.insert(
            "ev_al".to_owned(),
            EvidenceRecord {
                source_id: "asm_6061".to_owned(),
                standard: Some(StandardRef {
                    organization: "ASTM".to_owned(),
                    code: "ASTM B209".to_owned(),
                    edition: Some("2022".to_owned()),
                    clause: None,
                    role: StandardRole::Normative,
                }),
                basis: ValueBasis::Nominal,
                redistribution: RedistributionStatus::StandardExcerpt,
                sample_count: None,
                test_method: None,
                citation: None,
                notes: None,
            },
        );
        let mpa = UnitSpec::from_symbol("MPa")?;
        let al6061 = CatalogRecord {
            id: QualifiedId::new("org.mlrust.aluminum:astm_b209_6061_t6_plate")?,
            revision: RecordRevision::new("2022.1")?,
            grade: "6061-T6".to_owned(),
            category: MaterialCategory::Metal,
            form: ProductForm::Plate,
            lifecycle: LifecycleState::SolverReady,
            labels: LocalizedText {
                default: "Aluminum 6061-T6 Plate".to_owned(),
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
            observations: vec![PropertyObservation {
                property: QuantityKind::YieldStrength,
                basis: ValueBasis::Nominal,
                value: PropertyValue::Scalar(UnitValue::from_unit(276.0, &mpa, Some(3))?),
                applicability: Applicability {
                    form: Some(ProductForm::Plate),
                    ..Applicability::default()
                },
                evidence_id: "ev_al".to_owned(),
                jurisdiction: None,
            }],
            extensions: BTreeMap::new(),
        };

        Ok(CatalogPack {
            manifest: base_manifest("org.mlrust.aluminum", vec!["org.mlrust.aluminum"], deps)?,
            evidence,
            extension_defs: BTreeMap::new(),
            jurisdictions: BTreeMap::new(),
            records: vec![al6061],
        })
    }

    #[test]
    fn localized_search_and_bcp47_fallback_preserve_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut catalog = MaterialCatalog::new();
        catalog.load_pack(build_steel_pack()?)?;

        let hits = catalog.search(&CatalogSearchQuery {
            text: Some("keluli karbon".to_owned()),
            locale: Some("ms-MY".to_owned()),
            ..CatalogSearchQuery::default()
        });
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].display_name, "Keluli Struktur S355J2");
        assert_eq!(
            hits[0].record.id.as_str(),
            "org.mlrust.steels:en10025_2_s355j2_plate"
        );

        // Unmatched locale falls back to pack default ("en") then text.default.
        let en_hits = catalog.search(&CatalogSearchQuery {
            text: Some("S355J2".to_owned()),
            locale: Some("fr-FR".to_owned()),
            ..CatalogSearchQuery::default()
        });
        assert_eq!(en_hits.len(), 1);
        assert_eq!(en_hits[0].display_name, "Structural Steel S355J2");
        Ok(())
    }

    #[test]
    fn load_order_permutation_determinism() -> Result<(), Box<dyn std::error::Error>> {
        let pack_a = build_steel_pack()?;
        let pack_b = build_aluminum_pack(vec![PackDependency {
            pack_id: "org.mlrust.steels".to_owned(),
            min_version: PackReleaseVersion::new(1, 0, 0, None)?,
            max_version: None,
            pinned_version: None,
            pinned_digest: Some(pack_a.compute_digest()?),
        }])?;

        let mut cat_ab = MaterialCatalog::new();
        cat_ab.load_packs([pack_a.clone(), pack_b.clone()])?;

        let mut cat_ba = MaterialCatalog::new();
        cat_ba.load_packs([pack_b, pack_a])?;

        assert_eq!(cat_ab, cat_ba);
        assert_eq!(cat_ab.records(), cat_ba.records());

        let q = CatalogSearchQuery {
            category: Some(MaterialCategory::Metal),
            ..CatalogSearchQuery::default()
        };
        assert_eq!(cat_ab.search(&q), cat_ba.search(&q));

        let ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.016),
            ..QueryContext::default()
        };
        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        assert_eq!(
            cat_ab.resolve_property(&id, None, &QuantityKind::YieldStrength, &ctx, None, None)?,
            cat_ba.resolve_property(&id, None, &QuantityKind::YieldStrength, &ctx, None, None)?
        );
        Ok(())
    }

    #[test]
    fn atomic_rollback_and_loading_error_cases() -> Result<(), Box<dyn std::error::Error>> {
        let mut catalog = MaterialCatalog::new();
        let steel = build_steel_pack()?;
        let steel_digest = steel.compute_digest()?;
        catalog.load_pack(steel)?;
        let snapshot = catalog.clone();

        // Unsupported schema major -> atomic rollback.
        let mut bad_schema = build_aluminum_pack(Vec::new())?;
        bad_schema.manifest.schema_version = SchemaVersion::new(2, 0);
        assert!(matches!(
            catalog.load_pack(bad_schema),
            Err(CatalogError::UnsupportedSchema { .. })
        ));
        assert_eq!(catalog, snapshot);

        // Missing dependency -> atomic rollback.
        let missing_dep = build_aluminum_pack(vec![PackDependency {
            pack_id: "org.mlrust.nonexistent".to_owned(),
            min_version: PackReleaseVersion::new(1, 0, 0, None)?,
            max_version: None,
            pinned_version: None,
            pinned_digest: None,
        }])?;
        assert!(matches!(
            catalog.load_pack(missing_dep),
            Err(CatalogError::MissingDependency { .. })
        ));
        assert_eq!(catalog, snapshot);

        // Dependency digest mismatch -> atomic rollback.
        let bad_dep_digest = build_aluminum_pack(vec![PackDependency {
            pack_id: "org.mlrust.steels".to_owned(),
            min_version: PackReleaseVersion::new(1, 0, 0, None)?,
            max_version: None,
            pinned_version: None,
            pinned_digest: Some(format!("sha256:{}", "0".repeat(64))),
        }])?;
        assert!(matches!(
            catalog.load_pack(bad_dep_digest),
            Err(CatalogError::DigestMismatch { .. })
        ));
        assert_eq!(catalog, snapshot);

        // Valid pinned digest succeeds, then overlapping namespace fails and rolls back.
        let al_ok = build_aluminum_pack(vec![PackDependency {
            pack_id: "org.mlrust.steels".to_owned(),
            min_version: PackReleaseVersion::new(1, 0, 0, None)?,
            max_version: None,
            pinned_version: None,
            pinned_digest: Some(steel_digest),
        }])?;
        catalog.load_pack(al_ok)?;
        let snapshot2 = catalog.clone();

        let mut ns_conflict = build_aluminum_pack(Vec::new())?;
        ns_conflict.manifest.pack_id = "org.mlrust.steels.extra".to_owned();
        ns_conflict.manifest.namespaces = vec!["org.mlrust.steels.extra".to_owned()];
        ns_conflict.records[0].id = QualifiedId::new("org.mlrust.steels.extra:custom")?;
        assert!(matches!(
            catalog.load_pack(ns_conflict),
            Err(CatalogError::NamespaceConflict { .. })
        ));
        assert_eq!(catalog, snapshot2);

        // Dependency cycle detection on a fresh batch.
        let mut pack_x = build_aluminum_pack(vec![PackDependency {
            pack_id: "org.mlrust.pack-y".to_owned(),
            min_version: PackReleaseVersion::new(1, 0, 0, None)?,
            max_version: None,
            pinned_version: None,
            pinned_digest: None,
        }])?;
        pack_x.manifest.pack_id = "org.mlrust.pack-x".to_owned();
        pack_x.manifest.namespaces = vec!["org.mlrust.pack-x".to_owned()];
        pack_x.records.clear();

        let mut pack_y = build_aluminum_pack(vec![PackDependency {
            pack_id: "org.mlrust.pack-x".to_owned(),
            min_version: PackReleaseVersion::new(1, 0, 0, None)?,
            max_version: None,
            pinned_version: None,
            pinned_digest: None,
        }])?;
        pack_y.manifest.pack_id = "org.mlrust.pack-y".to_owned();
        pack_y.manifest.namespaces = vec!["org.mlrust.pack-y".to_owned()];
        pack_y.records.clear();

        let mut cycle_cat = MaterialCatalog::new();
        assert!(matches!(
            cycle_cat.load_packs([pack_x, pack_y]),
            Err(CatalogError::DependencyCycle { .. })
        ));
        assert!(cycle_cat.packs().is_empty());
        Ok(())
    }

    #[test]
    fn duplicate_record_and_accessors() -> Result<(), Box<dyn std::error::Error>> {
        let mut catalog = MaterialCatalog::new();
        let pack_a = build_steel_pack()?;
        catalog.load_pack(pack_a)?;

        // Duplicate (id, revision) inside a pack fails with DuplicateRecord and preserves catalog.
        let snapshot = catalog.clone();
        let mut dup_in_pack = build_aluminum_pack(Vec::new())?;
        let cloned = dup_in_pack.records[0].clone();
        dup_in_pack.records.push(cloned);
        assert!(matches!(
            catalog.load_pack(dup_in_pack),
            Err(CatalogError::DuplicateRecord { .. })
        ));
        assert_eq!(catalog, snapshot);

        // Duplicate jurisdiction code across packs fails with PackValidation and preserves catalog.
        let mut dup_jur = build_aluminum_pack(Vec::new())?;
        let _ = dup_jur.jurisdictions.insert(
            "EU".to_owned(),
            JurisdictionProfile {
                code: "EU".to_owned(),
                name: "Duplicate EU".to_owned(),
                preferred_basis: vec![ValueBasis::Nominal],
                required_standards: Vec::new(),
                default_unit_system: None,
            },
        );
        assert!(matches!(
            catalog.load_pack(dup_jur),
            Err(CatalogError::PackValidation { .. })
        ));
        assert_eq!(catalog, snapshot);

        // Out-of-range dependency version fails with MissingDependency.
        let out_of_range = build_aluminum_pack(vec![PackDependency {
            pack_id: "org.mlrust.steels".to_owned(),
            min_version: PackReleaseVersion::new(2, 0, 0, None)?,
            max_version: None,
            pinned_version: None,
            pinned_digest: None,
        }])?;
        assert!(matches!(
            catalog.load_pack(out_of_range),
            Err(CatalogError::MissingDependency { .. })
        ));
        assert_eq!(catalog, snapshot);

        // Lookup accessors: get_exact, get_unique, jurisdiction, evidence_for, packs, records.
        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let rev = RecordRevision::new("2019.1")?;
        assert!(catalog.get_exact(&id, &rev).is_some());
        assert_eq!(catalog.get_unique(&id)?.grade, "S355J2");
        assert!(catalog.jurisdiction("EU").is_some());
        assert!(
            catalog
                .evidence_for("org.mlrust.steels", "ev_min")
                .is_some()
        );
        assert_eq!(catalog.packs().len(), 1);
        assert_eq!(catalog.records().len(), 1);

        // Multi-revision record triggers AmbiguousMatch on get_unique.
        let mut al_multi = build_aluminum_pack(Vec::new())?;
        let mut rev2 = al_multi.records[0].clone();
        rev2.revision = RecordRevision::new("2023.1")?;
        al_multi.records.push(rev2);
        catalog.load_pack(al_multi)?;

        let al_id = QualifiedId::new("org.mlrust.aluminum:astm_b209_6061_t6_plate")?;
        assert!(matches!(
            catalog.get_unique(&al_id),
            Err(CatalogError::AmbiguousMatch { count: 2, .. })
        ));
        let rev_2023 = RecordRevision::new("2023.1")?;
        assert!(catalog.get_exact(&al_id, &rev_2023).is_some());
        let al_ctx = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };
        assert!(matches!(
            catalog.resolve_property(
                &al_id,
                None,
                &QuantityKind::YieldStrength,
                &al_ctx,
                None,
                None
            ),
            Err(CatalogError::AmbiguousMatch { count: 2, .. })
        ));
        let explicit_res = catalog.resolve_property(
            &al_id,
            Some(&rev_2023),
            &QuantityKind::YieldStrength,
            &al_ctx,
            None,
            None,
        )?;
        assert_eq!(explicit_res.record_revision, rev_2023);
        Ok(())
    }

    #[test]
    fn search_filters_and_match_tier_ordering() -> Result<(), Box<dyn std::error::Error>> {
        let mut catalog = MaterialCatalog::new();
        let mut steel = build_steel_pack()?;
        let mut deprecated_rec = steel.records[0].clone();
        deprecated_rec.id = QualifiedId::new("org.mlrust.steels:en10025_2_s235jr_old")?;
        deprecated_rec.grade = "S235JR".to_owned();
        deprecated_rec.lifecycle = LifecycleState::Deprecated {
            superseded_by: Some(steel.records[0].id.clone()),
            reason: "Superseded by S355J2".to_owned(),
        };
        steel.records.push(deprecated_rec);
        catalog.load_packs([steel, build_aluminum_pack(Vec::new())?])?;

        // Deprecated excluded by default, included when include_deprecated = true.
        let all_active = catalog.search(&CatalogSearchQuery::default());
        assert_eq!(all_active.len(), 2);
        let all_including = catalog.search(&CatalogSearchQuery {
            include_deprecated: true,
            ..CatalogSearchQuery::default()
        });
        assert_eq!(all_including.len(), 3);

        // Standard designation + edition + publisher filtering.
        let cen_hits = catalog.search(&CatalogSearchQuery {
            publisher: Some("cen".to_owned()),
            standard_designation: Some("EN 10025-2".to_owned()),
            edition: Some("2019".to_owned()),
            ..CatalogSearchQuery::default()
        });
        assert_eq!(cen_hits.len(), 1);
        assert_eq!(cen_hits[0].record.grade, "S355J2");

        // Context filter excludes records when no observation applies to the queried form.
        let wrong_form = catalog.search(&CatalogSearchQuery {
            namespace: Some("org.mlrust.steels".to_owned()),
            context: Some(QueryContext {
                form: Some(ProductForm::Bar),
                thickness_m: Some(0.100),
                ..QueryContext::default()
            }),
            ..CatalogSearchQuery::default()
        });
        assert!(wrong_form.is_empty());

        // Thickness-bounded record matches within band and is excluded outside band.
        let mut bounded_pack = build_aluminum_pack(Vec::new())?;
        bounded_pack.manifest.pack_id = "org.mlrust.bounded".to_owned();
        bounded_pack.manifest.namespaces = vec!["org.mlrust.bounded".to_owned()];
        bounded_pack.records[0].id = QualifiedId::new("org.mlrust.bounded:thin_plate")?;
        bounded_pack.records[0].grade = "5083-H116".to_owned();
        bounded_pack.records[0].labels.default = "Aluminum 5083-H116 Plate".to_owned();
        bounded_pack.records[0].observations[0]
            .applicability
            .thickness_m = Some(Interval::closed(0.0, 0.040)?);
        catalog.load_pack(bounded_pack)?;

        let in_band = catalog.search(&CatalogSearchQuery {
            namespace: Some("org.mlrust.bounded".to_owned()),
            context: Some(QueryContext {
                form: Some(ProductForm::Plate),
                thickness_m: Some(0.016),
                ..QueryContext::default()
            }),
            ..CatalogSearchQuery::default()
        });
        assert_eq!(in_band.len(), 1);

        let out_of_band = catalog.search(&CatalogSearchQuery {
            namespace: Some("org.mlrust.bounded".to_owned()),
            context: Some(QueryContext {
                form: Some(ProductForm::Plate),
                thickness_m: Some(0.100),
                ..QueryContext::default()
            }),
            ..CatalogSearchQuery::default()
        });
        assert!(out_of_band.is_empty());

        // Exact grade match (tier 0) ranks ahead of substring matches.
        let exact_hits = catalog.search(&CatalogSearchQuery {
            text: Some("6061-t6".to_owned()),
            ..CatalogSearchQuery::default()
        });
        assert_eq!(exact_hits.len(), 1);
        assert_eq!(exact_hits[0].record.grade, "6061-T6");
        Ok(())
    }

    #[test]
    fn property_resolution_bands_conflicts_ties_and_unknown()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut catalog = MaterialCatalog::new();
        catalog.load_pack(build_steel_pack()?)?;
        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;

        // Exact boundary <= 16 mm -> 355 MPa.
        let ctx_16 = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.016),
            ..QueryContext::default()
        };
        let res_16 = catalog.resolve_property(
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx_16,
            None,
            None,
        )?;
        match res_16.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 355.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // > 16 mm (e.g. 16.5 mm) -> 345 MPa.
        let ctx_over_16 = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.0165),
            ..QueryContext::default()
        };
        let res_over = catalog.resolve_property(
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx_over_16,
            None,
            None,
        )?;
        match res_over.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 345.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // Missing thickness -> MissingContext.
        let ctx_missing_t = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };
        assert!(matches!(
            catalog.resolve_property(
                &id,
                None,
                &QuantityKind::YieldStrength,
                &ctx_missing_t,
                None,
                None,
            ),
            Err(CatalogError::MissingContext { .. })
        ));

        // Wrong form -> UnsupportedCondition.
        let ctx_wrong_form = QueryContext {
            form: Some(ProductForm::Bar),
            thickness_m: Some(0.010),
            ..QueryContext::default()
        };
        assert!(matches!(
            catalog.resolve_property(
                &id,
                None,
                &QuantityKind::YieldStrength,
                &ctx_wrong_form,
                None,
                None,
            ),
            Err(CatalogError::UnsupportedCondition { .. })
        ));

        // Conflicting overlapping values under same basis -> ConflictingSources.
        assert!(matches!(
            catalog.resolve_property(
                &id,
                None,
                &QuantityKind::ElasticModulus,
                &ctx_16,
                None,
                None,
            ),
            Err(CatalogError::ConflictingSources { .. })
        ));

        // Tied bases (ABasis vs BBasis) -> AmbiguousMatch, resolved by preferred_basis or jurisdiction.
        assert!(matches!(
            catalog.resolve_property(
                &id,
                None,
                &QuantityKind::TensileStrength,
                &ctx_missing_t,
                None,
                None,
            ),
            Err(CatalogError::AmbiguousMatch { .. })
        ));

        let by_pref = catalog.resolve_property(
            &id,
            None,
            &QuantityKind::TensileStrength,
            &ctx_missing_t,
            Some(ValueBasis::BBasis),
            None,
        )?;
        assert_eq!(by_pref.basis, ValueBasis::BBasis);

        let by_jur = catalog.resolve_property(
            &id,
            None,
            &QuantityKind::TensileStrength,
            &ctx_missing_t,
            None,
            Some("AERO"),
        )?;
        assert_eq!(by_jur.basis, ValueBasis::ABasis);

        // Unknown property value at -40 C resolves cleanly with Unknown preserved.
        let ctx_minus_40 = QueryContext {
            form: Some(ProductForm::Plate),
            temperature_k: Some(233.15),
            ..QueryContext::default()
        };
        let unknown_res = catalog.resolve_property(
            &id,
            None,
            &QuantityKind::Energy,
            &ctx_minus_40,
            None,
            None,
        )?;
        assert!(unknown_res.value.is_unknown());

        // Absent property returns MissingData.
        assert!(matches!(
            catalog.resolve_property(
                &id,
                None,
                &QuantityKind::ThermalConductivity,
                &ctx_16,
                None,
                None,
            ),
            Err(CatalogError::MissingData { .. })
        ));
        Ok(())
    }

    #[cfg(feature = "json")]
    #[test]
    fn json_pack_loads_losslessly_into_catalog() -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::evidence::ExtensionValue;

        let mut steel = build_steel_pack()?;
        let mut custom_obj = BTreeMap::new();
        let _ = custom_obj.insert("impact_temp_c".to_owned(), ExtensionValue::Int(-20));
        let _ = custom_obj.insert(
            "delivery_conditions".to_owned(),
            ExtensionValue::Array(vec![
                ExtensionValue::String("+N".to_owned()),
                ExtensionValue::String("+AR".to_owned()),
            ]),
        );
        let _ = steel.records[0]
            .extensions
            .insert("mill_cert".to_owned(), ExtensionValue::Object(custom_obj));
        steel.manifest.digest = Some(steel.compute_digest()?);

        let json = steel.to_json_string_pretty()?;
        let decoded = CatalogPack::from_json_str(&json)?;

        let mut catalog = MaterialCatalog::new();
        catalog.load_pack(decoded)?;

        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let record = catalog.get_unique(&id)?;
        assert_eq!(record.extensions, steel.records[0].extensions);
        Ok(())
    }

    #[test]
    fn default_form_inheritance_and_query_context_validation()
    -> Result<(), Box<dyn std::error::Error>> {
        let mpa = UnitSpec::from_symbol("MPa")?;
        let mut pack = build_aluminum_pack(Vec::new())?;
        // Clear observation form so it inherits record.form (ProductForm::Plate).
        pack.records[0].observations[0].applicability.form = None;

        let mut catalog = MaterialCatalog::new();
        catalog.load_pack(pack)?;
        let al_id = QualifiedId::new("org.mlrust.aluminum:astm_b209_6061_t6_plate")?;

        // Omitted ctx.form returns MissingContext(["form"]) instead of Applies.
        assert!(matches!(
            catalog.resolve_property(
                &al_id,
                None,
                &QuantityKind::YieldStrength,
                &QueryContext::default(),
                None,
                None
            ),
            Err(CatalogError::MissingContext { ref fields }) if fields == &vec!["form".to_owned()]
        ));

        // Mismatched ctx.form returns UnsupportedCondition.
        let wrong_form = QueryContext {
            form: Some(ProductForm::Bar),
            ..QueryContext::default()
        };
        assert!(matches!(
            catalog.resolve_property(
                &al_id,
                None,
                &QuantityKind::YieldStrength,
                &wrong_form,
                None,
                None
            ),
            Err(CatalogError::UnsupportedCondition { .. })
        ));

        // Matching ctx.form resolves and populates ResolvedProperty.applicability.form.
        let ok_ctx = QueryContext {
            form: Some(ProductForm::Plate),
            ..QueryContext::default()
        };
        let resolved = catalog.resolve_property(
            &al_id,
            None,
            &QuantityKind::YieldStrength,
            &ok_ctx,
            None,
            None,
        )?;
        assert_eq!(resolved.applicability.form, Some(ProductForm::Plate));
        assert_eq!(
            resolved.value,
            PropertyValue::Scalar(UnitValue::from_unit(276.0, &mpa, Some(3))?)
        );

        // Invalid QueryContext is rejected upfront by resolve_property.
        let bad_ctx = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(-0.01),
            ..QueryContext::default()
        };
        assert!(matches!(
            catalog.resolve_property(
                &al_id,
                None,
                &QuantityKind::YieldStrength,
                &bad_ctx,
                None,
                None
            ),
            Err(CatalogError::UnsupportedCondition { .. })
        ));

        let bad_temp = QueryContext {
            form: Some(ProductForm::Plate),
            temperature_k: Some(f64::NAN),
            ..QueryContext::default()
        };
        assert!(matches!(
            catalog.resolve_property(
                &al_id,
                None,
                &QuantityKind::YieldStrength,
                &bad_temp,
                None,
                None
            ),
            Err(CatalogError::InvalidTemperature { .. })
        ));
        Ok(())
    }

    #[test]
    fn jurisdiction_fallback_after_applicability_and_global_preference()
    -> Result<(), Box<dyn std::error::Error>> {
        let mpa = UnitSpec::from_symbol("MPa")?;
        let mut pack = build_steel_pack()?;
        let rec = &mut pack.records[0];
        rec.observations.clear();

        // Regional EU observation for t <= 16 mm (355 MPa).
        rec.observations.push(PropertyObservation {
            property: QuantityKind::YieldStrength,
            basis: ValueBasis::MinimumGuaranteed,
            value: PropertyValue::Scalar(UnitValue::from_unit(355.0, &mpa, Some(3))?),
            applicability: Applicability {
                form: Some(ProductForm::Plate),
                thickness_m: Some(Interval::closed(0.0, 0.016)?),
                ..Applicability::default()
            },
            evidence_id: "ev_min".to_owned(),
            jurisdiction: Some("EU".to_owned()),
        });
        // Global fallback observation for all thicknesses up to 40 mm (340 MPa).
        rec.observations.push(PropertyObservation {
            property: QuantityKind::YieldStrength,
            basis: ValueBasis::MinimumGuaranteed,
            value: PropertyValue::Scalar(UnitValue::from_unit(340.0, &mpa, Some(3))?),
            applicability: Applicability {
                form: Some(ProductForm::Plate),
                thickness_m: Some(Interval::closed(0.0, 0.040)?),
                ..Applicability::default()
            },
            evidence_id: "ev_nom".to_owned(),
            jurisdiction: None,
        });
        // Regional EU override for ElasticModulus vs global baseline.
        rec.observations.push(PropertyObservation {
            property: QuantityKind::ElasticModulus,
            basis: ValueBasis::Nominal,
            value: PropertyValue::Scalar(UnitValue::from_unit(205_000.0, &mpa, Some(3))?),
            applicability: Applicability {
                form: Some(ProductForm::Plate),
                ..Applicability::default()
            },
            evidence_id: "ev_min".to_owned(),
            jurisdiction: Some("EU".to_owned()),
        });
        rec.observations.push(PropertyObservation {
            property: QuantityKind::ElasticModulus,
            basis: ValueBasis::Nominal,
            value: PropertyValue::Scalar(UnitValue::from_unit(210_000.0, &mpa, Some(3))?),
            applicability: Applicability {
                form: Some(ProductForm::Plate),
                ..Applicability::default()
            },
            evidence_id: "ev_nom".to_owned(),
            jurisdiction: None,
        });
        // Jurisdiction-only observation (no global None entry).
        rec.observations.push(PropertyObservation {
            property: QuantityKind::TensileStrength,
            basis: ValueBasis::MinimumGuaranteed,
            value: PropertyValue::Scalar(UnitValue::from_unit(470.0, &mpa, Some(3))?),
            applicability: Applicability {
                form: Some(ProductForm::Plate),
                ..Applicability::default()
            },
            evidence_id: "ev_min".to_owned(),
            jurisdiction: Some("EU".to_owned()),
        });

        let mut catalog = MaterialCatalog::new();
        catalog.load_pack(pack)?;
        let id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;

        // EU at 12 mm matches EU override (355 MPa).
        let ctx_12 = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.012),
            ..QueryContext::default()
        };
        let eu_12 = catalog.resolve_property(
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx_12,
            None,
            Some("EU"),
        )?;
        match eu_12.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 355.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // EU at 25 mm: EU observation does not apply, falls back to global None (340 MPa).
        let ctx_25 = QueryContext {
            form: Some(ProductForm::Plate),
            thickness_m: Some(0.025),
            ..QueryContext::default()
        };
        let eu_25 = catalog.resolve_property(
            &id,
            None,
            &QuantityKind::YieldStrength,
            &ctx_25,
            None,
            Some("EU"),
        )?;
        match eu_25.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 340.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // Global lookup (jurisdiction = None) prefers global None (210 GPa) over EU override (205 GPa).
        let global_e = catalog.resolve_property(
            &id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx_12,
            None,
            None,
        )?;
        match global_e.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 210_000.0e6).abs() < 1.0),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // Global lookup on TensileStrength still falls back to Some("EU") when no None exists.
        let global_ts = catalog.resolve_property(
            &id,
            None,
            &QuantityKind::TensileStrength,
            &ctx_12,
            None,
            None,
        )?;
        match global_ts.value {
            PropertyValue::Scalar(uv) => assert!((uv.si_value - 470.0e6).abs() < 1e-3),
            other => return Err(format!("expected Scalar, got {other:?}").into()),
        }

        // Querying another jurisdiction when only Some("EU") exists fails with UnsupportedCondition.
        assert!(matches!(
            catalog.resolve_property(
                &id,
                None,
                &QuantityKind::TensileStrength,
                &ctx_12,
                None,
                Some("US"),
            ),
            Err(CatalogError::UnsupportedCondition { .. })
        ));
        Ok(())
    }

    #[test]
    fn relationships_for_and_precomputed_search() -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::identity::{DesignationRelationship, RelationshipKind};

        let mut steel = build_steel_pack()?;
        let target_id = QualifiedId::new("org.mlrust.aluminum:astm_b209_6061_t6_plate")?;
        steel.records[0]
            .relationships
            .push(DesignationRelationship {
                target: target_id.clone(),
                kind: RelationshipKind::CrossReference,
                notes: Some("Reference sibling".to_owned()),
            });

        let mut al = build_aluminum_pack(Vec::new())?;
        let mut al_rev2 = al.records[0].clone();
        al_rev2.revision = RecordRevision::new("2023.1")?;
        al_rev2.relationships.push(DesignationRelationship {
            target: steel.records[0].id.clone(),
            kind: RelationshipKind::Equivalent,
            notes: None,
        });
        al.records.push(al_rev2);

        let mut catalog = MaterialCatalog::new();
        catalog.load_packs([steel, al])?;

        let steel_id = QualifiedId::new("org.mlrust.steels:en10025_2_s355j2_plate")?;
        let rels = catalog.relationships_for(&steel_id, None)?;
        assert_eq!(rels.len(), 1);
        assert_eq!(rels[0].target, target_id);
        assert_eq!(rels[0].kind, RelationshipKind::CrossReference);

        let al_id = QualifiedId::new("org.mlrust.aluminum:astm_b209_6061_t6_plate")?;
        assert!(matches!(
            catalog.relationships_for(&al_id, None),
            Err(CatalogError::AmbiguousMatch { count: 2, .. })
        ));
        let rev_2023 = RecordRevision::new("2023.1")?;
        let rev_rels = catalog.relationships_for(&al_id, Some(&rev_2023))?;
        assert_eq!(rev_rels.len(), 1);
        assert_eq!(rev_rels[0].kind, RelationshipKind::Equivalent);

        let missing_id = QualifiedId::new("org.mlrust.steels:missing")?;
        assert!(matches!(
            catalog.relationships_for(&missing_id, None),
            Err(CatalogError::MissingData { .. })
        ));

        // Precomputed search index matches normalized publisher, edition, and multi-whitespace queries.
        let hits = catalog.search(&CatalogSearchQuery {
            text: Some("  FE   510  d2 ".to_owned()),
            publisher: Some(" ml-rust ".to_owned()),
            edition: Some(" 2019 ".to_owned()),
            ..CatalogSearchQuery::default()
        });
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].record.id, steel_id);
        Ok(())
    }
}
