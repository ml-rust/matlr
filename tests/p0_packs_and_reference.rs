//! Integration tests loading real P0 catalog packs and checking all standards reference cases.

#![cfg(feature = "json")]

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

use matlr::MaterialCategory;
use matlr::catalog::{
    Applicability, CURRENT_SCHEMA_VERSION, CatalogError, CatalogPack, CatalogRecord,
    CatalogSearchQuery, Dimension, EvidenceRecord, ExtensionPropertyDef, ExtensionValue,
    LifecycleState, LocalizedTerms, LocalizedText, MaterialCatalog, PackDiffKind, PackManifest,
    PackReleaseVersion, ProductForm, ProjectSnapshot, PropertyDiffKind, PropertyObservation,
    PropertyValue, QualifiedId, QuantityKind, QueryContext, ReadinessProfile, RecordRevision,
    RedistributionStatus, StandardRef, StandardRole, UnitSpec, UnitValue, ValueBasis,
    evaluate_profile, resolve_linear_isotropic_fea_with_mass,
};

type TestResult = Result<(), Box<dyn Error>>;

fn pack_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

fn load_real_packs() -> Result<(CatalogPack, CatalogPack), Box<dyn Error>> {
    let intl = CatalogPack::load_json_file(pack_path("packs/international-p0/pack.json"))?;
    let my = CatalogPack::load_json_file(pack_path("packs/malaysia-p0/pack.json"))?;
    intl.validate()?;
    my.validate()?;
    Ok((intl, my))
}

fn load_real_catalog() -> Result<MaterialCatalog, Box<dyn Error>> {
    let (intl, my) = load_real_packs()?;
    let mut catalog = MaterialCatalog::new();
    catalog.load_packs([intl, my])?;
    Ok(catalog)
}

fn expect_scalar_si(value: &PropertyValue, expected_si: f64, tol: f64) -> TestResult {
    match value {
        PropertyValue::Scalar(uv) => {
            if (uv.si_value - expected_si).abs() >= tol {
                return Err(format!(
                    "scalar mismatch: got {} SI, expected {expected_si} SI (tol {tol})",
                    uv.si_value
                )
                .into());
            }
            Ok(())
        }
        other => Err(format!("expected Scalar({expected_si}), got {other:?}").into()),
    }
}

#[test]
fn real_p0_packs_load_validate_digest_and_permutation_determinism() -> TestResult {
    let (intl, my) = load_real_packs()?;

    assert_eq!(intl.manifest.pack_id, "org.mlrust.matlr.intl-p0");
    assert_eq!(intl.manifest.namespaces, vec!["org.mlrust.matlr.intl"]);
    assert_eq!(intl.manifest.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(
        intl.manifest.version,
        PackReleaseVersion::new(0, 1, 0, None)?
    );
    assert_eq!(intl.manifest.data_license, "CC0-1.0");
    assert_eq!(intl.manifest.digest, None);
    assert_eq!(intl.records.len(), 27);

    assert_eq!(my.manifest.pack_id, "org.mlrust.matlr.my-p0");
    assert_eq!(my.manifest.namespaces, vec!["org.mlrust.matlr.my"]);
    assert_eq!(my.manifest.jurisdictions, vec!["MY"]);
    assert_eq!(my.manifest.locales, vec!["en", "ms-MY"]);
    assert_eq!(my.manifest.data_license, "CC0-1.0");
    assert_eq!(my.manifest.digest, None);
    assert_eq!(my.records.len(), 4);

    let intl_digest = intl.compute_digest()?;
    let my_digest = my.compute_digest()?;
    assert!(intl_digest.starts_with("sha256:"));
    assert_eq!(intl_digest.len(), 71);
    assert!(my_digest.starts_with("sha256:"));
    assert_eq!(my_digest.len(), 71);
    assert_ne!(intl_digest, my_digest);

    let mut intl_with_digest = intl.clone();
    intl_with_digest.manifest.digest = Some(intl_digest.clone());
    intl_with_digest.validate()?;

    let mut cat_intl_first = MaterialCatalog::new();
    cat_intl_first.load_packs([intl.clone(), my.clone()])?;

    let mut cat_my_first = MaterialCatalog::new();
    cat_my_first.load_packs([my, intl])?;

    assert_eq!(cat_intl_first, cat_my_first);
    assert_eq!(cat_intl_first.records().len(), 31);
    assert_eq!(cat_intl_first.records(), cat_my_first.records());
    assert_eq!(
        cat_intl_first.search(&CatalogSearchQuery::default()),
        cat_my_first.search(&CatalogSearchQuery::default())
    );
    assert_eq!(
        cat_intl_first.pack_digest("org.mlrust.matlr.intl-p0"),
        Some(intl_digest.as_str())
    );
    assert_eq!(
        cat_intl_first.pack_digest("org.mlrust.matlr.my-p0"),
        Some(my_digest.as_str())
    );

    let s355j2_id = QualifiedId::new("org.mlrust.matlr.intl:en10025_2_s355j2_plate")?;
    let ctx_16 = QueryContext {
        form: Some(ProductForm::Plate),
        thickness_m: Some(0.016),
        ..QueryContext::default()
    };
    assert_eq!(
        cat_intl_first.resolve_property(
            &s355j2_id,
            None,
            &QuantityKind::YieldStrength,
            &ctx_16,
            None,
            None
        )?,
        cat_my_first.resolve_property(
            &s355j2_id,
            None,
            &QuantityKind::YieldStrength,
            &ctx_16,
            None,
            None
        )?
    );

    Ok(())
}

#[test]
fn reference_s355j2_plate_thickness_boundaries_and_indexed_steels() -> TestResult {
    let catalog = load_real_catalog()?;

    let s355j2_id = QualifiedId::new("org.mlrust.matlr.intl:en10025_2_s355j2_plate")?;

    let ctx_16 = QueryContext {
        form: Some(ProductForm::Plate),
        thickness_m: Some(0.016),
        ..QueryContext::default()
    };
    let res_16 = catalog.resolve_property(
        &s355j2_id,
        None,
        &QuantityKind::YieldStrength,
        &ctx_16,
        None,
        None,
    )?;
    assert_eq!(res_16.basis, ValueBasis::MinimumGuaranteed);
    assert_eq!(
        res_16.evidence.redistribution,
        RedistributionStatus::StandardExcerpt
    );
    expect_scalar_si(&res_16.value, 355.0e6, 1e-3)?;

    let ctx_16_1 = QueryContext {
        form: Some(ProductForm::Plate),
        thickness_m: Some(0.0161),
        ..QueryContext::default()
    };
    let res_16_1 = catalog.resolve_property(
        &s355j2_id,
        None,
        &QuantityKind::YieldStrength,
        &ctx_16_1,
        None,
        None,
    )?;
    assert_eq!(res_16_1.basis, ValueBasis::MinimumGuaranteed);
    expect_scalar_si(&res_16_1.value, 345.0e6, 1e-3)?;

    let ctx_40 = QueryContext {
        form: Some(ProductForm::Plate),
        thickness_m: Some(0.040),
        ..QueryContext::default()
    };
    let res_40 = catalog.resolve_property(
        &s355j2_id,
        None,
        &QuantityKind::YieldStrength,
        &ctx_40,
        None,
        None,
    )?;
    expect_scalar_si(&res_40.value, 345.0e6, 1e-3)?;

    let ctx_missing = QueryContext {
        form: Some(ProductForm::Plate),
        ..QueryContext::default()
    };
    let missing_res = catalog.resolve_property(
        &s355j2_id,
        None,
        &QuantityKind::YieldStrength,
        &ctx_missing,
        None,
        None,
    );
    assert!(matches!(
        missing_res,
        Err(CatalogError::MissingContext { ref fields })
            if fields.len() == 1 && fields[0] == "thickness_m"
    ));

    let ctx_extrusion = QueryContext {
        form: Some(ProductForm::Extrusion),
        thickness_m: Some(0.016),
        ..QueryContext::default()
    };
    assert!(matches!(
        catalog.resolve_property(
            &s355j2_id,
            None,
            &QuantityKind::YieldStrength,
            &ctx_extrusion,
            None,
            None
        ),
        Err(CatalogError::UnsupportedCondition { .. })
    ));

    let a36_id = QualifiedId::new("org.mlrust.matlr.intl:astm_a36_plate")?;
    let a36_record = catalog.get_unique(&a36_id)?;
    assert_eq!(a36_record.lifecycle, LifecycleState::Indexed);
    let a36_yield = catalog.resolve_property(
        &a36_id,
        None,
        &QuantityKind::YieldStrength,
        &ctx_missing,
        None,
        None,
    )?;
    assert!(a36_yield.value.is_unknown());
    assert_eq!(
        a36_yield.evidence.redistribution,
        RedistributionStatus::Restricted
    );
    let a36_report = evaluate_profile(
        &catalog,
        &a36_id,
        None,
        ReadinessProfile::LinearIsotropicFeaWithMass,
        &ctx_missing,
        None,
        None,
    )?;
    assert!(!a36_report.ready);

    Ok(())
}

#[test]
fn reference_concrete_c30_37_cylinder_vs_cube_and_classes() -> TestResult {
    let catalog = load_real_catalog()?;

    for slug in [
        "concrete_class_c20_25",
        "concrete_class_c25_30",
        "concrete_class_c30_37",
        "concrete_class_c35_45",
        "concrete_class_c40_50",
        "concrete_class_c45_55",
        "concrete_class_c50_60",
    ] {
        let id = QualifiedId::from_parts("org.mlrust.matlr.intl", slug)?;
        let rec = catalog.get_unique(&id)?;
        assert_eq!(rec.category, MaterialCategory::AecBim);
        assert_eq!(rec.form, ProductForm::MoldedOrCast);
        assert_eq!(rec.lifecycle, LifecycleState::Indexed);
    }

    let c30_id = QualifiedId::new("org.mlrust.matlr.intl:concrete_class_c30_37")?;
    let ctx = QueryContext {
        form: Some(ProductForm::MoldedOrCast),
        ..QueryContext::default()
    };

    let cyl = catalog.resolve_property(
        &c30_id,
        None,
        &QuantityKind::CompressiveStrengthCylinder,
        &ctx,
        None,
        None,
    )?;
    let cube = catalog.resolve_property(
        &c30_id,
        None,
        &QuantityKind::CompressiveStrengthCube,
        &ctx,
        None,
        None,
    )?;

    assert_eq!(cyl.basis, ValueBasis::MinimumGuaranteed);
    assert_eq!(cube.basis, ValueBasis::MinimumGuaranteed);
    expect_scalar_si(&cyl.value, 30.0e6, 1e-3)?;
    expect_scalar_si(&cube.value, 37.0e6, 1e-3)?;
    assert_ne!(cyl.property, cube.property);

    Ok(())
}

#[test]
fn reference_stainless_316_vs_316l_and_aluminium_b209_vs_b221() -> TestResult {
    let catalog = load_real_catalog()?;

    let hits_316 = catalog.search(&CatalogSearchQuery {
        text: Some("316".to_owned()),
        ..CatalogSearchQuery::default()
    });
    assert_eq!(hits_316.len(), 4);

    let hit_ids: Vec<&str> = hits_316.iter().map(|h| h.record.id.as_str()).collect();
    assert!(hit_ids.contains(&"org.mlrust.matlr.intl:astm_a240_316_plate"));
    assert!(hit_ids.contains(&"org.mlrust.matlr.intl:astm_a240_316_sheet"));
    assert!(hit_ids.contains(&"org.mlrust.matlr.intl:astm_a240_316l_plate"));
    assert!(hit_ids.contains(&"org.mlrust.matlr.intl:astm_a240_316l_sheet"));

    let plate_316_id = QualifiedId::new("org.mlrust.matlr.intl:astm_a240_316_plate")?;
    let plate_316l_id = QualifiedId::new("org.mlrust.matlr.intl:astm_a240_316l_plate")?;
    let plate_316 = catalog.get_unique(&plate_316_id)?;
    let plate_316l = catalog.get_unique(&plate_316l_id)?;
    assert_eq!(plate_316.grade, "316");
    assert_eq!(plate_316l.grade, "316L");
    assert_ne!(plate_316.id, plate_316l.id);

    let b209_sheet_id = QualifiedId::new("org.mlrust.matlr.intl:astm_b209_6061_t6_sheet")?;
    let b209_plate_id = QualifiedId::new("org.mlrust.matlr.intl:astm_b209_6061_t6_plate")?;
    let b221_ext_id = QualifiedId::new("org.mlrust.matlr.intl:astm_b221_6061_t6_extrusion")?;

    let b209_sheet = catalog.get_unique(&b209_sheet_id)?;
    let b209_plate = catalog.get_unique(&b209_plate_id)?;
    let b221_ext = catalog.get_unique(&b221_ext_id)?;
    assert_eq!(b209_sheet.form, ProductForm::Sheet);
    assert_eq!(b209_plate.form, ProductForm::Plate);
    assert_eq!(b221_ext.form, ProductForm::Extrusion);

    let ctx_plate = QueryContext {
        form: Some(ProductForm::Plate),
        ..QueryContext::default()
    };
    assert!(matches!(
        catalog.resolve_property(
            &b221_ext_id,
            None,
            &QuantityKind::ElasticModulus,
            &ctx_plate,
            None,
            None
        ),
        Err(CatalogError::UnsupportedCondition { .. })
    ));
    let plate_fea_res = resolve_linear_isotropic_fea_with_mass(
        &catalog,
        &b221_ext_id,
        None,
        &ctx_plate,
        None,
        None,
    );
    assert!(matches!(
        plate_fea_res,
        Err(CatalogError::UnsupportedCondition { .. })
    ));

    let ctx_extrusion = QueryContext {
        form: Some(ProductForm::Extrusion),
        ..QueryContext::default()
    };
    let ext_fea = resolve_linear_isotropic_fea_with_mass(
        &catalog,
        &b221_ext_id,
        None,
        &ctx_extrusion,
        None,
        None,
    )?;
    assert!((ext_fea.e_pa - 68.9e9).abs() < 1.0);
    assert!((ext_fea.density_kg_m3 - 2_700.0).abs() < 1e-6);
    assert!((ext_fea.nu - 0.33).abs() < 1e-12);
    ext_fea.elastic.validate_positive_definite()?;

    Ok(())
}

#[test]
fn malaysia_localization_and_synthetic_custom_pack_round_trip() -> TestResult {
    let (intl, my) = load_real_packs()?;

    let custom_evidence = BTreeMap::from([(
        "ev_sampe_coupon".to_owned(),
        EvidenceRecord {
            source_id: "sampe_custom_coupon_01".to_owned(),
            standard: Some(StandardRef {
                organization: "SAMPE-TEST".to_owned(),
                code: "SAMPE-COMP-101".to_owned(),
                edition: Some("2025".to_owned()),
                clause: Some("Section 4".to_owned()),
                role: StandardRole::Normative,
            }),
            basis: ValueBasis::Mean,
            redistribution: RedistributionStatus::Open,
            sample_count: Some(6),
            test_method: Some("Coupon Tension".to_owned()),
            citation: Some("https://example.com/sampe-comp-101".to_owned()),
            notes: Some("Synthetic fixture pack for custom authority and extensions".to_owned()),
        },
    )]);

    let ext_defs = BTreeMap::from([(
        "com.example.composites.cure_schedule".to_owned(),
        ExtensionPropertyDef {
            key: "com.example.composites.cure_schedule".to_owned(),
            label: LocalizedText {
                default: "Autoclave Cure Schedule".to_owned(),
                translations: BTreeMap::new(),
            },
            dimension: Some(Dimension::TEMPERATURE),
            description: Some("Cure dwell temperature and ramp metadata".to_owned()),
            required: true,
        },
    )]);

    let cure_obj = BTreeMap::from([
        ("dwell_k".to_owned(), ExtensionValue::Float(453.15)),
        ("dwell_minutes".to_owned(), ExtensionValue::Int(120)),
        ("autoclave".to_owned(), ExtensionValue::Bool(true)),
        (
            "stages".to_owned(),
            ExtensionValue::Array(vec![
                ExtensionValue::String("ramp".to_owned()),
                ExtensionValue::String("hold".to_owned()),
            ]),
        ),
        ("remark".to_owned(), ExtensionValue::Null),
    ]);

    let record_extensions = BTreeMap::from([(
        "com.example.composites.cure_schedule".to_owned(),
        ExtensionValue::Object(cure_obj),
    )]);

    let gpa = UnitSpec::from_symbol("GPa")?;
    let custom_id = QualifiedId::new("com.example.composites:cfrp_quasi_iso_laminate")?;
    let custom_record = CatalogRecord {
        id: custom_id.clone(),
        revision: RecordRevision::new("2025.1")?,
        grade: "CFRP-QI-12".to_owned(),
        category: MaterialCategory::Composite,
        form: ProductForm::Custom("LaminatePanel".to_owned()),
        lifecycle: LifecycleState::Indexed,
        labels: LocalizedText {
            default: "Carbon/Epoxy Quasi-Isotropic Laminate".to_owned(),
            translations: BTreeMap::new(),
        },
        synonyms: LocalizedTerms::default(),
        standards: vec![StandardRef {
            organization: "SAMPE-TEST".to_owned(),
            code: "SAMPE-COMP-101".to_owned(),
            edition: Some("2025".to_owned()),
            clause: Some("Section 4".to_owned()),
            role: StandardRole::Normative,
        }],
        relationships: Vec::new(),
        observations: vec![PropertyObservation {
            property: QuantityKind::ElasticModulus,
            basis: ValueBasis::Mean,
            value: PropertyValue::Scalar(UnitValue::from_unit(52.4, &gpa, Some(3))?),
            applicability: Applicability {
                form: Some(ProductForm::Custom("LaminatePanel".to_owned())),
                ..Applicability::default()
            },
            evidence_id: "ev_sampe_coupon".to_owned(),
            jurisdiction: None,
        }],
        extensions: record_extensions,
    };

    let mut synthetic_pack = CatalogPack {
        manifest: PackManifest {
            pack_id: "com.example.composites-custom".to_owned(),
            schema_version: CURRENT_SCHEMA_VERSION,
            version: PackReleaseVersion::new(0, 1, 0, None)?,
            publisher: "Example Composites Lab".to_owned(),
            namespaces: vec!["com.example.composites".to_owned()],
            jurisdictions: Vec::new(),
            locales: vec!["en".to_owned()],
            default_locale: "en".to_owned(),
            data_license: "CC0-1.0".to_owned(),
            dependencies: Vec::new(),
            digest: None,
            description: Some("Synthetic fixture pack with custom authority".to_owned()),
        },
        evidence: custom_evidence,
        extension_defs: ext_defs,
        jurisdictions: BTreeMap::new(),
        records: vec![custom_record],
    };
    synthetic_pack.manifest.digest = Some(synthetic_pack.compute_digest()?);

    let json = synthetic_pack.to_json_string_pretty()?;
    let decoded = CatalogPack::from_json_str(&json)?;
    decoded.validate()?;
    assert_eq!(decoded, synthetic_pack);

    let mut catalog = MaterialCatalog::new();
    catalog.load_packs([intl, my, decoded])?;

    let loaded_custom = catalog.get_unique(&custom_id)?;
    let synthetic_record = synthetic_pack
        .records
        .first()
        .ok_or("missing synthetic record")?;
    assert_eq!(loaded_custom.extensions, synthetic_record.extensions);
    let loaded_standard = loaded_custom
        .standards
        .first()
        .ok_or("missing loaded custom standard")?;
    assert_eq!(loaded_standard.organization, "SAMPE-TEST");

    let my_jur = catalog
        .jurisdiction("MY")
        .ok_or("missing MY jurisdiction profile")?;
    assert!(
        my_jur
            .required_standards
            .iter()
            .any(|s| s.contains("MS EN 1992-1-1:2010"))
    );

    let ms_hits = catalog.search(&CatalogSearchQuery {
        text: Some("keluli tetulang".to_owned()),
        locale: Some("ms-MY".to_owned()),
        ..CatalogSearchQuery::default()
    });
    assert_eq!(ms_hits.len(), 3);

    let b500b_ms = ms_hits
        .iter()
        .find(|h| h.record.grade == "B500B")
        .ok_or("missing B500B hit in ms-MY search")?;
    assert_eq!(
        b500b_ms.record.id.as_str(),
        "org.mlrust.matlr.my:ms146_b500b_bar"
    );
    assert_eq!(
        b500b_ms.display_name,
        "Keluli Tetulang Bar B500B (MS 146:2014)"
    );

    let b500b_en_hits = catalog.search(&CatalogSearchQuery {
        text: Some("B500B".to_owned()),
        locale: Some("en".to_owned()),
        ..CatalogSearchQuery::default()
    });
    assert_eq!(b500b_en_hits.len(), 1);
    assert_eq!(b500b_en_hits[0].record.id, b500b_ms.record.id);
    assert_eq!(
        b500b_en_hits[0].display_name,
        "Reinforcing Steel Bar B500B (MS 146:2014)"
    );

    let ctx_bar = QueryContext {
        form: Some(ProductForm::Bar),
        ..QueryContext::default()
    };
    let res_ms = catalog.resolve_property(
        &b500b_ms.record.id,
        None,
        &QuantityKind::YieldStrength,
        &ctx_bar,
        None,
        Some("MY"),
    )?;
    let res_default = catalog.resolve_property(
        &b500b_ms.record.id,
        None,
        &QuantityKind::YieldStrength,
        &ctx_bar,
        None,
        None,
    )?;
    assert_eq!(res_ms, res_default);
    assert!(res_ms.value.is_unknown());

    Ok(())
}

#[test]
fn cantilever_beam_reference_and_project_snapshot_pin_survival() -> TestResult {
    let (intl, my) = load_real_packs()?;
    let mut catalog = MaterialCatalog::new();
    catalog.load_packs([intl.clone(), my.clone()])?;

    let id = QualifiedId::new("org.mlrust.matlr.intl:en10025_2_s355j2_plate")?;
    let length_m = 1.0_f64;
    let width_m = 0.05_f64;
    let thickness_m = 0.016_f64;
    let tip_load_n = 1_000.0_f64;

    let ctx = QueryContext {
        form: Some(ProductForm::Plate),
        thickness_m: Some(thickness_m),
        ..QueryContext::default()
    };

    let report = evaluate_profile(
        &catalog,
        &id,
        None,
        ReadinessProfile::LinearIsotropicFeaWithMass,
        &ctx,
        None,
        None,
    )?;
    assert!(report.ready);

    let fea = resolve_linear_isotropic_fea_with_mass(&catalog, &id, None, &ctx, None, None)?;
    fea.elastic.validate_positive_definite()?;
    assert!((fea.e_pa - 210.0e9).abs() < 1.0);
    assert!((fea.nu - 0.3).abs() < 1e-12);
    assert!((fea.density_kg_m3 - 7_850.0).abs() < 1e-9);

    let mass_kg = fea.density_kg_m3 * width_m * thickness_m * length_m;
    let expected_mass_kg = 7_850.0_f64 * width_m * thickness_m * length_m;
    assert!((mass_kg - expected_mass_kg).abs() < 1e-12);
    assert!((mass_kg - 628.0 / 100.0).abs() < 1e-12);

    let inertia_m4 = width_m * thickness_m.powi(3) / 12.0;
    let delta_m = tip_load_n * length_m.powi(3) / (3.0 * fea.e_pa * inertia_m4);
    let expected_delta_m = 1_000.0 / (3.0 * 210.0e9 * (0.05 * 0.016_f64.powi(3) / 12.0));
    assert!((delta_m - expected_delta_m).abs() < 1e-15);

    let mut snapshot = ProjectSnapshot::from_catalog(&catalog)?;
    for prop in [
        QuantityKind::YieldStrength,
        QuantityKind::ElasticModulus,
        QuantityKind::PoissonRatio,
        QuantityKind::Density,
    ] {
        let _ = snapshot.resolve_and_record(&catalog, &id, None, &prop, &ctx, None, None)?;
    }
    snapshot.validate()?;
    snapshot.verify_pinned_packs(&catalog)?;

    let snapshot_json = snapshot.to_json_string_pretty()?;
    let decoded_snapshot = ProjectSnapshot::from_json_str(&snapshot_json)?;
    decoded_snapshot.validate()?;
    assert_eq!(decoded_snapshot, snapshot);

    let mut newer_intl = intl;
    newer_intl.manifest.version = PackReleaseVersion::new(0, 2, 0, None)?;
    let s355j2_rec = newer_intl
        .records
        .iter_mut()
        .find(|r| r.id == id)
        .ok_or("missing s355j2 plate record")?;
    let mpa = UnitSpec::from_symbol("MPa")?;
    let first_obs = s355j2_rec
        .observations
        .first_mut()
        .ok_or("missing s355j2 observation")?;
    first_obs.value = PropertyValue::Scalar(UnitValue::from_unit(360.0, &mpa, Some(3))?);

    let mut newer_catalog = MaterialCatalog::new();
    newer_catalog.load_packs([newer_intl, my])?;

    assert!(matches!(
        decoded_snapshot.verify_pinned_packs(&newer_catalog),
        Err(CatalogError::MissingPinnedPack { .. })
    ));

    let survived_yield = decoded_snapshot.resolve_from_snapshot(
        Some(&newer_catalog),
        &id,
        None,
        &QuantityKind::YieldStrength,
        &ctx,
        None,
        None,
    )?;
    expect_scalar_si(&survived_yield.value, 355.0e6, 1e-3)?;

    let survived_e = decoded_snapshot.resolve_from_snapshot(
        Some(&newer_catalog),
        &id,
        None,
        &QuantityKind::ElasticModulus,
        &ctx,
        None,
        None,
    )?;
    expect_scalar_si(&survived_e.value, 210.0e9, 1.0)?;

    let diff = decoded_snapshot.diff(&newer_catalog);
    assert!(diff.has_changes());
    assert!(
        diff.pack_diffs
            .iter()
            .any(|p| p.pack_id == "org.mlrust.matlr.intl-p0" && p.kind == PackDiffKind::Updated)
    );
    assert!(diff.property_diffs.iter().any(|p| {
        p.property == QuantityKind::YieldStrength && p.kind == PropertyDiffKind::ValueChanged
    }));

    Ok(())
}
