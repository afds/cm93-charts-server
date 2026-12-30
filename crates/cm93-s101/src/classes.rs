//! Which S-101 features a CM93 object becomes.
//!
//! CM93 keeps the object classes of S-57 edition 2 and has some of its own. Most
//! have one successor. The numbers of its older categories (`CATTOW`, `CATREB`,
//! `CATREA`…) are documented nowhere public; their meaning here is what the
//! remarks on such objects say (every `CATREB` 8 is a mosque, and so on).

use crate::attributes::Values;
use crate::dataset::Attribute;

/// A feature without its geometry.
#[derive(Debug, Default)]
pub struct Converted {
    pub code: &'static str,
    /// Taken before the object's own attributes.
    pub attributes: Vec<Attribute>,
}

fn feature(code: &'static str, attributes: Vec<Attribute>) -> Converted {
    Converted { code, attributes }
}

use Attribute as A;

/// Classes with one successor.
const DIRECT: &[(&str, &str)] = &[
    ("ACHARE", "AnchorageArea"),
    ("ACHBRT", "AnchorBerth"),
    ("AIRARE", "AirportAirfield"),
    ("BCNCAR", "CardinalBeacon"),
    ("BCNISD", "IsolatedDangerBeacon"),
    ("BCNLAT", "LateralBeacon"),
    ("BCNSAW", "SafeWaterBeacon"),
    ("BCNSPP", "SpecialPurposeGeneralBeacon"),
    ("BOYCAR", "CardinalBuoy"),
    ("BOYINB", "InstallationBuoy"),
    ("BOYISD", "IsolatedDangerBuoy"),
    ("BOYLAT", "LateralBuoy"),
    ("BOYSAW", "SafeWaterBuoy"),
    ("BRTFAC", "Berth"),
    ("BUAARE", "BuiltUpArea"),
    ("CANALS", "Canal"),
    ("CAUSWY", "Causeway"),
    ("CBLARE", "CableArea"),
    ("CBLOHD", "CableOverhead"),
    ("CBLSUB", "CableSubmarine"),
    ("CGUSTA", "CoastGuardStation"),
    ("CHKPNT", "Checkpoint"),
    ("COALNE", "Coastline"),
    ("CONZNE", "ContiguousZone"),
    ("COSARE", "ContinentalShelfArea"),
    ("CRANES", "Crane"),
    ("CTNARE", "CautionArea"),
    ("CTSARE", "CargoTranshipmentArea"),
    ("CUSZNE", "CustomZone"),
    ("DAMCON", "Dam"),
    ("DEPARE", "DepthArea"),
    ("DEPCNT", "DepthContour"),
    ("DISMAR", "DistanceMark"),
    ("DMPGRD", "DumpingGround"),
    ("DOCARE", "DockArea"),
    ("DRGARE", "DredgedArea"),
    ("DRYDOC", "DryDock"),
    ("DWRTCL", "DeepWaterRouteCentreline"),
    ("DWRTPT", "DeepWaterRoutePart"),
    ("DYKARE", "Dyke"),
    ("DYKCRW", "Dyke"),
    ("EXEZNE", "ExclusiveEconomicZone"),
    ("FAIRWY", "Fairway"),
    ("FERYRT", "FerryRoute"),
    ("FLODOC", "FloatingDock"),
    ("FNCLNE", "FenceWall"),
    ("FOGSIG", "FogSignal"),
    ("FORSTC", "FortifiedStructure"),
    ("FRPARE", "FreePortArea"),
    ("FSHFAC", "FishingFacility"),
    ("FSHGRD", "FishingGround"),
    ("FSHZNE", "FisheryZone"),
    ("GATCON", "Gate"),
    ("GRIDRN", "Gridiron"),
    ("HRBARE", "HarbourAreaAdministrative"),
    ("HRBFAC", "HarbourFacility"),
    ("HULKES", "Hulk"),
    ("ICEARE", "IceArea"),
    ("LAKARE", "Lake"),
    ("LITFLT", "LightFloat"),
    ("LITVES", "LightVessel"),
    ("LNDARE", "LandArea"),
    ("LNDELV", "LandElevation"),
    ("LNDRGN", "LandRegion"),
    ("LOCMAG", "LocalMagneticAnomaly"),
    ("LOGPON", "LogPond"),
    ("LOKBSN", "LockBasin"),
    ("MARCUL", "MarineFarmCulture"),
    ("MIPARE", "MilitaryPracticeArea"),
    ("M_NPUB", "InformationArea"),
    ("NAVLNE", "NavigationLine"),
    ("OBSTRN", "Obstruction"),
    ("OFSPLF", "OffshorePlatform"),
    ("OFSPRD", "OffshoreProductionArea"),
    ("OILBAR", "OilBarrier"),
    ("PILBOP", "PilotBoardingPlace"),
    ("PILPNT", "Pile"),
    ("PIPARE", "SubmarinePipelineArea"),
    ("PIPOHD", "PipelineOverhead"),
    ("PIPSOL", "PipelineSubmarineOnLand"),
    ("PONTON", "Pontoon"),
    ("PRCARE", "PrecautionaryArea"),
    ("PYLONS", "PylonBridgeSupport"),
    ("RADLNE", "RadarLine"),
    ("RADRFL", "RadarReflector"),
    ("RADRNG", "RadarRange"),
    ("RADSTA", "RadarStation"),
    ("RAILWY", "Railway"),
    ("RAPIDS", "Rapids"),
    ("RCRTCL", "RecommendedRouteCentreline"),
    ("RCTLPT", "RecommendedTrafficLanePart"),
    ("RDOCAL", "RadioCallingInPoint"),
    ("RDOSTA", "RadioStation"),
    ("RECTRC", "RecommendedTrack"),
    ("RIVERS", "River"),
    ("ROADPT", "Road"),
    ("RODCRS", "Road"),
    ("RSCSTA", "RescueStation"),
    ("RUNWAY", "Runway"),
    ("SEAARE", "SeaAreaNamedWaterArea"),
    ("SISTAT", "SignalStationTraffic"),
    ("SISTAW", "SignalStationWarning"),
    ("SLCONS", "ShorelineConstruction"),
    ("SLOGRD", "SlopingGround"),
    ("SLOTOP", "SlopeTopline"),
    ("SMCFAC", "SmallCraftFacility"),
    ("SNDWAV", "Sandwave"),
    ("SOUNDG", "Sounding"),
    ("SPLARE", "SeaplaneLandingArea"),
    ("SPRING", "Spring"),
    ("SQUARE", "Road"),
    ("STSLNE", "StraightTerritorialSeaBaseline"),
    ("SUBTLN", "SubmarineTransitLane"),
    ("TESARE", "TerritorialSeaArea"),
    ("TIDEWY", "Tideway"),
    ("TSELNE", "SeparationZoneOrLine"),
    ("TSEZNE", "SeparationZoneOrLine"),
    ("TSSBND", "TrafficSeparationSchemeBoundary"),
    ("TSSCRS", "TrafficSeparationSchemeCrossing"),
    ("TSSLPT", "TrafficSeparationSchemeLanePart"),
    ("TSSRON", "TrafficSeparationSchemeRoundabout"),
    ("TWRTPT", "TwoWayRoutePart"),
    ("UWTROC", "UnderwaterAwashRock"),
    ("VEGARE", "Vegetation"),
    ("WATFAL", "Waterfall"),
    ("WATTUR", "WaterTurbulence"),
    ("WEDKLP", "WeedKelp"),
    ("WRECKS", "Wreck"),
];

/// Classes with nothing to convert: CM93's own bookkeeping, and edges that S-101
/// draws with the area they belong to.
pub fn is_redundant(class: &str) -> bool {
    matches!(
        class,
        "LAKSHR" | "RIVBNK" | "CANBNK" | "M_PROD" | "NAMFIX" | "NAMFLO" | "LITHOU"
    )
}

/// The features `class` becomes; none if S-101 has no place for it. Point objects
/// have `is_point`. Lights, topmarks, texts and coverage are converted elsewhere.
pub fn convert(class: &str, values: &Values, is_point: bool) -> Vec<Converted> {
    if let Ok(i) = DIRECT.binary_search_by_key(&class, |d| d.0) {
        let attributes = details(class, values);
        // Mangroves are an obstruction to S-101 (S-65 Annex B 4.7.11).
        if class == "VEGARE" && values.get("CATVEG") == "7" {
            return vec![feature(
                "Obstruction",
                vec![
                    A::simple("categoryOfObstruction", 23),
                    A::simple("waterLevelEffect", 1),
                ],
            )];
        }
        return vec![feature(DIRECT[i].1, attributes)];
    }

    let category = |key| values.get(key);
    let one = match class {
        // Dries at low water: its shoaler depth is not charted.
        "ITDARE" => {
            let mut found = vec![feature(
                "DepthArea",
                vec![A::simple("depthRangeMaximumValue", 0)],
            )];
            if !values.get("NATSUR").is_empty() {
                let mut seabed = seabed(values);
                seabed.attributes.push(A::simple("waterLevelEffect", 4));
                found.push(seabed);
            }
            return found;
        }
        "ZEMCNT" => feature("DepthContour", vec![A::simple("valueOfDepthContour", 0)]),
        "SBDARE" => seabed(values),
        "NATARE" => feature("AdministrationArea", vec![A::simple("jurisdiction", 2)]),
        "SPOGRD" => feature(
            "DumpingGround",
            vec![A::simple("categoryOfDumpingGround", 5)],
        ),
        "BOYSPP" => {
            // A mooring buoy is a feature of its own now.
            let mooring = values.has("CATSPM", "14") && values.list("CATSPM").count() == 1;
            feature(
                if mooring {
                    "MooringBuoy"
                } else {
                    "SpecialPurposeGeneralBuoy"
                },
                Vec::new(),
            )
        }
        "BRIDGE" => return bridge(values),
        "RESARE" => return restricted_area(values),

        "SLIPWY" => shore(13),
        "RMPARE" => shore(12),
        "LNDSTS" | "LNDPLC" => shore(11),
        "MORFAC" => match (category("CATMOR"), is_point) {
            ("3", true) => feature("Bollard", Vec::new()),
            ("2", _) => feature("Dolphin", vec![A::simple("categoryOfDolphin", 2)]),
            ("1", _) => feature("Dolphin", vec![A::simple("categoryOfDolphin", 1)]),
            _ => feature("Dolphin", Vec::new()),
        },
        "ACHPNT" => obstruction(9),
        "DIFFUS" => obstruction(3),
        "FSHHAV" => obstruction(5),
        "CHNWIR" => feature("CableSubmarine", vec![A::simple("categoryOfCable", 6)]),
        "TELPHC" => feature("Conveyor", vec![A::simple("categoryOfConveyor", 1)]),
        "WIRLNE" => feature("Dam", vec![A::simple("categoryOfDam", 1)]),
        "PRDINS" => match (category("CATPRI"), is_point) {
            ("3" | "4", true) => obstruction(2),
            (kind, _) => feature(
                "ProductionStorageArea",
                vec![A::simple(
                    "categoryOfProductionArea",
                    if kind.is_empty() { "11" } else { kind },
                )],
            ),
        },
        "DUNARE" => slope(3),
        "HILARE" => slope(4),
        "PINGOS" => slope(5),
        "SLTPAN" => feature("LandRegion", vec![A::simple("categoryOfLandRegion", 15)]),
        "TREPNT" => {
            let kind = match category("CATTRE") {
                "2" => 15,
                "3" => 16,
                "4" => 17,
                "5" => 18,
                _ => 13,
            };
            feature("Vegetation", vec![A::simple("categoryOfVegetation", kind)])
        }
        "TNKCON" => silo(2),
        "SILBUI" => silo(if values.remarks("standpipe") || values.remarks("water") {
            4
        } else if values.remarks("grain") {
            3
        } else {
            1
        }),

        "CAIRNS" => landmark(1, values),
        "CEMTRY" => landmark(2, values),
        "CHIMNY" => landmark(3, values),
        "DSHAER" => landmark(4, values),
        "FLGSTF" => landmark(5, values),
        "FLASTK" => landmark(6, values),
        "MSTCON" => landmark(7, values),
        "MONUMT" => landmark(
            match category("CATMNT") {
                "1" => 10,
                "2" => 11,
                "3" => 12,
                "5" => 13,
                _ => 9,
            },
            values,
        ),
        "RADDOM" => with(landmark(15, values), A::simple("function", 32)),
        "WNDMIL" => landmark(18, values),
        "WIMCON" if is_point => feature("WindTurbine", Vec::new()),
        "CTRPNT" => match category("CATCTR") {
            "1" => landmark(22, values),
            "5" => landmark(23, values),
            _ => return Vec::new(),
        },
        "TOWERS" => match category("CATTOW") {
            "2" => silo(4),
            kind => {
                let tower = landmark(17, values);
                match kind {
                    "1" => with(tower, A::simple("function", 33)),
                    "5" => with(tower, A::simple("function", 32)),
                    "6" => with(tower, A::simple("function", 28)),
                    "7" => with(tower, A::simple("function", 36)),
                    _ => tower,
                }
            }
        },
        "BUISGL" => building(values, category("CATBUI").split(',').next().unwrap_or("")),
        "BUIREL" => match category("CATREB") {
            "3" => landmark(14, values),
            // The codes of `function` go on in the same order, from church to marabout.
            kind => {
                let function = match kind {
                    "1" => "20",
                    "2" => "21",
                    "4" => "22",
                    "5" => "23",
                    "6" => "24",
                    "7" => "25",
                    "8" => "26",
                    "9" => "27",
                    _ => "",
                };
                building(values, function)
            }
        },
        "_extgn" => unclassified_aid(values),
        "$COMPS" => return compass(values).into_iter().collect(),
        "$AREAS" | "$LINES" | "$CSYMB" => return Vec::new(),
        _ => return Vec::new(),
    };
    vec![one]
}

/// What some of the classes in [`DIRECT`] need besides their own attributes.
fn details(class: &str, values: &Values) -> Vec<Attribute> {
    match class {
        // Heights of the ground itself, not of something on it.
        "LNDELV" | "SLOTOP" | "COALNE" | "LAKARE" => {
            let mut found = Vec::new();
            if !values.get("HEIGHT").is_empty() {
                found.push(A::simple("elevation", values.get("HEIGHT")));
            }
            // The kinds of shore that S-101 tells by their surface.
            let surface = match values.get("CATCOA") {
                "3" => Some(4),
                "4" => Some(5),
                "5" => Some(7),
                "9" => Some(14),
                "11" => Some(17),
                _ => None,
            };
            found.extend(surface.map(|s| A::simple("natureOfSurface", s)));
            found
        }
        "DISMAR" => vec![measured_distance(values.get("OBJNAM"))],
        "OBSTRN" => {
            let kinds = [("snag", 1), ("crib", 4), ("anchor", 9), ("platform", 18)];
            let found = kinds.iter().find(|(word, _)| values.remarks(word));
            found
                .map(|&(_, kind)| A::simple("categoryOfObstruction", kind))
                .into_iter()
                .collect()
        }
        _ if class.starts_with("BCN") => {
            // Most beacons have their shape in the remarks only: "(5) pile".
            let remarks = values.get("INFORM");
            let shape = remarks
                .split_once("Beacon shape: (")
                .and_then(|(_, rest)| rest.split_once(')'));
            shape
                .map(|(shape, _)| A::simple("beaconShape", shape))
                .into_iter()
                .collect()
        }
        _ => Vec::new(),
    }
}

fn with(mut feature: Converted, attribute: Attribute) -> Converted {
    feature.attributes.push(attribute);
    feature
}

fn shore(category: u8) -> Converted {
    feature(
        "ShorelineConstruction",
        vec![A::simple("categoryOfShorelineConstruction", category)],
    )
}

fn slope(category: u8) -> Converted {
    feature(
        "SlopingGround",
        vec![A::simple("categoryOfSlope", category)],
    )
}

fn silo(category: u8) -> Converted {
    feature("SiloTank", vec![A::simple("categoryOfSiloTank", category)])
}

fn obstruction(category: u8) -> Converted {
    feature(
        "Obstruction",
        vec![A::simple("categoryOfObstruction", category)],
    )
}

/// Words in the remarks on a structure, and the `function` they stand for.
const FUNCTIONS: &[(&str, u8)] = &[
    ("light support", 33),
    ("television", 30),
    ("radio", 31),
    ("radar", 32),
    ("microwave", 34),
    ("communication", 29),
    ("clock", 38),
    ("control", 39),
    ("observation", 36),
];

fn landmark(category: u8, values: &Values) -> Converted {
    let mut attributes = vec![A::simple("categoryOfLandmark", category)];
    let functions = FUNCTIONS.iter().filter(|(word, _)| values.remarks(word));
    attributes.extend(functions.map(|&(_, function)| A::simple("function", function)));
    feature("Landmark", attributes)
}

/// A building is told by what it is for, unless its shape makes it a landmark.
fn building(values: &Values, function: &str) -> Converted {
    let shape = match values.get("BUISHP") {
        "2" => Some(17),
        "3" => Some(20),
        "4" => Some(15),
        _ => None,
    };
    let mut found = match shape {
        Some(category) => feature("Landmark", vec![A::simple("categoryOfLandmark", category)]),
        None => feature("Building", Vec::new()),
    };
    found.attributes.push(A::simple("function", function));
    found
}

/// CM93's "extended navigational aid": what it is stands in the remarks only.
fn unclassified_aid(values: &Values) -> Converted {
    let kinds = [
        ("chimney", 3),
        ("flare stack", 6),
        ("flagstaff", 5),
        ("dish aerial", 4),
        ("mast", 7),
        ("column", 10),
        ("monument", 9),
        ("dome", 15),
        ("tower", 17),
    ];
    let mut found = if values.remarks("windmotor") {
        feature("WindTurbine", Vec::new())
    } else if let Some(&(_, kind)) = kinds.iter().find(|(word, _)| values.remarks(word)) {
        landmark(kind, values)
    } else {
        // "Mark with unknown purpose"
        feature(
            "SpecialPurposeGeneralBeacon",
            vec![A::simple("categoryOfSpecialPurposeMark", 52)],
        )
    };
    if values.remarks("visually conspicuous") {
        let not = values.remarks("not visually conspicuous");
        let prominence = A::simple("visualProminence", 1 + u8::from(not));
        found.attributes.push(prominence);
    }
    found
}

/// The surface, with what qualifies it: the two lists go together.
fn seabed(values: &Values) -> Converted {
    let surfaces: Vec<_> = values.list("NATSUR").collect();
    let terms: Vec<_> = values.list("NATQUA").collect();
    let layers = (0..surfaces.len().max(terms.len())).map(|i| {
        let mut children = Vec::new();
        if let Some(surface) = surfaces.get(i) {
            children.push(A::simple("natureOfSurface", surface));
        }
        if let Some(term) = terms.get(i) {
            children.push(A::simple("natureOfSurfaceQualifyingTerms", term));
        }
        A::complex("surfaceCharacteristics", children)
    });
    feature("SeabedArea", layers.collect())
}

/// Before edition 3 of S-57, what is forbidden in an area was one of its
/// categories; so were the inshore traffic zones.
fn restricted_area(values: &Values) -> Vec<Converted> {
    let mut found = Vec::new();
    let categories: Vec<_> = values.list("CATREA").collect();
    if categories.contains(&"11") {
        found.push(feature("InshoreTrafficZone", Vec::new()));
        if categories.len() == 1 {
            return found;
        }
    }
    let restrictions = categories.iter().filter_map(|c| match *c {
        "2" => Some(1),   // anchoring prohibited
        "3" => Some(3),   // fishing prohibited
        "15" => Some(11), // diving prohibited
        "16" => Some(14), // area to be avoided
        "17" => Some(7),  // entry prohibited
        _ => None,
    });
    let mut restrictions: Vec<u8> = restrictions.collect();
    for (words, restriction) in [("entry restricted", 8), ("trawling prohibited", 5)] {
        if values.remarks(words) {
            restrictions.push(restriction);
        }
    }
    found.push(feature(
        "RestrictedArea",
        restrictions
            .into_iter()
            .map(|r| A::simple("restriction", r))
            .collect(),
    ));
    found
}

/// The bridge, then the span its clearances belong to (S-65 Annex B 4.8.10).
fn bridge(values: &Values) -> Vec<Converted> {
    let categories: Vec<_> = values.list("CATBRG").collect();
    let opens = categories
        .iter()
        .any(|c| matches!(*c, "2" | "3" | "4" | "5" | "7"));
    let mut attributes = vec![A::simple("openingBridge", u8::from(opens))];
    for category in categories {
        attributes.push(match category {
            "3" | "4" | "5" | "7" => A::simple("categoryOfOpeningBridge", category),
            "6" => A::simple("bridgeConstruction", 3),
            "8" => A::simple("bridgeConstruction", 5),
            "9" => A::simple("bridgeFunction", 3),
            "10" => A::simple("bridgeConstruction", 2),
            "11" => A::simple("bridgeFunction", 4),
            "12" => A::simple("bridgeConstruction", 4),
            _ => continue,
        });
    }
    let mut found = vec![feature("Bridge", attributes)];
    let known = |key: &str| !values.get(key).is_empty();
    if known("VERCCL") || known("VERCOP") {
        found.push(feature("SpanOpening", Vec::new()));
    } else if known("VERCLR") || known("HORCLR") {
        found.push(feature("SpanFixed", Vec::new()));
    }
    found
}

/// "12", "12km"
fn measured_distance(name: &str) -> Attribute {
    let digits = name
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(name.len());
    let (number, unit) = name.split_at(digits);
    let mut children = Vec::new();
    if !number.is_empty() {
        children.push(A::simple("waterwayDistance", number));
    }
    if unit.trim().eq_ignore_ascii_case("km") {
        children.push(A::simple("distanceUnitOfMeasurement", 3));
    }
    A::complex("measuredDistanceValue", children)
}

/// A compass rose: `07.45 W` is 7°45' west.
fn compass(values: &Values) -> Option<Converted> {
    let read = |key: &str| {
        let (number, side) = values.get(key).split_once(' ')?;
        let (whole, minutes) = number.split_once('.')?;
        let sign = if side == "W" { -1.0 } else { 1.0 };
        Some((
            whole.parse::<f64>().ok()?,
            minutes.parse::<f64>().ok()?,
            sign,
        ))
    };
    let (degrees, minutes, side) = read("$VARIA")?;
    let variation = side * ((degrees + minutes / 60.0) * 100.0).round() / 100.0;
    let mut attributes = vec![A::simple("valueOfMagneticVariation", variation)];
    // In minutes a year.
    if let Some((minutes, _, side)) = read("$ANNCH") {
        let change = side * minutes;
        attributes.push(A::simple("valueOfAnnualChangeInMagneticVariation", change));
    }
    if let Some(year) = values.number("$CYEAR") {
        attributes.push(A::simple("referenceYearForMagneticVariation", year));
    }
    Some(feature("MagneticVariation", attributes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::Catalogue;
    use cm93_normalize::{Attribute as Cm93Attribute, AttributeValue};

    fn values(pairs: &[(&str, &str)]) -> Values {
        let attribute = |&(key, value): &(&str, &str)| Cm93Attribute {
            key: key.to_string(),
            value: AttributeValue::String(value.to_string()),
        };
        Values::new(&pairs.iter().map(attribute).collect::<Vec<_>>())
    }

    fn converted(class: &str, pairs: &[(&str, &str)]) -> Vec<(&'static str, Vec<String>)> {
        convert(class, &values(pairs), true)
            .into_iter()
            .map(|c| {
                let attributes = Catalogue::get().conform(c.code, c.attributes);
                let known = attributes.iter().filter(|a| !a.value.is_empty());
                (
                    c.code,
                    known.map(|a| format!("{}={}", a.code, a.value)).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn direct_classes_exist_and_are_sorted() {
        assert!(DIRECT.is_sorted_by_key(|d| d.0));
        for (_, code) in DIRECT {
            // Fails on a feature the catalogue does not have.
            Catalogue::get().allows_geometry(code, 'P');
        }
    }

    #[test]
    fn older_categories_become_restrictions() {
        assert_eq!(
            converted("RESARE", &[("CATREA", "2,3,4")]),
            [(
                "RestrictedArea",
                vec!["restriction=1".into(), "restriction=3".into()]
            )]
        );
        assert_eq!(
            converted("RESARE", &[("CATREA", "11")])[0].0,
            "InshoreTrafficZone"
        );
    }

    #[test]
    fn buildings_and_landmarks() {
        assert_eq!(
            converted("BUIREL", &[("CATREB", "8")]),
            [("Building", vec!["function=26".into()])]
        );
        assert_eq!(
            converted("BUIREL", &[("CATREB", "1"), ("BUISHP", "3")]),
            [(
                "Landmark",
                vec!["categoryOfLandmark=20".into(), "function=20".into()]
            )]
        );
        assert_eq!(converted("TOWERS", &[("CATTOW", "2")])[0].0, "SiloTank");
    }

    #[test]
    fn variation_is_in_degrees_east() {
        let compass = [
            ("$VARIA", "07.45 W"),
            ("$ANNCH", "08.00 E"),
            ("$CYEAR", "2010"),
        ];
        assert_eq!(
            converted("$COMPS", &compass)[0].1,
            [
                "referenceYearForMagneticVariation=2010",
                "valueOfAnnualChangeInMagneticVariation=8",
                "valueOfMagneticVariation=-7.75"
            ]
        );
    }

    #[test]
    fn bridge_with_a_clearance_has_a_span() {
        let codes = |pairs: &[_]| -> Vec<_> {
            converted("BRIDGE", pairs)
                .into_iter()
                .map(|c| c.0)
                .collect()
        };
        assert_eq!(codes(&[]), ["Bridge"]);
        assert_eq!(codes(&[("VERCLR", "12")]), ["Bridge", "SpanFixed"]);
        assert_eq!(codes(&[("VERCCL", "2")]), ["Bridge", "SpanOpening"]);
    }
}
