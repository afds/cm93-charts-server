//! The substitutions OpenCPN makes when it turns a CM93 object into an S-57
//! one (`cm93chart::CreateS57Obj`), so that S-52 symbol rules match.

use crate::types::{Attribute, AttributeValue, Geometry, NormalizedFeature};

/// The S-57 class drawn in place of a CM93-only `class`; other classes keep
/// their name.
pub fn s57_class(class: &str) -> &str {
    match class {
        "ITDARE" => "DEPARE",
        "_m_sor" => "M_COVR",
        "SPOGRD" => "DMPGRD",
        "FSHHAV" => "FSHFAC",
        "OFSPRD" => "CTNARE",
        other => other,
    }
}

/// The S-57 object code, for the classes whose S-52 rules read it (`OBJL`).
pub fn s57_object_code(class: &str) -> Option<i64> {
    match class {
        "DEPARE" => Some(42),
        "DRGARE" => Some(46),
        _ => None,
    }
}

/// True for areas whose name CM93 also charts as a separate `_texto` object.
/// OpenCPN leaves the area's own name out to avoid writing it twice.
pub fn is_named_by_text(class: &str) -> bool {
    matches!(class, "BUAARE" | "SEAARE" | "LNDRGN" | "LNDARE")
}

/// CM93 stores reals in 32 bits: a bearing of 83.6 widens to 83.5999984741211,
/// which a chart label then spells out. Take the number that was meant.
fn shortest_decimal(value: f64) -> f64 {
    (value as f32).to_string().parse().unwrap_or(value)
}

/// Rename `feature`'s class and attributes to what S-52 rules expect.
pub(crate) fn adapt(feature: &mut NormalizedFeature) {
    feature.class_name = s57_class(&feature.class_name).to_string();
    let class = feature.class_name.as_str();
    let attributes = &mut feature.attributes;

    if is_named_by_text(class) {
        attributes.retain(|a| a.key != "OBJNAM");
    }
    for attribute in attributes.iter_mut() {
        if let AttributeValue::Real(v) = &mut attribute.value {
            *v = shortest_decimal(*v);
        }
        match (attribute.key.as_str(), &attribute.value) {
            // Lists in S-57, single values in CM93.
            ("QUASOU" | "CATLIT", AttributeValue::Integer(v)) => {
                attribute.value = AttributeValue::String(v.to_string());
            }
            // An area without data.
            ("$SCODE", AttributeValue::String(code)) if class == "$AREAS" && code == "II25" => {
                attribute.value = AttributeValue::String("BACKGROUND".to_string());
            }
            _ => {}
        }
    }

    // Some aids to navigation carry their name as information only.
    let is_aid = ["LIT", "LIGHTS", "BCN", "BOY", "TOWERS"]
        .iter()
        .any(|prefix| class.starts_with(prefix))
        || ["_slgto", "_boygn", "_bcngn", "_extgn"].contains(&class);
    if is_aid
        && matches!(feature.geometry, Geometry::Point(_))
        && !attributes.iter().any(|a| a.key == "OBJNAM")
        && let Some(information) = attributes.iter_mut().find(|a| a.key == "INFORM")
    {
        information.key = "OBJNAM".to_string();
    }

    if let Some(code) = s57_object_code(class) {
        attributes.push(Attribute {
            key: "OBJL".to_string(),
            value: AttributeValue::Integer(code),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::LonLat;

    /// Adapt a point feature and return its class and `key=value` attributes.
    fn adapted(class: &str, attributes: &[(&str, AttributeValue)]) -> (String, Vec<String>) {
        let mut feature = NormalizedFeature {
            class_name: class.to_string(),
            geometry: Geometry::Point(LonLat { lon: 0.0, lat: 0.0 }),
            attributes: attributes
                .iter()
                .map(|(key, value)| Attribute {
                    key: key.to_string(),
                    value: value.clone(),
                })
                .collect(),
            ..NormalizedFeature::default()
        };
        adapt(&mut feature);
        let attributes = feature.attributes.iter();
        (
            feature.class_name.clone(),
            attributes
                .map(|a| format!("{}={:?}", a.key, a.value))
                .collect(),
        )
    }

    fn text(value: &str) -> AttributeValue {
        AttributeValue::String(value.to_string())
    }

    #[test]
    fn intertidal_area_becomes_a_depth_area_with_its_object_code() {
        let (class, attributes) = adapted("ITDARE", &[]);
        assert_eq!(class, "DEPARE");
        assert_eq!(attributes, ["OBJL=Integer(42)"]);
    }

    #[test]
    fn single_values_of_s57_lists_become_text() {
        let (_, attributes) = adapted("LIGHTS", &[("CATLIT", AttributeValue::Integer(1))]);
        assert_eq!(attributes, [r#"CATLIT=String("1")"#]);
    }

    #[test]
    fn reals_read_as_the_decimal_that_was_charted() {
        let bearing = AttributeValue::Real(f64::from(83.6_f32));
        let (_, attributes) = adapted("NAVLNE", &[("ORIENT", bearing)]);
        assert_eq!(attributes, ["ORIENT=Real(83.6)"]);
    }

    #[test]
    fn unsurveyed_area_gets_the_no_data_code() {
        let (_, attributes) = adapted("$AREAS", &[("$SCODE", text("II25"))]);
        assert_eq!(attributes, [r#"$SCODE=String("BACKGROUND")"#]);
        let (_, attributes) = adapted("$LINES", &[("$SCODE", text("II25"))]);
        assert_eq!(attributes, [r#"$SCODE=String("II25")"#]);
    }

    #[test]
    fn information_names_an_unnamed_aid_only() {
        let info = ("INFORM", text("Front light"));
        let (_, attributes) = adapted("LIGHTS", std::slice::from_ref(&info));
        assert_eq!(attributes, [r#"OBJNAM=String("Front light")"#]);
        let (_, attributes) = adapted("LIGHTS", &[("OBJNAM", text("P1")), info.clone()]);
        assert_eq!(attributes[1], r#"INFORM=String("Front light")"#);
        let (_, attributes) = adapted("WRECKS", &[info]);
        assert_eq!(attributes, [r#"INFORM=String("Front light")"#]);
    }

    #[test]
    fn name_charted_as_text_is_not_repeated() {
        assert!(adapted("LNDARE", &[("OBJNAM", text("Aegna"))]).1.is_empty());
        assert_eq!(adapted("BOYLAT", &[("OBJNAM", text("1"))]).1.len(), 1);
    }
}
