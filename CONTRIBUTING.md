# Contributing to matlr

Add new material designations, properties, and jurisdiction profiles through JSON data packs under `packs/`. Core Rust files stay untouched for standard catalog updates.

## Adding a Data Pack

Create a directory under `packs/<pack-slug>/` and place `pack.json` inside it. Each pack conforms to [matlr-pack.v1.schema.json](schemas/matlr-pack.v1.schema.json). `CatalogPack::load_json_file` and `MaterialCatalog::load_pack` read packs at runtime.

1. Pick a reverse-DNS `pack_id` and one or more non-overlapping `namespaces`.
2. Populate `manifest`, `evidence`, `extension_defs`, `jurisdictions`, and `records`.
3. Leave `manifest.digest` as `null` in source JSON, or compute it with `CatalogPack::compute_digest`.
4. Add a test in `tests/` calling `CatalogPack::load_json_file`, `validate`, and `MaterialCatalog::load_pack`.

## Namespaces and Identifiers

Every pack owns one or more reverse-DNS namespaces. Every record ID uses `<namespace>:<slug>`.

| Identifier | Syntax Rule | Example |
| --- | --- | --- |
| `pack_id` | Two or more dot-separated `[a-z0-9-]+` segments | `org.mlrust.matlr.international` |
| `namespace` | Reverse-DNS prefix unique across loaded packs | `org.mlrust.matlr.intl` |
| `id` (`QualifiedId`) | `<namespace>:<slug>` where `<slug>` starts with `[a-z0-9]` | `org.mlrust.matlr.intl:en10025_2_s355j2_plate` |
| `slug` | ASCII `[a-z0-9_-]+` with leading `[a-z0-9]` | `en10025_2_s355j2_plate` |

- **Namespace ownership**: One loaded pack owns a namespace prefix and all child prefixes beneath it.
- **Collision rule**: `MaterialCatalog::load_packs` rejects overlapping namespaces across packs with `CatalogError::NamespaceConflict`.
- **Distinct grades and forms**: Separate distinct alloys, tempers, and product forms into separate records instead of aliasing them.

## Four-Layer Versioning

Four independent version fields isolate schema format changes from pack releases, record revisions, and standard editions.

| Layer | Field | Format | Role |
| --- | --- | --- | --- |
| Schema version | `manifest.schema_version` | `{ "major": 1, "minor": 0 }` | Pack JSON format compatibility (`CURRENT_SCHEMA_VERSION`) |
| Pack release | `manifest.version` | `{ "major": u32, "minor": u32, "patch": u32, "pre": string \| null }` | Semantic release version of the data pack |
| Record revision | `records[].revision` | ASCII `[A-Za-z0-9._-]+` | Revision of one material record inside a pack |
| Standard edition | `standards[].edition` | Non-empty string or `null` | Edition year or suffix of the cited technical standard |

- **Pinning**: Callers pin a pack release version and SHA-256 `digest` inside `ProjectSnapshot`.
- **Upgrades**: Bump `manifest.version` when any record changes. Bump `records[].revision` when an underlying specification changes.

## Minimal Pack Template

Every struct field in `CatalogPack` is explicit in JSON. Set absent optional scalars to `null`. Set empty maps to `{}` and empty arrays to `[]`.

```json
{
  "manifest": {
    "pack_id": "com.example.matlr.sample",
    "schema_version": { "major": 1, "minor": 0 },
    "version": { "major": 0, "minor": 1, "patch": 0, "pre": null },
    "publisher": "Example Lab",
    "namespaces": ["com.example.matlr"],
    "jurisdictions": ["MY"],
    "locales": ["en", "ms-MY"],
    "default_locale": "en",
    "data_license": "CC0-1.0",
    "dependencies": [],
    "digest": null,
    "description": "Sample pack with localized labels and applicability bounds."
  },
  "evidence": {
    "ev_sample_datasheet": {
      "source_id": "example_datasheet_2026",
      "standard": {
        "organization": "Example Org",
        "code": "EX 100",
        "edition": "2026",
        "clause": "Table 2",
        "role": "Reference"
      },
      "basis": "MinimumGuaranteed",
      "redistribution": "StandardExcerpt",
      "sample_count": null,
      "test_method": null,
      "citation": "https://example.com/ex-100-datasheet.pdf#page=2",
      "notes": "Public producer datasheet reporting thickness-scoped yield strength."
    }
  },
  "extension_defs": {},
  "jurisdictions": {
    "MY": {
      "code": "MY",
      "name": "Malaysia (Standards Malaysia)",
      "preferred_basis": ["MinimumGuaranteed", "Nominal"],
      "required_standards": ["MS 146:2014"],
      "default_unit_system": "SI"
    }
  },
  "records": [
    {
      "id": "com.example.matlr:ex100_plate",
      "revision": "2026.1",
      "grade": "EX100",
      "category": "Metal",
      "form": "Plate",
      "lifecycle": "Indexed",
      "labels": {
        "default": "Example Steel EX100 Plate",
        "translations": {
          "en": "Example Steel EX100 Plate",
          "ms-MY": "Keluli Contoh EX100 Plat"
        }
      },
      "synonyms": {
        "default": ["EX100"],
        "translations": {
          "ms-MY": ["keluli contoh"]
        }
      },
      "standards": [
        {
          "organization": "Example Org",
          "code": "EX 100",
          "edition": "2026",
          "clause": "Table 2",
          "role": "Normative"
        }
      ],
      "relationships": [],
      "observations": [
        {
          "property": "YieldStrength",
          "basis": "MinimumGuaranteed",
          "value": {
            "Scalar": {
              "si_value": 355000000.0,
              "original_value": 355.0,
              "original_unit": "MPa",
              "precision_digits": 3
            }
          },
          "applicability": {
            "form": "Plate",
            "thickness_m": {
              "lower": { "Exclusive": 0.0 },
              "upper": { "Inclusive": 0.016 }
            },
            "diameter_m": null,
            "direction": null,
            "temperature_k": null,
            "pressure_pa": null,
            "moisture_fraction": null,
            "reference_age_days": null,
            "specimen_geometry": null,
            "heat_treatment": null,
            "manufacturing_process": null,
            "extra": {}
          },
          "evidence_id": "ev_sample_datasheet",
          "jurisdiction": "MY"
        }
      ],
      "extensions": {}
    }
  ]
}
```

### Localization Rules

- **BCP 47 tags**: Write keys such as `en` or `ms-MY`. Normalization folds case and `_` to `-` and rejects colliding keys.
- **Fallback chain**: `resolve_localized` checks requested subtags right to left, then `pack_default`, then `labels.default`, then `QualifiedId`.
- **Stable identity**: Localized display labels and search synonyms must never alter `id` or resolved numerical values.

### Custom Extensions

Declare pack-wide extension metadata in `extension_defs` and populate values in `records[].extensions`. `ExtensionValue` uses tagged variants (`"Null"`, `{ "Bool": true }`, `{ "Int": 1 }`, `{ "Float": 1.0 }`, `{ "String": "x" }`, `{ "Array": [] }`, `{ "Object": {} }`).

## Evidence, Locators, and Redistribution

Every numerical observation must trace to a named `EvidenceRecord` in `pack.evidence`.

- **Source locator**: Fill `standard` fields and `citation` with the exact public URL or document locator.
- **Unit provenance**: Store both `original_value` in `original_unit` and the matching coherent `si_value`. `UnitValue::validate` checks agreement within `1e-9`.
- **Restricted standards**: Never copy restricted numerical tables from ISO, CEN, ASTM, BSI, or Standards Malaysia.

| Lifecycle State | Redistribution Status | Value Rule | When to Use |
| --- | --- | --- | --- |
| `Indexed` | `Restricted` | Use `PropertyValue::Unknown` | Public preview or scope listing exists without permitted numerical tables |
| `SolverReady` | `StandardExcerpt` or `Open` | Provide validated scalar properties | Public datasheets or open sources supply all properties required by target solvers |
| `Generic` | `Open` | Provide reference scalars | Non-certified generic baseline material |
| `Deprecated` | Any | Set `superseded_by` and `reason` | Withdrawn or superseded standard grade |

## Adding a Jurisdiction Profile

Add regional code preferences under `jurisdictions` keyed by unique uppercase code (`EU`, `US`, `MY`).

1. Set `code` equal to the map key and add `code` to `manifest.jurisdictions`.
2. Order `preferred_basis` from highest priority to lowest (for example `["MinimumGuaranteed", "Nominal"]`).
3. List governing designations and national annexes in `required_standards`.
4. Set `default_unit_system` to `"SI"` or `"US_Customary"` (or `null` when neutral).

Loaded packs must not duplicate jurisdiction codes across a `MaterialCatalog`. Keep pack `dependencies` empty when a jurisdiction pack can stand alone.

## Local Checks and PR Checklist

Run these commands from the repository root before opening a pull request:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo nextest run --all-features
cargo test --doc --all-features
```

Check every item before submission:

- [ ] `pack.json` matches [matlr-pack.v1.schema.json](schemas/matlr-pack.v1.schema.json) with no omitted required fields.
- [ ] Every numerical value cites a permitted public or open source in `evidence` with matching `si_value` and `original_unit`.
- [ ] Unlicensed or paywalled standard entries stay `Indexed` with `Restricted` evidence and `Unknown` values.
- [ ] All nextest, doctest, Clippy, and `rustfmt` checks pass without `unwrap`, `expect`, or `panic`.
