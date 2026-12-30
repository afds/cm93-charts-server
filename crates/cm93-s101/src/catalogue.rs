//! What the S-101 Feature Catalogue allows: which attributes and geometry each
//! feature may have, and with which values.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::dataset::Attribute;

/// Codes and permitted values only; its header explains the format.
const TEXT: &str = include_str!("catalogue.txt");

#[derive(Debug)]
struct Binding {
    code: &'static str,
    mandatory: bool,
    repeatable: bool,
    /// The values allowed here, if fewer than the attribute has.
    values: Option<Vec<&'static str>>,
}

struct Simple {
    kind: &'static str,
    values: Vec<&'static str>,
}

struct FeatureType {
    primitives: &'static str,
    bindings: Vec<Binding>,
}

pub struct Catalogue {
    simple: HashMap<&'static str, Simple>,
    complex: HashMap<&'static str, Vec<Binding>>,
    features: HashMap<&'static str, FeatureType>,
}

impl Catalogue {
    pub fn get() -> &'static Catalogue {
        static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
        CATALOGUE.get_or_init(Catalogue::parse)
    }

    fn parse() -> Self {
        let mut catalogue = Catalogue {
            simple: HashMap::new(),
            complex: HashMap::new(),
            features: HashMap::new(),
        };
        for line in TEXT.lines().filter(|l| !l.starts_with('#')) {
            let mut words = line.split(' ');
            let (kind, code) = (words.next().unwrap(), words.next().unwrap());
            match kind {
                "S" => {
                    let simple = Simple {
                        kind: words.next().unwrap(),
                        values: words.next().map_or(Vec::new(), |v| v.split('.').collect()),
                    };
                    catalogue.simple.insert(code, simple);
                }
                "C" => {
                    catalogue.complex.insert(code, bindings(words));
                }
                _ => {
                    let feature = FeatureType {
                        primitives: words.next().unwrap(),
                        bindings: bindings(words),
                    };
                    catalogue.features.insert(code, feature);
                }
            }
        }
        catalogue
    }

    /// Whether `feature` may have a geometry: `p`oint, point set (`m`),
    /// `c`urve or `s`urface.
    pub fn allows_geometry(&self, feature: &str, primitive: char) -> bool {
        self.features[feature].primitives.contains(primitive)
    }

    pub fn has_attribute(&self, feature: &str, attribute: &str) -> bool {
        self.features[feature]
            .bindings
            .iter()
            .any(|b| b.code == attribute)
    }

    /// The part of `attributes` that `feature` may have, in the catalogue's
    /// order, with those it must have added as unknown.
    pub fn conform(&self, feature: &str, attributes: Vec<Attribute>) -> Vec<Attribute> {
        self.conform_to(&self.features[feature].bindings, attributes)
    }

    fn conform_to(&self, bindings: &[Binding], attributes: Vec<Attribute>) -> Vec<Attribute> {
        let mut kept = Vec::with_capacity(attributes.len());
        for binding in bindings {
            let before = kept.len();
            for a in attributes.iter().filter(|a| a.code == binding.code) {
                if !binding.repeatable && kept.len() > before {
                    break;
                }
                let conforming = self.conform_attribute(binding, a);
                kept.extend(conforming.filter(|a| !kept[before..].contains(a)));
            }
            if binding.mandatory && kept.len() == before {
                let children = self.complex.get(binding.code);
                kept.push(Attribute::complex(
                    binding.code,
                    children.map_or(Vec::new(), |c| self.conform_to(c, Vec::new())),
                ));
            }
        }
        kept
    }

    fn conform_attribute(&self, binding: &Binding, attribute: &Attribute) -> Option<Attribute> {
        if let Some(children) = self.complex.get(binding.code) {
            let children = self.conform_to(children, attribute.children.clone());
            return Some(Attribute::complex(binding.code, children));
        }
        let simple = &self.simple[binding.code];
        let value = attribute.value.as_str();
        let allowed = binding.values.as_ref().unwrap_or(&simple.values);
        let fits = match simple.kind {
            "e" => allowed.contains(&value),
            "b" => matches!(value, "0" | "1"),
            "i" | "r" => value.parse::<f64>().is_ok_and(f64::is_finite),
            _ => !value.is_empty(),
        };
        fits.then(|| Attribute::simple(binding.code, value))
    }
}

fn bindings(words: std::str::Split<'static, char>) -> Vec<Binding> {
    words
        .map(|word| {
            let (word, values) = match word.split_once('=') {
                Some((word, values)) => (word, Some(values.split('.').collect())),
                None => (word, None),
            };
            let (word, repeatable) = match word.strip_suffix('*') {
                Some(word) => (word, true),
                None => (word, false),
            };
            Binding {
                code: word.trim_end_matches('!'),
                mandatory: word.ends_with('!'),
                repeatable,
                values,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conform_keeps_what_fits_and_adds_what_is_missing() {
        let attributes = vec![
            Attribute::simple("waterLevelEffect", 3),
            Attribute::simple("colour", 1),
            Attribute::simple("categoryOfWreck", 99),
            Attribute::simple("valueOfSounding", "5.2"),
        ];
        assert_eq!(
            Catalogue::get().conform("Wreck", attributes),
            [
                Attribute::simple("valueOfSounding", "5.2"),
                Attribute::simple("waterLevelEffect", 3),
                Attribute::simple("surroundingDepth", ""),
            ]
        );
    }

    #[test]
    fn single_attribute_keeps_its_first_value() {
        let attributes = vec![
            Attribute::simple("topmarkDaymarkShape", 1),
            Attribute::simple("topmarkDaymarkShape", 2),
            Attribute::simple("colour", 3),
            Attribute::simple("colour", 1),
        ];
        let topmark = Attribute::complex("topmark", attributes);
        let buoy = Catalogue::get().conform("LateralBuoy", vec![topmark]);
        let topmark = buoy.iter().find(|a| a.code == "topmark").unwrap();
        let values: Vec<_> = topmark.children.iter().map(|a| a.value.as_str()).collect();
        assert_eq!(values, ["3", "1", "1"]);
    }
}
