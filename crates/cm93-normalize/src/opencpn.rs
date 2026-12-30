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
pub(crate) fn shortest_decimal(value: f64) -> f64 {
    (value as f32).to_string().parse().unwrap_or(value)
}

/// What an aid looks like, as CM93 words it: too common and too little use to
/// write on the chart. Lower case, without a final full stop.
const APPEARANCE: &[&str] = &[
    // conspicuousness and condition
    "visually conspicuous",
    "not visually conspicuous",
    "permanent",
    "painted",
    "illuminated",
    "neon",
    "more than one",
    // nothing known
    "mark with unknown purpose",
    "no system of navigational marks",
    "other system of navigational marks",
    "other shape (see inform)",
    // structure
    "mast",
    "masts",
    "column",
    "column (pillar)",
    "pillar",
    "pile",
    "pipe",
    "tube",
    "tower",
    "tripod",
    "tripodal",
    "spindle",
    "hut",
    "house",
    "small house",
    "shed",
    "chimney",
    "flare stack",
    "windmotor",
    "dish aerial",
    "dome",
    "monument",
    "flagstaff (flagpole",
    "flagstaff (flagpole)",
    // use of the structure
    "light support",
    "radio",
    "television",
    "communication",
    "microwave",
    "relay",
    // material
    "metal",
    "concrete",
    "masonry",
    "wooden",
    "glass reinforced plastic",
    // shape and pattern
    "cylindrical",
    "conical",
    "octagonal",
    "pyramid",
    "square",
    "triangle",
    "rectangle",
    "vertical",
    "point up",
    "point down",
    "rhombus (diamond)",
    "horizontal stripes",
    "vertical stripes",
    "border stripe",
];

/// Properties of an aid that are written as `name: value`.
const APPEARANCE_VALUES: &[&str] = &["height", "vertical length", "elevation", "beacon shape"];

const COLOURS: &[&str] = &[
    "white", "black", "red", "green", "blue", "yellow", "grey", "brown", "amber", "violet",
    "orange", "magenta", "pink",
];

/// True if `part` of a description only says what the aid looks like.
fn is_appearance(part: &str) -> bool {
    let part = part.trim().trim_end_matches('.').to_lowercase();
    if let Some((name, _)) = part.split_once(':') {
        return APPEARANCE_VALUES.contains(&name.trim());
    }
    part.split(',').map(str::trim).all(|item| {
        // "white/orange", "red band"
        let colours = item.strip_suffix(" band").unwrap_or(item);
        APPEARANCE.contains(&item) || colours.split('/').all(|c| COLOURS.contains(&c.trim()))
    })
}

/// What a `|`-separated description says beyond the aid's appearance.
fn label_from_description(description: &str) -> String {
    let parts = description.split('|').map(str::trim);
    let kept: Vec<&str> = parts
        .filter(|p| !p.is_empty() && !is_appearance(p))
        .collect();
    kept.join("|")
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

    // Some aids to navigation carry their name as information only. OpenCPN
    // writes all of it on the chart; here only what is worth a label becomes the
    // name, and the whole stays in INFORM.
    let is_aid = ["LIT", "LIGHTS", "BCN", "BOY", "TOWERS"]
        .iter()
        .any(|prefix| class.starts_with(prefix))
        || ["_slgto", "_boygn", "_bcngn", "_extgn"].contains(&class);
    if is_aid
        && matches!(feature.geometry, Geometry::Point(_))
        && !attributes.iter().any(|a| a.key == "OBJNAM")
        && let Some(AttributeValue::String(information)) = attributes
            .iter()
            .find(|a| a.key == "INFORM")
            .map(|a| &a.value)
    {
        let label = label_from_description(information);
        if !label.is_empty() {
            attributes.push(Attribute {
                key: "OBJNAM".to_string(),
                value: AttributeValue::String(label),
            });
        }
        // Tells a renderer that INFORM is all there is to name the aid by.
        attributes.push(Attribute {
            key: "_infnam".to_string(),
            value: AttributeValue::Integer(1),
        });
    }
    for attribute in attributes.iter_mut().filter(|a| a.key == "OBJNAM") {
        if let AttributeValue::String(name) = &mut attribute.value {
            *name = name.replace('|', "\n");
        }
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
        assert_eq!(
            attributes,
            [
                r#"INFORM=String("Front light")"#,
                r#"OBJNAM=String("Front light")"#,
                "_infnam=Integer(1)"
            ]
        );
        let (_, attributes) = adapted("LIGHTS", &[("OBJNAM", text("P1")), info.clone()]);
        assert_eq!(attributes.len(), 2);
        let (_, attributes) = adapted("WRECKS", &[info]);
        assert_eq!(attributes, [r#"INFORM=String("Front light")"#]);
    }

    #[test]
    fn label_leaves_out_what_an_aid_looks_like() {
        let mast = "Height: 114m|Mast|Visually conspicuous|Communication, Light support|\
                    Permanent|Vertical length: 62m";
        assert_eq!(label_from_description(mast), "");
        assert_eq!(label_from_description("Metal"), "");
        assert_eq!(label_from_description("white/orange|Red band"), "");
        assert_eq!(
            label_from_description("Front light|Metal|The start of period: 01-May"),
            "Front light|The start of period: 01-May"
        );
        // Unknown wording stays, whatever it holds besides.
        for kept in ["Use only with local knowledge", "Red sector, Metal", "PA"] {
            assert_eq!(label_from_description(kept), kept);
        }
        // The whole description stays available.
        let (_, attributes) = adapted("BCNSPP", &[("INFORM", text("Mast|Metal"))]);
        assert_eq!(
            attributes,
            [r#"INFORM=String("Mast|Metal")"#, "_infnam=Integer(1)"]
        );
    }

    #[test]
    fn parts_of_a_name_go_on_lines_of_their_own() {
        let (_, attributes) = adapted("RIVERS", &[("OBJNAM", text("DANUBE R.|BRATUL SULINA"))]);
        assert_eq!(attributes, [r#"OBJNAM=String("DANUBE R.\nBRATUL SULINA")"#]);
    }

    #[test]
    fn name_charted_as_text_is_not_repeated() {
        assert!(adapted("LNDARE", &[("OBJNAM", text("Aegna"))]).1.is_empty());
        assert_eq!(adapted("BOYLAT", &[("OBJNAM", text("1"))]).1.len(), 1);
    }
}
