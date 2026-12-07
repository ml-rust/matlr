//! BCP 47 localization tags, multilingual catalog labels, synonyms, and search term collection.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::catalog::error::{CatalogError, CatalogResult};
use crate::catalog::identity::QualifiedId;

/// Normalizes a BCP 47 locale tag by trimming, converting `_` to `-`, and lowercasing ASCII.
///
/// Rejects empty tags, empty subtag segments, and non-alphanumeric ASCII characters.
pub fn normalize_locale_tag(tag: &str) -> CatalogResult<String> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return Err(CatalogError::PackValidation {
            pack: "locale".to_owned(),
            reason: "locale tag must not be empty".to_owned(),
        });
    }

    let mut normalized = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        if ch == '_' {
            normalized.push('-');
        } else {
            normalized.push(ch.to_ascii_lowercase());
        }
    }
    for segment in normalized.split('-') {
        if segment.is_empty() {
            return Err(CatalogError::PackValidation {
                pack: format!("locale `{tag}`"),
                reason: "locale tag contains an empty subtag segment".to_owned(),
            });
        }
        if !segment.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(CatalogError::PackValidation {
                pack: format!("locale `{tag}`"),
                reason: format!("locale subtag `{segment}` must be ASCII alphanumeric"),
            });
        }
    }

    Ok(normalized)
}

/// Localized single-string catalog text with a default fallback and BCP 47 translations.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LocalizedText {
    /// Default fallback text when no requested or pack-default locale translation matches.
    pub default: String,
    /// Map from BCP 47 locale tag to translated text.
    pub translations: BTreeMap<String, String>,
}

impl LocalizedText {
    /// Validates translation locale tags, checks for collisions after normalization,
    /// and rejects blank translation values or whitespace-only default text.
    pub fn validate(&self) -> CatalogResult<()> {
        if !self.default.is_empty() && self.default.trim().is_empty() {
            return Err(CatalogError::MissingData {
                item: "LocalizedText.default".to_owned(),
            });
        }

        let mut seen = BTreeSet::new();
        for (tag, text) in &self.translations {
            let norm = normalize_locale_tag(tag)?;
            if seen.contains(&norm) {
                return Err(CatalogError::PackValidation {
                    pack: "localization".to_owned(),
                    reason: format!("duplicate locale tag `{norm}` after normalization"),
                });
            }
            let _ = seen.insert(norm);
            if text.trim().is_empty() {
                return Err(CatalogError::MissingData {
                    item: format!("LocalizedText.translations[{tag}]"),
                });
            }
        }
        Ok(())
    }
}

/// Localized lists of search synonyms and alternate designations keyed by BCP 47 locale tag.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LocalizedTerms {
    /// Default locale-neutral synonyms or standard designations.
    pub default: Vec<String>,
    /// Map from BCP 47 locale tag to localized synonym terms.
    pub translations: BTreeMap<String, Vec<String>>,
}

impl LocalizedTerms {
    /// Validates all locale keys, checks for collisions after normalization,
    /// and rejects blank synonym strings.
    pub fn validate(&self) -> CatalogResult<()> {
        for term in &self.default {
            if term.trim().is_empty() {
                return Err(CatalogError::MissingData {
                    item: "LocalizedTerms.default".to_owned(),
                });
            }
        }

        let mut seen = BTreeSet::new();
        for (tag, terms) in &self.translations {
            let norm = normalize_locale_tag(tag)?;
            if seen.contains(&norm) {
                return Err(CatalogError::PackValidation {
                    pack: "localization".to_owned(),
                    reason: format!("duplicate locale tag `{norm}` after normalization"),
                });
            }
            let _ = seen.insert(norm);
            for term in terms {
                if term.trim().is_empty() {
                    return Err(CatalogError::MissingData {
                        item: format!("LocalizedTerms.translations[{tag}]"),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Resolves localized text using exact BCP 47 fallback order:
/// exact requested -> right-to-left base subtags -> `pack_default` (and base subtags) ->
/// `text.default` -> `fallback_id.as_str()`.
pub fn resolve_localized<'a>(
    text: &'a LocalizedText,
    requested: Option<&str>,
    pack_default: &str,
    fallback_id: &'a QualifiedId,
) -> &'a str {
    if let Some(req) = requested
        && let Some(resolved) = lookup_with_subtags(&text.translations, req)
    {
        return resolved;
    }

    if let Some(resolved) = lookup_with_subtags(&text.translations, pack_default) {
        return resolved;
    }

    if !text.default.trim().is_empty() {
        return text.default.as_str();
    }

    fallback_id.as_str()
}

/// Collects deduplicated non-empty terms across `labels` and `synonyms` in deterministic `BTreeSet` order.
pub fn collect_search_terms(labels: &LocalizedText, synonyms: &LocalizedTerms) -> Vec<String> {
    let mut terms = BTreeSet::new();

    push_term(&mut terms, &labels.default);
    for value in labels.translations.values() {
        push_term(&mut terms, value);
    }
    for term in &synonyms.default {
        push_term(&mut terms, term);
    }
    for list in synonyms.translations.values() {
        for term in list {
            push_term(&mut terms, term);
        }
    }

    terms.into_iter().map(str::to_owned).collect()
}

fn push_term<'a>(terms: &mut BTreeSet<&'a str>, raw: &'a str) {
    let trimmed = raw.trim();
    if !trimmed.is_empty() {
        let _ = terms.insert(trimmed);
    }
}

fn lookup_with_subtags<'a>(
    translations: &'a BTreeMap<String, String>,
    raw_tag: &str,
) -> Option<&'a str> {
    let Ok(norm) = normalize_locale_tag(raw_tag) else {
        return None;
    };

    let mut current: &str = &norm;
    loop {
        if let Some(found) = lookup_exact_normalized(translations, current) {
            return Some(found);
        }
        match current.rsplit_once('-') {
            Some((base, _)) => current = base,
            None => break,
        }
    }
    None
}

fn lookup_exact_normalized<'a>(
    translations: &'a BTreeMap<String, String>,
    norm_tag: &str,
) -> Option<&'a str> {
    if let Some(val) = translations.get(norm_tag)
        && !val.trim().is_empty()
    {
        return Some(val.as_str());
    }

    for (key, val) in translations {
        if !val.trim().is_empty() && eq_normalized_locale(key, norm_tag) {
            return Some(val.as_str());
        }
    }
    None
}

fn eq_normalized_locale(raw: &str, norm_tag: &str) -> bool {
    let trimmed = raw.trim().as_bytes();
    let norm = norm_tag.as_bytes();
    if trimmed.len() != norm.len() {
        return false;
    }
    trimmed.iter().zip(norm.iter()).all(|(&a, &b)| {
        let mapped = if a == b'_' {
            b'-'
        } else {
            a.to_ascii_lowercase()
        };
        mapped == b
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_locale_tag_rules() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(normalize_locale_tag("  ms_MY ")?, "ms-my");
        assert_eq!(normalize_locale_tag("zh_Hant_TW")?, "zh-hant-tw");
        assert_eq!(normalize_locale_tag("EN")?, "en");

        assert!(matches!(
            normalize_locale_tag(""),
            Err(CatalogError::PackValidation { .. })
        ));
        assert!(matches!(
            normalize_locale_tag("   "),
            Err(CatalogError::PackValidation { .. })
        ));
        assert!(matches!(
            normalize_locale_tag("-en"),
            Err(CatalogError::PackValidation { .. })
        ));
        assert!(matches!(
            normalize_locale_tag("en-"),
            Err(CatalogError::PackValidation { .. })
        ));
        assert!(matches!(
            normalize_locale_tag("en--us"),
            Err(CatalogError::PackValidation { .. })
        ));
        assert!(matches!(
            normalize_locale_tag("en__us"),
            Err(CatalogError::PackValidation { .. })
        ));
        assert!(matches!(
            normalize_locale_tag("en us"),
            Err(CatalogError::PackValidation { .. })
        ));
        Ok(())
    }

    #[test]
    fn bcp47_fallback_chain() -> Result<(), Box<dyn std::error::Error>> {
        let id = QualifiedId::new("org.mlrust.matlr:s355j2_plate")?;
        let mut translations = BTreeMap::new();
        let _ = translations.insert("ms".to_owned(), "Keluli Struktur S355J2".to_owned());
        let _ = translations.insert("en".to_owned(), "Structural Steel S355J2".to_owned());
        let _ = translations.insert("zh-hans".to_owned(), "结构钢 S355J2".to_owned());

        let text = LocalizedText {
            default: "Default S355J2".to_owned(),
            translations,
        };
        text.validate()?;

        // Exact base subtag match via ms-MY -> ms.
        assert_eq!(
            resolve_localized(&text, Some("ms-MY"), "en-US", &id),
            "Keluli Struktur S355J2"
        );
        // Right-to-left truncation zh-Hans-SG -> zh-hans.
        assert_eq!(
            resolve_localized(&text, Some("zh_Hans_SG"), "en-US", &id),
            "结构钢 S355J2"
        );
        // Unmatched requested locale falls back to pack_default (en-US -> en).
        assert_eq!(
            resolve_localized(&text, Some("fr-FR"), "en-US", &id),
            "Structural Steel S355J2"
        );
        // Unmatched requested and pack_default fall back to text.default.
        assert_eq!(
            resolve_localized(&text, Some("ja-JP"), "de-DE", &id),
            "Default S355J2"
        );
        // Empty text.default falls back to stable QualifiedId.
        let empty_default = LocalizedText {
            default: String::new(),
            translations: BTreeMap::new(),
        };
        empty_default.validate()?;
        assert_eq!(
            resolve_localized(&empty_default, Some("ms-MY"), "en", &id),
            "org.mlrust.matlr:s355j2_plate"
        );
        Ok(())
    }

    #[test]
    fn localized_validation_and_collect_search_terms() -> Result<(), Box<dyn std::error::Error>> {
        let mut text_trans = BTreeMap::new();
        let _ = text_trans.insert("ms".to_owned(), "Keluli".to_owned());
        let _ = text_trans.insert("en".to_owned(), "Steel".to_owned());
        let labels = LocalizedText {
            default: "Steel".to_owned(),
            translations: text_trans,
        };
        labels.validate()?;

        let mut term_trans = BTreeMap::new();
        let _ = term_trans.insert(
            "ms".to_owned(),
            vec!["keluli karbon".to_owned(), "Keluli".to_owned()],
        );
        let synonyms = LocalizedTerms {
            default: vec!["1.0577".to_owned(), "S355J2".to_owned()],
            translations: term_trans,
        };
        synonyms.validate()?;

        let collected = collect_search_terms(&labels, &synonyms);
        assert_eq!(
            collected,
            vec![
                "1.0577".to_owned(),
                "Keluli".to_owned(),
                "S355J2".to_owned(),
                "Steel".to_owned(),
                "keluli karbon".to_owned(),
            ]
        );

        let mut colliding = BTreeMap::new();
        let _ = colliding.insert("en-US".to_owned(), "A".to_owned());
        let _ = colliding.insert("en_us".to_owned(), "B".to_owned());
        let bad = LocalizedText {
            default: "A".to_owned(),
            translations: colliding,
        };
        assert!(matches!(
            bad.validate(),
            Err(CatalogError::PackValidation { .. })
        ));
        Ok(())
    }
}
