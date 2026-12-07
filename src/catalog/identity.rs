//! Catalog record identity, versioning, lifecycle, standard references, and relationships.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::catalog::error::{CatalogError, CatalogResult};
use crate::solid::MaterialId;

/// Reverse-DNS qualified catalog material identifier (`<namespace>:<slug>`).
///
/// Example: `org.mlrust.matlr:en10025_2_s355j2_plate`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct QualifiedId(String);

impl QualifiedId {
    /// Parses and validates a qualified identifier from `<namespace>:<slug>`.
    pub fn new(raw: impl AsRef<str>) -> CatalogResult<Self> {
        let s = raw.as_ref();
        Self::validate_str(s)?;
        Ok(Self(s.to_owned()))
    }

    /// Constructs and validates a qualified identifier from separate namespace and slug parts.
    pub fn from_parts(namespace: &str, slug: &str) -> CatalogResult<Self> {
        let combined = format!("{namespace}:{slug}");
        Self::validate_str(&combined)?;
        Ok(Self(combined))
    }

    /// Validates that this identifier conforms to `<reverse-dns-namespace>:<slug>`.
    pub fn validate(&self) -> CatalogResult<()> {
        Self::validate_str(&self.0)
    }

    /// Validates a raw qualified identifier string without allocating on success.
    pub fn validate_str(s: &str) -> CatalogResult<()> {
        let Some((namespace, slug)) = s.split_once(':') else {
            return Err(CatalogError::InvalidQualifiedId {
                input: s.to_owned(),
                reason: "missing `:` separating namespace and slug".to_owned(),
            });
        };

        validate_namespace(s, namespace)?;

        MaterialId::validate_str(slug).map_err(|err| CatalogError::InvalidQualifiedId {
            input: s.to_owned(),
            reason: format!("invalid slug: {err}"),
        })?;

        Ok(())
    }

    /// Returns the reverse-DNS namespace prefix before `:`.
    pub fn namespace(&self) -> &str {
        self.0.split_once(':').map_or("", |(ns, _)| ns)
    }

    /// Returns the canonical material slug after `:`.
    pub fn slug(&self) -> &str {
        self.0.split_once(':').map_or("", |(_, slug)| slug)
    }

    /// Returns the full qualified identifier string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn validate_namespace(full_input: &str, namespace: &str) -> CatalogResult<()> {
    if namespace.is_empty() {
        return Err(CatalogError::InvalidQualifiedId {
            input: full_input.to_owned(),
            reason: "namespace must not be empty".to_owned(),
        });
    }
    if !namespace.contains('.') {
        return Err(CatalogError::InvalidQualifiedId {
            input: full_input.to_owned(),
            reason: "namespace must have at least two dot-separated segments".to_owned(),
        });
    }
    for segment in namespace.split('.') {
        if segment.is_empty() {
            return Err(CatalogError::InvalidQualifiedId {
                input: full_input.to_owned(),
                reason: "namespace contains an empty dot-separated segment".to_owned(),
            });
        }
        if !segment
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(CatalogError::InvalidQualifiedId {
                input: full_input.to_owned(),
                reason: format!("namespace segment `{segment}` must match `[a-z0-9-]+`"),
            });
        }
    }
    Ok(())
}

impl fmt::Display for QualifiedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for QualifiedId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for QualifiedId {
    type Error = CatalogError;

    fn try_from(value: &str) -> CatalogResult<Self> {
        Self::new(value)
    }
}

impl TryFrom<String> for QualifiedId {
    type Error = CatalogError;

    fn try_from(value: String) -> CatalogResult<Self> {
        Self::validate_str(&value)?;
        Ok(Self(value))
    }
}

impl FromStr for QualifiedId {
    type Err = CatalogError;

    fn from_str(s: &str) -> CatalogResult<Self> {
        Self::new(s)
    }
}

/// Revision identifier for a catalog record (non-empty ASCII `[a-zA-Z0-9._-]+`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecordRevision(String);

impl RecordRevision {
    /// Creates and validates a record revision string.
    pub fn new(raw: impl AsRef<str>) -> CatalogResult<Self> {
        let s = raw.as_ref();
        Self::validate_str(s)?;
        Ok(Self(s.to_owned()))
    }

    /// Validates that this revision obeys `[a-zA-Z0-9._-]+`.
    pub fn validate(&self) -> CatalogResult<()> {
        Self::validate_str(&self.0)
    }

    /// Validates a raw revision string.
    pub fn validate_str(s: &str) -> CatalogResult<()> {
        if s.is_empty() {
            return Err(CatalogError::InvalidVersion {
                input: s.to_owned(),
                reason: "record revision must not be empty".to_owned(),
            });
        }
        if !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
        {
            return Err(CatalogError::InvalidVersion {
                input: s.to_owned(),
                reason: "record revision must match ASCII `[a-zA-Z0-9._-]+`".to_owned(),
            });
        }
        Ok(())
    }

    /// Returns the revision string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RecordRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for RecordRevision {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for RecordRevision {
    type Error = CatalogError;

    fn try_from(value: &str) -> CatalogResult<Self> {
        Self::new(value)
    }
}

impl TryFrom<String> for RecordRevision {
    type Error = CatalogError;

    fn try_from(value: String) -> CatalogResult<Self> {
        Self::validate_str(&value)?;
        Ok(Self(value))
    }
}

impl FromStr for RecordRevision {
    type Err = CatalogError;

    fn from_str(s: &str) -> CatalogResult<Self> {
        Self::new(s)
    }
}

/// Catalog schema version (`major.minor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SchemaVersion {
    /// Breaking schema major version.
    pub major: u16,
    /// Backwards-compatible additive schema minor version.
    pub minor: u16,
}

impl SchemaVersion {
    /// Constructs a `SchemaVersion`.
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }

    /// Parses a schema version formatted as `major.minor`.
    pub fn parse(s: &str) -> CatalogResult<Self> {
        let Some((maj_str, min_str)) = s.split_once('.') else {
            return Err(CatalogError::InvalidVersion {
                input: s.to_owned(),
                reason: "schema version must be formatted as `major.minor`".to_owned(),
            });
        };
        if maj_str.is_empty()
            || min_str.is_empty()
            || !maj_str.bytes().all(|b| b.is_ascii_digit())
            || !min_str.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(CatalogError::InvalidVersion {
                input: s.to_owned(),
                reason: "schema major and minor components must be unsigned integers".to_owned(),
            });
        }
        let major = maj_str
            .parse::<u16>()
            .map_err(|err| CatalogError::InvalidVersion {
                input: s.to_owned(),
                reason: format!("invalid major version: {err}"),
            })?;
        let minor = min_str
            .parse::<u16>()
            .map_err(|err| CatalogError::InvalidVersion {
                input: s.to_owned(),
                reason: format!("invalid minor version: {err}"),
            })?;
        Ok(Self { major, minor })
    }

    /// Returns `true` when `self` has the same `major` version as `supported` and `self.minor <= supported.minor`.
    pub const fn is_compatible_with(&self, supported: Self) -> bool {
        self.major == supported.major && self.minor <= supported.minor
    }
}

impl fmt::Display for SchemaVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl FromStr for SchemaVersion {
    type Err = CatalogError;

    fn from_str(s: &str) -> CatalogResult<Self> {
        Self::parse(s)
    }
}

/// Semantic version for a catalog pack release (`major.minor.patch[-pre]`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PackReleaseVersion {
    /// Major release number.
    pub major: u32,
    /// Minor release number.
    pub minor: u32,
    /// Patch release number.
    pub patch: u32,
    /// Optional SemVer pre-release label (e.g. `alpha.1`, `rc.2`).
    pub pre: Option<String>,
}

impl PackReleaseVersion {
    /// Creates and validates a `PackReleaseVersion`.
    pub fn new(major: u32, minor: u32, patch: u32, pre: Option<String>) -> CatalogResult<Self> {
        let ver = Self {
            major,
            minor,
            patch,
            pre,
        };
        ver.validate()?;
        Ok(ver)
    }

    /// Parses a SemVer string (`major.minor.patch` or `major.minor.patch-pre`).
    pub fn parse(s: &str) -> CatalogResult<Self> {
        let (core, pre_str) = match s.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (s, None),
        };
        let mut parts = core.split('.');
        let (Some(maj_str), Some(min_str), Some(pat_str), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(CatalogError::InvalidVersion {
                input: s.to_owned(),
                reason: "pack release version must have `major.minor.patch`".to_owned(),
            });
        };
        let major = parse_u32_component(s, maj_str, "major")?;
        let minor = parse_u32_component(s, min_str, "minor")?;
        let patch = parse_u32_component(s, pat_str, "patch")?;
        let ver = Self {
            major,
            minor,
            patch,
            pre: pre_str.map(str::to_owned),
        };
        ver.validate()?;
        Ok(ver)
    }

    /// Validates pre-release identifier syntax when present.
    pub fn validate(&self) -> CatalogResult<()> {
        if let Some(ref pre) = self.pre {
            if pre.is_empty() {
                return Err(CatalogError::InvalidVersion {
                    input: self.to_string(),
                    reason: "pre-release label must not be empty".to_owned(),
                });
            }
            for seg in pre.split('.') {
                if seg.is_empty() {
                    return Err(CatalogError::InvalidVersion {
                        input: self.to_string(),
                        reason: "pre-release contains an empty dot-separated segment".to_owned(),
                    });
                }
                if !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                    return Err(CatalogError::InvalidVersion {
                        input: self.to_string(),
                        reason: format!("pre-release segment `{seg}` contains invalid characters"),
                    });
                }
                if seg.len() > 1 && seg.starts_with('0') && seg.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err(CatalogError::InvalidVersion {
                        input: self.to_string(),
                        reason: format!(
                            "numeric pre-release segment `{seg}` must not have leading zeros"
                        ),
                    });
                }
            }
        }
        Ok(())
    }
}

fn parse_u32_component(full: &str, part: &str, label: &str) -> CatalogResult<u32> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CatalogError::InvalidVersion {
            input: full.to_owned(),
            reason: format!("{label} component `{part}` must be an unsigned integer"),
        });
    }
    if part.len() > 1 && part.starts_with('0') {
        return Err(CatalogError::InvalidVersion {
            input: full.to_owned(),
            reason: format!("{label} component `{part}` must not have leading zeros"),
        });
    }
    part.parse::<u32>()
        .map_err(|err| CatalogError::InvalidVersion {
            input: full.to_owned(),
            reason: format!("invalid {label} component: {err}"),
        })
}

impl fmt::Display for PackReleaseVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.pre {
            Some(pre) => write!(f, "{}.{}.{}-{pre}", self.major, self.minor, self.patch),
            None => write!(f, "{}.{}.{}", self.major, self.minor, self.patch),
        }
    }
}

impl PartialOrd for PackReleaseVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PackReleaseVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| compare_prerelease(self.pre.as_deref(), other.pre.as_deref()))
    }
}

fn compare_prerelease(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(pa), Some(pb)) => {
            let mut ia = pa.split('.');
            let mut ib = pb.split('.');
            loop {
                match (ia.next(), ib.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(sa), Some(sb)) => {
                        let ord = compare_pre_segment(sa, sb);
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

fn compare_pre_segment(a: &str, b: &str) -> Ordering {
    let a_num = !a.is_empty() && a.bytes().all(|c| c.is_ascii_digit());
    let b_num = !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit());
    match (a_num, b_num) {
        (true, true) => {
            let ta = a.trim_start_matches('0');
            let tb = b.trim_start_matches('0');
            ta.len()
                .cmp(&tb.len())
                .then_with(|| ta.cmp(tb))
                .then_with(|| a.cmp(b))
        }
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => a.cmp(b),
    }
}

impl FromStr for PackReleaseVersion {
    type Err = CatalogError;

    fn from_str(s: &str) -> CatalogResult<Self> {
        Self::parse(s)
    }
}

/// Physical product form or semi-finished geometry of a cataloged material.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ProductForm {
    /// Hot- or cold-rolled flat plate.
    Plate,
    /// Thin rolled sheet or strip.
    Sheet,
    /// Solid round, square, hex, or flat bar.
    Bar,
    /// Wire rod or drawn rod.
    Rod,
    /// Seamless or welded structural/mechanical tube.
    Tube,
    /// Line or process pipe.
    Pipe,
    /// Rolled or built-up structural section (e.g. I-beam, channel, angle).
    Section,
    /// Open- or closed-die forging.
    Forging,
    /// Sand, investment, or die casting.
    Casting,
    /// Extruded profile.
    Extrusion,
    /// Drawn wire.
    Wire,
    /// Metal, ceramic, or polymer powder feedstock.
    Powder,
    /// Additive manufacturing filament.
    Filament,
    /// Molded or extruded pellet feedstock.
    Pellet,
    /// Cast-in-place or precast structural concrete / mortar.
    MoldedOrCast,
    /// Sawn or engineered timber member.
    TimberMember,
    /// Bulk liquid fluid.
    Liquid,
    /// Bulk gaseous fluid.
    Gas,
    /// Generic bulk or unspecified solid form.
    Bulk,
    /// Domain-specific custom product form.
    Custom(String),
}

impl ProductForm {
    /// Validates that `ProductForm::Custom` is non-empty and not whitespace-only.
    pub fn validate(&self) -> CatalogResult<()> {
        if let Self::Custom(name) = self
            && name.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "ProductForm::Custom".to_owned(),
            });
        }
        Ok(())
    }
}

/// Publication and solver-readiness lifecycle state of a catalog record.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LifecycleState {
    /// Generic reference material; not tied to a single code-certified delivery condition.
    Generic,
    /// Indexed for discovery and cross-referencing, not yet populated for direct simulation.
    Indexed,
    /// Complete validated parameter set ready for engineering solvers.
    SolverReady,
    /// Superseded or withdrawn record that should not be selected for new designs.
    Deprecated {
        /// Optional replacement record identifier.
        superseded_by: Option<QualifiedId>,
        /// Reason for deprecation.
        reason: String,
    },
}

impl LifecycleState {
    /// Validates lifecycle metadata, including replacement IDs and deprecation reasons.
    pub fn validate(&self) -> CatalogResult<()> {
        if let Self::Deprecated {
            superseded_by,
            reason,
        } = self
        {
            if let Some(id) = superseded_by {
                id.validate()?;
            }
            if reason.trim().is_empty() {
                return Err(CatalogError::MissingData {
                    item: "LifecycleState::Deprecated.reason".to_owned(),
                });
            }
        }
        Ok(())
    }
}

/// Role a technical standard plays in defining or testing a catalog record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StandardRole {
    /// Normative specification defining mandatory property limits.
    Normative,
    /// Informative guidance or non-mandatory design annex.
    Informative,
    /// Standard assigning the material grade or designation name.
    Designation,
    /// Standard defining the experimental test method.
    TestMethod,
    /// Safety, regulatory, or environmental compliance standard.
    Safety,
    /// General supporting reference.
    Reference,
}

/// Reference to an engineering standard, specification, or code clause.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct StandardRef {
    /// Standards body (e.g. `CEN`, `ASTM`, `ISO`, `ACI`, `MMPDS`).
    pub organization: String,
    /// Standard code identifier (e.g. `EN 10025-2`, `ASTM A36`).
    pub code: String,
    /// Optional publication year or edition (e.g. `2019`).
    pub edition: Option<String>,
    /// Optional section, table, or clause reference (e.g. `Table 7`).
    pub clause: Option<String>,
    /// Role of this standard reference.
    pub role: StandardRole,
}

impl StandardRef {
    /// Validates that required standard organization and code fields are non-empty.
    pub fn validate(&self) -> CatalogResult<()> {
        if self.organization.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "StandardRef.organization".to_owned(),
            });
        }
        if self.code.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "StandardRef.code".to_owned(),
            });
        }
        if let Some(ref edition) = self.edition
            && edition.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "StandardRef.edition".to_owned(),
            });
        }
        if let Some(ref clause) = self.clause
            && clause.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "StandardRef.clause".to_owned(),
            });
        }
        Ok(())
    }
}

/// Semantic relationship between two catalog material designations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RelationshipKind {
    /// Direct standard-to-standard equivalent designation.
    Equivalent,
    /// Close engineering substitute with minor chemistry or property tolerances.
    NearEquivalent,
    /// This record replaces the target record.
    Supersedes,
    /// This record is replaced by the target record.
    SupersededBy,
    /// Derived from or calibrated against the target record.
    DerivedFrom,
    /// Delivery-condition or product-form variant of the target base grade.
    VariantOf,
    /// General cross-reference without equivalence claim.
    CrossReference,
}

/// Directed cross-reference from a material record to a related designation.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DesignationRelationship {
    /// Target qualified material identifier.
    pub target: QualifiedId,
    /// Relationship semantics.
    pub kind: RelationshipKind,
    /// Optional engineering notes explaining equivalence caveats.
    pub notes: Option<String>,
}

impl DesignationRelationship {
    /// Validates the target qualified identifier and optional notes.
    pub fn validate(&self) -> CatalogResult<()> {
        self.target.validate()?;
        if let Some(ref notes) = self.notes
            && notes.trim().is_empty()
        {
            return Err(CatalogError::MissingData {
                item: "DesignationRelationship.notes".to_owned(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualified_id_validates_namespace_and_slug() -> Result<(), Box<dyn std::error::Error>> {
        let qid = QualifiedId::new("org.mlrust.matlr:en10025_2_s355j2_plate")?;
        assert_eq!(qid.namespace(), "org.mlrust.matlr");
        assert_eq!(qid.slug(), "en10025_2_s355j2_plate");
        assert_eq!(qid.to_string(), "org.mlrust.matlr:en10025_2_s355j2_plate");
        qid.validate()?;

        assert!(matches!(
            QualifiedId::new("single_segment:steel"),
            Err(CatalogError::InvalidQualifiedId { .. })
        ));
        assert!(matches!(
            QualifiedId::new("org.Upper.matlr:steel"),
            Err(CatalogError::InvalidQualifiedId { .. })
        ));
        assert!(matches!(
            QualifiedId::new("org..matlr:steel"),
            Err(CatalogError::InvalidQualifiedId { .. })
        ));
        assert!(matches!(
            QualifiedId::new("org.mlrust.matlr:BadSlug"),
            Err(CatalogError::InvalidQualifiedId { .. })
        ));
        assert!(matches!(
            QualifiedId::new("no_colon"),
            Err(CatalogError::InvalidQualifiedId { .. })
        ));
        assert!(matches!(
            QualifiedId::new("org.mlrust.matlr:extra:colon"),
            Err(CatalogError::InvalidQualifiedId { .. })
        ));
        Ok(())
    }

    #[test]
    fn record_revision_and_schema_version() -> Result<(), Box<dyn std::error::Error>> {
        let rev = RecordRevision::new("rev-2026.01_a")?;
        assert_eq!(rev.as_str(), "rev-2026.01_a");
        assert!(matches!(
            RecordRevision::new(""),
            Err(CatalogError::InvalidVersion { .. })
        ));
        assert!(matches!(
            RecordRevision::new("bad space"),
            Err(CatalogError::InvalidVersion { .. })
        ));

        let v1_0 = SchemaVersion::parse("1.0")?;
        let v1_2 = SchemaVersion::new(1, 2);
        let v1_3 = SchemaVersion::parse("1.3")?;
        let v2_0 = SchemaVersion::parse("2.0")?;
        assert_eq!(v1_0.to_string(), "1.0");
        assert!(v1_0.is_compatible_with(v1_2));
        assert!(v1_2.is_compatible_with(v1_2));
        assert!(!v1_3.is_compatible_with(v1_2));
        assert!(!v2_0.is_compatible_with(v1_2));
        assert!(matches!(
            SchemaVersion::parse("1"),
            Err(CatalogError::InvalidVersion { .. })
        ));
        assert!(matches!(
            SchemaVersion::parse("1.+2"),
            Err(CatalogError::InvalidVersion { .. })
        ));
        Ok(())
    }

    #[test]
    fn pack_release_version_ordering() -> Result<(), Box<dyn std::error::Error>> {
        let alpha1 = PackReleaseVersion::parse("1.0.0-alpha.1")?;
        let alpha_beta = PackReleaseVersion::parse("1.0.0-alpha.beta")?;
        let beta2 = PackReleaseVersion::parse("1.0.0-beta.2")?;
        let beta11 = PackReleaseVersion::parse("1.0.0-beta.11")?;
        let rc1 = PackReleaseVersion::parse("1.0.0-rc.1")?;
        let rel = PackReleaseVersion::parse("1.0.0")?;

        assert!(alpha1 < alpha_beta);
        assert!(alpha_beta < beta2);
        assert!(beta2 < beta11);
        assert!(beta11 < rc1);
        assert!(rc1 < rel);
        assert_eq!(alpha1.to_string(), "1.0.0-alpha.1");
        assert_eq!(rel.to_string(), "1.0.0");
        assert!(matches!(
            PackReleaseVersion::parse("1.0.0-01"),
            Err(CatalogError::InvalidVersion { .. })
        ));
        Ok(())
    }

    #[test]
    fn lifecycle_and_standard_validation() -> Result<(), Box<dyn std::error::Error>> {
        let dep = LifecycleState::Deprecated {
            superseded_by: Some(QualifiedId::new("org.mlrust.matlr:en10025_2_s355j2_plate")?),
            reason: "Replaced by 2019 edition".to_owned(),
        };
        dep.validate()?;

        let bad_dep = LifecycleState::Deprecated {
            superseded_by: None,
            reason: "   ".to_owned(),
        };
        assert!(matches!(
            bad_dep.validate(),
            Err(CatalogError::MissingData { .. })
        ));

        let std_ref = StandardRef {
            organization: "CEN".to_owned(),
            code: "EN 10025-2".to_owned(),
            edition: Some("2019".to_owned()),
            clause: Some("Table 7".to_owned()),
            role: StandardRole::Normative,
        };
        std_ref.validate()?;
        Ok(())
    }

    #[test]
    fn product_form_validation_rejects_blank_custom() -> Result<(), Box<dyn std::error::Error>> {
        ProductForm::Plate.validate()?;
        ProductForm::Custom("LaminatePanel".to_owned()).validate()?;
        assert!(matches!(
            ProductForm::Custom(String::new()).validate(),
            Err(CatalogError::MissingData { .. })
        ));
        assert!(matches!(
            ProductForm::Custom("  \t\n ".to_owned()).validate(),
            Err(CatalogError::MissingData { .. })
        ));
        Ok(())
    }
}
