//! Legacy compatibility tests pinning built-in preset IDs, categories, densities, and lookups.

use std::error::Error;

use matlr::{MaterialCategory, MaterialId, MaterialRegistry};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn builtin_solid_presets_pin_ids_categories_and_densities() -> TestResult {
    let registry = MaterialRegistry::with_builtin_presets();
    let expected: [(&str, MaterialCategory, f64); 20] = [
        ("al_6061_t6", MaterialCategory::Metal, 2_700.0),
        ("steel_1045", MaterialCategory::Metal, 7_850.0),
        ("ss_304", MaterialCategory::Metal, 8_000.0),
        ("ti_6al_4v", MaterialCategory::Metal, 4_430.0),
        ("brass_c360", MaterialCategory::Metal, 8_500.0),
        ("copper_c110", MaterialCategory::Metal, 8_940.0),
        ("pla_fdm", MaterialCategory::PolymerAdditive, 1_240.0),
        ("petg_fdm", MaterialCategory::PolymerAdditive, 1_270.0),
        ("abs_fdm", MaterialCategory::PolymerAdditive, 1_040.0),
        ("pa12_sls", MaterialCategory::PolymerAdditive, 1_010.0),
        ("pa12_cf_fdm", MaterialCategory::PolymerAdditive, 1_150.0),
        ("tpu_95a", MaterialCategory::PolymerAdditive, 1_210.0),
        ("silicone_60a", MaterialCategory::Elastomer, 1_180.0),
        ("nbr_70a", MaterialCategory::Elastomer, 1_250.0),
        ("concrete_c30_37", MaterialCategory::AecBim, 2_400.0),
        ("steel_s355", MaterialCategory::AecBim, 7_850.0),
        ("timber_c24", MaterialCategory::AecBim, 420.0),
        ("clt_spruce", MaterialCategory::AecBim, 470.0),
        ("glazing_double_lowe", MaterialCategory::AecBim, 2_500.0),
        ("mineral_wool", MaterialCategory::AecBim, 80.0),
    ];

    assert_eq!(registry.solids().len(), expected.len());

    for (slug, expected_category, expected_density) in expected {
        let solid = registry
            .solid_by_str(slug)
            .ok_or_else(|| format!("missing solid preset `{slug}`"))?;
        assert_eq!(solid.id.as_str(), slug);
        assert_eq!(solid.category, expected_category);
        assert!(
            (solid.density_kg_m3 - expected_density).abs() < f64::EPSILON,
            "density mismatch for `{slug}`: got {}, expected {expected_density}",
            solid.density_kg_m3
        );
    }

    Ok(())
}

#[test]
fn builtin_fluid_presets_pin_ids() -> TestResult {
    let registry = MaterialRegistry::with_builtin_presets();
    let expected = ["water_20c", "air_20c", "oil_iso_vg46", "glycol_50_50"];

    assert_eq!(registry.fluids().len(), expected.len());

    for slug in expected {
        let fluid = registry
            .fluid_by_str(slug)
            .ok_or_else(|| format!("missing fluid preset `{slug}`"))?;
        assert_eq!(fluid.id.as_str(), slug);
    }

    Ok(())
}

#[test]
fn builtin_tribology_pairs_pin_all_12_entries_and_symmetry() -> TestResult {
    let registry = MaterialRegistry::with_builtin_presets();
    let pairs = [
        ("brass_c360", "pla_fdm"),
        ("brass_c360", "abs_fdm"),
        ("brass_c360", "steel_1045"),
        ("brass_c360", "al_6061_t6"),
        ("steel_1045", "steel_1045"),
        ("tpu_95a", "al_6061_t6"),
    ];

    assert_eq!(registry.tribology_matrix().len(), pairs.len() * 2);

    for (a_slug, b_slug) in pairs {
        let a = MaterialId::new(a_slug)?;
        let b = MaterialId::new(b_slug)?;
        for lubricated in [false, true] {
            let forward = registry.tribology(&a, &b, lubricated).ok_or_else(|| {
                format!("missing tribology pair ({a_slug}, {b_slug}, lubricated={lubricated})")
            })?;
            let reverse = registry.tribology(&b, &a, lubricated).ok_or_else(|| {
                format!(
                    "missing reverse tribology pair ({b_slug}, {a_slug}, lubricated={lubricated})"
                )
            })?;
            assert_eq!(forward, reverse);
        }
    }

    Ok(())
}

#[test]
fn invalid_and_missing_slugs_return_none() -> TestResult {
    let registry = MaterialRegistry::with_builtin_presets();

    let invalid_or_missing_solids = [
        "",
        "AL_6061_T6",
        "_al_6061_t6",
        "-al_6061_t6",
        "al 6061 t6",
        "al.6061.t6",
        "nonexistent_solid",
    ];
    for slug in invalid_or_missing_solids {
        assert!(
            registry.solid_by_str(slug).is_none(),
            "expected None for solid slug `{slug}`"
        );
    }

    let invalid_or_missing_fluids = [
        "",
        "WATER_20C",
        "_water_20c",
        "-water_20c",
        "water 20c",
        "water.20c",
        "nonexistent_fluid",
    ];
    for slug in invalid_or_missing_fluids {
        assert!(
            registry.fluid_by_str(slug).is_none(),
            "expected None for fluid slug `{slug}`"
        );
    }

    Ok(())
}
