//! CM93 attributes as S-101 ones. CM93 has the attributes of S-57 edition 2, so this
//! follows the IHO's S-57 to S-101 conversion guidance (S-65 Annex B).
//!
//! Nothing here looks at what a feature may have: [`crate::catalogue`] drops
//! attributes and values that do not fit it.

use cm93_normalize::{Attribute as Cm93Attribute, AttributeValue};

use crate::dataset::Attribute;

/// Attributes with one name in each standard and the same values. Lists become
/// one attribute for each item.
const SAME: &[(&str, &str)] = &[
    ("BCNSHP", "beaconShape"),
    ("BOYSHP", "buoyShape"),
    ("BUISHP", "buildingShape"),
    ("BURDEP", "buriedDepth"),
    ("CATACH", "categoryOfAnchorage"),
    ("CATAIR", "categoryOfAirportAirfield"),
    ("CATBUA", "categoryOfBuiltUpArea"),
    ("CATCAM", "categoryOfCardinalMark"),
    ("CATCBL", "categoryOfCable"),
    ("CATCHP", "categoryOfCheckpoint"),
    ("CATCOA", "categoryOfCoastline"),
    ("CATCRN", "categoryOfCrane"),
    ("CATDPG", "categoryOfDumpingGround"),
    ("CATFIF", "categoryOfFishingFacility"),
    ("CATFNC", "categoryOfFence"),
    ("CATFOG", "categoryOfFogSignal"),
    ("CATFOR", "categoryOfFortifiedStructure"),
    ("CATFRY", "categoryOfFerry"),
    ("CATGAT", "categoryOfGate"),
    ("CATHAF", "categoryOfHarbourFacility"),
    ("CATICE", "categoryOfIce"),
    ("CATINB", "categoryOfInstallationBuoy"),
    ("CATLAM", "categoryOfLateralMark"),
    ("CATLND", "categoryOfLandRegion"),
    ("CATMFA", "categoryOfMarineFarmCulture"),
    ("CATMPA", "categoryOfMilitaryPracticeArea"),
    ("CATNAV", "categoryOfNavigationLine"),
    ("CATOFP", "categoryOfOffshorePlatform"),
    ("CATOLB", "categoryOfOilBarrier"),
    ("CATPIL", "categoryOfPilotBoardingPlace"),
    ("CATPIP", "categoryOfPipelinePipe"),
    ("CATPLE", "categoryOfPile"),
    ("CATRAS", "categoryOfRadarStation"),
    ("CATREA", "categoryOfRestrictedArea"),
    ("CATROD", "categoryOfRoad"),
    ("CATROS", "categoryOfRadioStation"),
    ("CATRSC", "categoryOfRescueStation"),
    ("CATRTB", "categoryOfRadarTransponderBeacon"),
    ("CATSCF", "categoryOfSmallCraftFacility"),
    ("CATSEA", "categoryOfSeaArea"),
    ("CATSIT", "categoryOfSignalStationTraffic"),
    ("CATSIW", "categoryOfSignalStationWarning"),
    ("CATSLC", "categoryOfShorelineConstruction"),
    ("CATSPM", "categoryOfSpecialPurposeMark"),
    ("CATVEG", "categoryOfVegetation"),
    ("CATWAT", "categoryOfWaterTurbulence"),
    ("CATWRK", "categoryOfWreck"),
    ("COLOUR", "colour"),
    ("COLPAT", "colourPattern"),
    ("CONDTN", "condition"),
    ("CONVIS", "visualProminence"),
    ("DRVAL1", "depthRangeMinimumValue"),
    ("DRVAL2", "depthRangeMaximumValue"),
    ("ESTRNG", "estimatedRangeOfTransmission"),
    ("EXCLIT", "exhibitionConditionOfLight"),
    ("EXPSOU", "expositionOfSounding"),
    ("HEIGHT", "height"),
    ("HORLEN", "horizontalLength"),
    ("HORWID", "horizontalWidth"),
    ("LIFCAP", "liftingCapacity"),
    ("NATCON", "natureOfConstruction"),
    ("NATION", "nationality"),
    ("NATSUR", "natureOfSurface"),
    ("PRODCT", "product"),
    ("QUASOU", "qualityOfVerticalMeasurement"),
    ("RADIUS", "radius"),
    ("SCAMIN", "scaleMinimum"),
    ("SIGPER", "signalPeriod"),
    ("STATUS", "status"),
    ("TRAFIC", "trafficFlow"),
    ("VALDCO", "valueOfDepthContour"),
    ("VALMXR", "valueOfMaximumRange"),
    ("VALNMR", "valueOfNominalRange"),
    ("VALSOU", "valueOfSounding"),
    ("VERLEN", "verticalLength"),
    ("WATLEV", "waterLevelEffect"),
];

/// A CM93 object's attributes, all as text.
#[derive(Debug, Default)]
pub struct Values(Vec<(String, String)>);

impl Values {
    pub fn new(attributes: &[Cm93Attribute]) -> Self {
        let text = |value: &AttributeValue| match value {
            AttributeValue::Integer(v) => v.to_string(),
            AttributeValue::Real(v) => v.to_string(),
            AttributeValue::String(v) => v.trim().to_string(),
            AttributeValue::Boolean(v) => u8::from(*v).to_string(),
            AttributeValue::Binary(_) => String::new(),
        };
        let values = attributes.iter().map(|a| {
            let value = match &a.value {
                AttributeValue::Real(v) => in_decimetres(&a.key, *v).to_string(),
                other => text(other),
            };
            (a.key.clone(), value)
        });
        Values(values.filter(|(_, v)| !v.is_empty()).collect())
    }

    /// The value of `key`, or nothing if the object does not have it.
    pub fn get(&self, key: &str) -> &str {
        let found = self.0.iter().find(|(k, _)| k == key);
        found.map_or("", |(_, v)| v)
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key).parse().ok()
    }

    /// The items of a list.
    pub fn list(&self, key: &str) -> impl Iterator<Item = &str> {
        self.get(key)
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
    }

    /// Whether the list `key` holds `value`.
    pub fn has(&self, key: &str, value: &str) -> bool {
        self.list(key).any(|v| v == value)
    }

    /// Whether the remarks on the object say `words`, in any case.
    pub fn remarks(&self, words: &str) -> bool {
        self.get("INFORM")
            .to_lowercase()
            .contains(&words.to_lowercase())
    }

    /// The shape and colours that only the remarks on a buoy, beacon or landmark tell:
    /// `Beacon shape: (5) pile|red/white/red`.
    pub fn described_look(&self) -> Vec<Attribute> {
        let mut look = Vec::new();
        for line in self.get("INFORM").split('|').map(str::trim) {
            let shape = line
                .strip_prefix("Beacon shape: (")
                .and_then(|rest| rest.split_once(')'));
            if let Some((shape, _)) = shape
                && self.get("BCNSHP").is_empty()
            {
                look.push(Attribute::simple("beaconShape", shape));
            }
            if self.get("COLOUR").is_empty() && look.iter().all(|a| a.code != "colour") {
                let colours: Option<Vec<_>> = line.split('/').map(colour).collect();
                let colours = colours.unwrap_or_default();
                look.extend(colours.iter().map(|c| Attribute::simple("colour", c)));
            }
        }
        look
    }

    /// Every attribute that means the same on any feature.
    pub fn translate(&self) -> Vec<Attribute> {
        let mut out = Vec::new();
        for (key, value) in &self.0 {
            if let Ok(i) = SAME.binary_search_by_key(&key.as_str(), |s| s.0) {
                let code = SAME[i].1;
                out.extend(value.split(',').map(|v| Attribute::simple(code, v.trim())));
                continue;
            }
            translate_one(key, value, &mut out);
        }
        out.extend(date_range(self.get("DATSTA"), self.get("DATEND")));
        out
    }
}

fn translate_one(key: &str, value: &str, out: &mut Vec<Attribute>) {
    let one = |code: &'static str, child: &'static str| {
        Attribute::complex(code, vec![Attribute::simple(child, value)])
    };
    match key {
        "OBJNAM" => out.push(name(value, "eng", 1)),
        "NOBJNM" => out.push(name(value, "und", 2)),
        "INFORM" => out.push(remark(value, "eng")),
        "NINFOM" => out.push(remark(value, "und")),
        "CONRAD" => out.push(Attribute::simple(
            "radarConspicuous",
            u8::from(value != "2"),
        )),
        "CATTRK" => out.push(Attribute::simple(
            "basedOnFixedMarks",
            u8::from(value == "1"),
        )),
        "CATTSS" => out.push(Attribute::simple("iMOAdopted", u8::from(value == "1"))),
        "CATDIS" => out.push(Attribute::simple(
            "distanceMarkVisible",
            u8::from(value != "1"),
        )),
        "ORIENT" => {
            out.push(Attribute::simple("orientationValue", value));
            out.push(one("orientation", "orientationValue"));
        }
        // Wire drag is a mechanical sweep now, and laser is LIDAR.
        "TECSOU" => {
            let technique = match value {
                "6" => "18",
                "7" => "15",
                other => other,
            };
            out.push(Attribute::simple(
                "techniqueOfVerticalMeasurement",
                technique,
            ));
        }
        "HORCLR" => {
            out.push(one("horizontalClearanceFixed", "horizontalClearanceValue"));
            out.push(one("horizontalClearanceOpen", "horizontalClearanceValue"));
            out.push(Attribute::simple("horizontalClearanceWidth", value));
        }
        "VERCLR" => out.push(one("verticalClearanceFixed", "verticalClearanceValue")),
        "VERCSA" => out.push(one("verticalClearanceSafe", "verticalClearanceValue")),
        "VERCCL" => out.push(one("verticalClearanceClosed", "verticalClearanceValue")),
        "VERCOP" => out.push(Attribute::complex(
            "verticalClearanceOpen",
            vec![
                Attribute::simple("verticalClearanceUnlimited", 0),
                Attribute::simple("verticalClearanceValue", value),
            ],
        )),
        "VALLMA" => out.push(one("valueOfLocalMagneticAnomaly", "magneticAnomalyValue")),
        "SIGGRP" => out.extend(signal_groups(value)),
        "SIGSEQ" => out.extend(signal_sequence(value)),
        // "0.03-X"
        "RADWAL" => {
            if let Some((length, band)) = value.split_once('-') {
                out.push(Attribute::complex(
                    "radarWaveLength",
                    vec![
                        Attribute::simple("radarBand", band),
                        Attribute::simple("waveLengthValue", length),
                    ],
                ));
            }
        }
        "COMCHA" => {
            if let Ok(channel) = value.parse::<u16>() {
                out.push(Attribute::simple(
                    "communicationChannel",
                    format!("VHF{channel:04}"),
                ));
            }
        }
        _ => {}
    }
}

/// S-101 gives depths and heights in metres with one decimal; many of CM93's were
/// feet. Depths and clearances are never rounded up.
fn in_decimetres(key: &str, metres: f64) -> f64 {
    match key {
        "DRVAL1" | "DRVAL2" | "VALDCO" | "VALSOU" | "VERCLR" | "VERCSA" | "VERCCL" | "VERCOP"
        | "HORCLR" => (metres * 10.0 + 1e-3).floor() / 10.0,
        "HEIGHT" | "ELEVAT" | "VERLEN" => (metres * 10.0).round() / 10.0,
        _ => metres,
    }
}

/// The code of a colour by its name.
fn colour(name: &str) -> Option<u8> {
    const NAMES: [&str; 13] = [
        "white", "black", "red", "green", "blue", "yellow", "grey", "brown", "amber", "violet",
        "orange", "magenta", "pink",
    ];
    let name = name.trim().to_lowercase();
    let i = NAMES.iter().position(|n| *n == name)?;
    Some(i as u8 + 1)
}

/// CM93 separates the lines of a text with `|`.
fn lines(text: &str, separator: &str) -> String {
    let parts = text.split('|').map(str::trim).filter(|p| !p.is_empty());
    parts.collect::<Vec<_>>().join(separator)
}

pub fn name(value: &str, language: &str, usage: u8) -> Attribute {
    Attribute::complex(
        "featureName",
        vec![
            Attribute::simple("language", language),
            Attribute::simple(
                "name",
                lines(value, ", ").chars().take(1_000).collect::<String>(),
            ),
            Attribute::simple("nameUsage", usage),
        ],
    )
}

fn remark(value: &str, language: &str) -> Attribute {
    // An attribute field has to fit in a record with the others.
    let text: String = lines(value, "\n").chars().take(5_000).collect();
    Attribute::complex(
        "information",
        vec![
            Attribute::simple("language", language),
            Attribute::simple("text", text),
        ],
    )
}

fn date_range(start: &str, end: &str) -> Option<Attribute> {
    let dates = [("dateEnd", end), ("dateStart", start)];
    let dates: Vec<_> = dates
        .into_iter()
        .filter(|(_, date)| date.len() == 8)
        .map(|(code, date)| Attribute::simple(code, date))
        .collect();
    (!dates.is_empty()).then(|| Attribute::complex("fixedDateRange", dates))
}

/// `(6)(1)` as `(6)` and `(1)`.
pub fn signal_groups(value: &str) -> impl Iterator<Item = Attribute> {
    value
        .split_inclusive(')')
        .filter(|group| group.starts_with('(') && group.ends_with(')'))
        .map(|group| Attribute::simple("signalGroup", group))
}

/// `00.5+(04.5)`: lit for half a second, then dark for four and a half.
pub fn signal_sequence(value: &str) -> Vec<Attribute> {
    let steps: Option<Vec<_>> = value
        .split('+')
        .map(|step| {
            let dark = step.starts_with('(');
            let seconds: f64 = step.trim_matches(['(', ')']).parse().ok()?;
            Some(Attribute::complex(
                "signalSequence",
                vec![
                    Attribute::simple("signalDuration", seconds),
                    Attribute::simple("signalStatus", 1 + u8::from(dark)),
                ],
            ))
        })
        .collect();
    steps.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sorted_for_the_search() {
        assert!(SAME.is_sorted_by_key(|s| s.0));
    }

    #[test]
    fn sequence_tells_light_from_dark() {
        let steps = signal_sequence("00.5+(04.5)");
        let read = |a: &Attribute| (a.children[0].value.clone(), a.children[1].value.clone());
        assert_eq!(read(&steps[0]), ("0.5".into(), "1".into()));
        assert_eq!(read(&steps[1]), ("4.5".into(), "2".into()));
        assert!(signal_sequence("00.5+?").is_empty());
    }

    #[test]
    fn groups_are_told_apart() {
        let groups: Vec<_> = signal_groups("(6)(1)").map(|a| a.value).collect();
        assert_eq!(groups, ["(6)", "(1)"]);
        assert_eq!(signal_groups("(U)").count(), 1);
        assert_eq!(signal_groups("").count(), 0);
    }

    #[test]
    fn remarks_tell_the_look_of_a_beacon() {
        let look = |remarks: &str| {
            let remarks = Cm93Attribute {
                key: "INFORM".to_string(),
                value: AttributeValue::String(remarks.to_string()),
            };
            let look = Values::new(&[remarks]).described_look();
            let look = look.iter().map(|a| format!("{}={}", a.code, a.value));
            look.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(
            look("Metal|Beacon shape: (5) pile|red/white/red"),
            "beaconShape=5 colour=3 colour=1 colour=3"
        );
        assert_eq!(look("Red tower"), "");
    }

    #[test]
    fn depths_from_feet_are_rounded_to_the_safe_side() {
        assert_eq!(in_decimetres("DRVAL1", 14.3256), 14.3);
        assert_eq!(in_decimetres("VALSOU", 3.6576), 3.6);
        assert_eq!(in_decimetres("VALDCO", 5.2), 5.2);
        assert_eq!(in_decimetres("DRVAL1", -0.55), -0.6);
        assert_eq!(in_decimetres("HEIGHT", 4.57), 4.6);
        assert_eq!(in_decimetres("SIGPER", 4.57), 4.57);
    }
}
