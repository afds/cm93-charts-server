//! One CM93 cell as an S-101 dataset.

use std::collections::{BTreeMap, HashMap, HashSet};

use cm93_decode::{Cell, Dictionary, Feature as Cm93Feature, Point2D};
use cm93_normalize::{edition_date, feature_attributes};

use crate::attributes::{Values, name, signal_groups, signal_sequence};
use crate::catalogue::Catalogue;
use crate::classes::{self, Converted};
use crate::dataset::{Association, Attribute, Dataset, Feature, SpatialRef};
use crate::geometry::{Area, AreaIndex, Geometry};

/// What a cell's scale band is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Band {
    pub letter: char,
    /// The smallest scale (as its denominator) to show the band at: where OpenCPN
    /// changes to a coarser one, rounded to a standard scale. The overview has none.
    pub minimum_scale: Option<u32>,
}

impl Band {
    pub fn new(letter: char) -> Self {
        let minimum_scale = match letter {
            'A' => Some(10_000_000),
            'B' => Some(1_500_000),
            'C' => Some(350_000),
            'D' => Some(180_000),
            'E' => Some(45_000),
            'F' => Some(22_000),
            'G' => Some(8_000),
            _ => None,
        };
        Band {
            letter,
            minimum_scale,
        }
    }
}

/// The display scales S-101 knows, as denominators.
const STANDARD_SCALES: [u32; 15] = [
    10_000_000, 3_500_000, 1_500_000, 700_000, 350_000, 180_000, 90_000, 45_000, 22_000, 12_000,
    8_000, 4_000, 3_000, 2_000, 1_000,
];

/// What became of a cell's objects.
#[derive(Debug, Default, Clone)]
pub struct Summary {
    /// CM93 objects converted.
    pub converted: usize,
    /// CM93 objects left out, by class.
    pub dropped: BTreeMap<String, usize>,
    pub open_rings: usize,
}

impl Summary {
    pub fn add(&mut self, other: Summary) {
        self.converted += other.converted;
        self.open_rings += other.open_rings;
        for (class, count) in other.dropped {
            *self.dropped.entry(class).or_default() += count;
        }
    }
}

/// A converted cell, with what an exchange catalogue says about it.
pub struct ConvertedCell {
    pub dataset: Dataset,
    pub band: Band,
    pub optimum_scale: u32,
    pub summary: Summary,
}

/// Convert `cell` to the dataset called `file_name`. `None` if it charts nothing.
pub fn convert_cell(
    cell: &Cell,
    dictionary: &Dictionary,
    band: Band,
    file_name: &str,
) -> Option<ConvertedCell> {
    let mut converter = Converter::new(cell, dictionary, file_name);
    if converter.coverage.is_empty() {
        return None;
    }
    let optimum_scale = converter.add_coverage(band);
    converter.add_objects();
    converter.add_lights();
    converter.add_topmarks();
    converter.link_equipment();
    converter.summary.open_rings = converter.geometry.open_rings;
    Some(ConvertedCell {
        dataset: converter.out,
        band,
        optimum_scale,
        summary: converter.summary,
    })
}

/// What an area is made of, as far as an object in it is concerned.
#[derive(Debug, Clone, Copy)]
enum Ground {
    Land,
    /// Water at least this deep.
    Water(f64),
}

/// A CM93 object on its way.
struct Object<'a> {
    class: &'a str,
    values: Values,
    geometry: Vec<SpatialRef>,
    /// Where it is, for a point.
    at: Option<Point2D>,
    /// A few points on the outline of an area.
    outline: Vec<Point2D>,
    /// `p`, `m`, `c` or `s`, as [`Catalogue::allows_geometry`] takes it.
    primitive: char,
}

struct Converter<'a> {
    cell: &'a Cell,
    objects: Vec<Object<'a>>,
    geometry: Geometry<'a>,
    ground: AreaIndex<Ground>,
    /// Indices of the `_m_sor` objects.
    coverage: Vec<usize>,
    /// The first feature each object became.
    became: HashMap<usize, usize>,
    out: Dataset,
    summary: Summary,
}

impl<'a> Converter<'a> {
    fn new(cell: &'a Cell, dictionary: &'a Dictionary, file_name: &str) -> Self {
        let mut out = Dataset {
            file_name: file_name.to_string(),
            title: format!("CM93 {}", file_name.trim_end_matches(".000")),
            ..Dataset::default()
        };
        let mut geometry = Geometry::new(cell);
        let mut objects = Vec::with_capacity(cell.features.len());
        let mut areas = Vec::new();
        let mut coverage = Vec::new();
        let mut date = String::new();
        for (i, feature) in cell.features.iter().enumerate() {
            let class = dictionary.class_name(i32::from(feature.object_type));
            let attributes = feature_attributes(dictionary, feature);
            if let Some(d) = edition_date(&attributes)
                && d > date.as_str()
            {
                date = d.to_string();
            }
            let values = Values::new(&attributes);
            let object = object(class, values, feature, cell, &mut geometry, &mut out);
            let (object, area) = object;
            let ground = match class {
                "LNDARE" => Some(Ground::Land),
                "DEPARE" | "DRGARE" => {
                    Some(Ground::Water(object.values.number("DRVAL1").unwrap_or(0.0)))
                }
                // Drying: S-52 also counts it as one metre above chart datum.
                "ITDARE" => Some(Ground::Water(-1.0)),
                _ => None,
            };
            if let (Some(ground), Some(area)) = (ground, area) {
                areas.push((area, ground));
            }
            if class == "_m_sor" && !object.geometry.is_empty() {
                coverage.push(i);
            }
            objects.push(object);
        }
        out.date = if date.is_empty() {
            "19700101".to_string()
        } else {
            date
        };
        Converter {
            cell,
            objects,
            geometry,
            ground: AreaIndex::new(areas),
            coverage,
            became: HashMap::new(),
            out,
            summary: Summary::default(),
        }
    }

    /// Add a feature with the geometry of object `index`, if S-101 allows it that.
    fn add(&mut self, index: usize, converted: Converted, own: Vec<Attribute>) -> Option<usize> {
        let catalogue = Catalogue::get();
        let object = &self.objects[index];
        if object.geometry.is_empty()
            || !catalogue.allows_geometry(converted.code, object.primitive)
        {
            return None;
        }
        let mut attributes = converted.attributes;
        attributes.extend(own);
        if catalogue.has_attribute(converted.code, "surroundingDepth")
            && let Some(depth) = self.surrounding_depth(object)
        {
            attributes.push(Attribute::simple("surroundingDepth", depth));
        }
        if catalogue.has_attribute(converted.code, "inTheWater")
            && let Some(at) = object.at
        {
            let mut ground = self.ground.at(at).peekable();
            let water = ground.peek().is_some() && ground.all(|g| matches!(g, Ground::Water(_)));
            attributes.push(Attribute::simple("inTheWater", u8::from(water)));
        }
        let masked = match object.primitive {
            's' => self.geometry.on_edge(&object.geometry, &self.out),
            _ => Vec::new(),
        };
        self.out.features.push(Feature {
            code: converted.code,
            attributes: catalogue.conform(converted.code, attributes),
            geometry: object.geometry.clone(),
            masked,
            associations: Vec::new(),
        });
        let feature = self.out.features.len() - 1;
        self.became.entry(index).or_insert(feature);
        Some(feature)
    }

    /// The least depth of the water an object lies in.
    fn surrounding_depth(&self, object: &Object) -> Option<f64> {
        let points = object.at.iter().chain(&object.outline);
        points
            .flat_map(|&p| self.ground.at(p))
            .filter_map(|g| match g {
                Ground::Water(depth) => Some(*depth),
                Ground::Land => None,
            })
            .min_by(f64::total_cmp)
    }

    fn drop(&mut self, index: usize) {
        let class = self.objects[index].class;
        *self.summary.dropped.entry(class.to_string()).or_default() += 1;
    }

    /// Where the cell has data, and what CM93 says about that data. Returns the
    /// scale it is made for.
    fn add_coverage(&mut self, band: Band) -> u32 {
        let coverage = self.coverage.clone();
        let mut finest = u32::MAX;
        for &i in &coverage {
            let values = &self.objects[i].values;
            let scale = values.number("CSCALE").unwrap_or(f64::MAX) as u32;
            let most = band.minimum_scale.unwrap_or(u32::MAX);
            let standard = STANDARD_SCALES.iter().find(|s| **s <= scale.min(most));
            let optimum = *standard.unwrap_or(&1_000);
            finest = finest.min(optimum);
            let marks = Attribute::simple("marksNavigationalSystemOf", values.get("MARSYS"));
            let has_marks = matches!(values.get("MARSYS"), "1" | "2");
            let mut scales = vec![
                Attribute::simple("maximumDisplayScale", optimum / 2),
                Attribute::simple("optimumDisplayScale", optimum),
            ];
            if let Some(minimum) = band.minimum_scale {
                scales.push(Attribute::simple("minimumDisplayScale", minimum));
            }
            self.add(i, converted("DataCoverage", scales), Vec::new());
            // How good the data is, CM93 does not say.
            let unassessed = vec![
                Attribute::simple("categoryOfTemporalVariation", 6),
                Attribute::simple("dataAssessment", 3),
                Attribute::complex(
                    "featuresDetected",
                    vec![Attribute::simple("significantFeaturesDetected", 0)],
                ),
                Attribute::simple("fullSeafloorCoverageAchieved", 0),
                Attribute::complex(
                    "zoneOfConfidence",
                    vec![Attribute::simple("categoryOfZoneOfConfidenceInData", 6)],
                ),
            ];
            let quality = converted("QualityOfBathymetricData", unassessed);
            self.add(i, quality, Vec::new());
            if has_marks {
                let system = converted("NavigationalSystemOfMarks", vec![marks]);
                self.add(i, system, Vec::new());
            }
        }
        self.out.datum = coverage
            .iter()
            .find_map(|&i| datum(self.objects[i].values.get("VERDAT")))
            .unwrap_or(("local datum", 24));
        self.summary.converted += coverage.len();
        finest
    }

    fn add_objects(&mut self) {
        // Names CM93 charts both on an area and as a text of its own.
        let named: HashSet<String> = self
            .objects
            .iter()
            .filter(|o| o.primitive != 'c' && !o.values.get("OBJNAM").is_empty())
            .map(|o| letters(o.values.get("OBJNAM")))
            .collect();
        for i in 0..self.objects.len() {
            let object = &self.objects[i];
            match object.class {
                "LIGHTS" | "LITMOI" | "TOPMAR" | "_m_sor" => continue,
                "_texto" | "$TEXTS" => {
                    self.add_text(i, &named);
                    continue;
                }
                class if classes::is_redundant(class) => continue,
                _ => {}
            }
            let mut own = object.values.translate();
            own.extend(object.values.described_look());
            let features = classes::convert(object.class, &object.values, object.primitive == 'p');
            let mut whole = None;
            let mut any = false;
            for converted in features {
                let span = matches!(converted.code, "SpanFixed" | "SpanOpening");
                // What the seabed is made of goes to the area of that alone.
                let own = if object_is_split(converted.code) {
                    Vec::new()
                } else {
                    own.clone()
                };
                let Some(feature) = self.add(i, converted, own) else {
                    continue;
                };
                any = true;
                match whole {
                    None => whole = Some(feature),
                    Some(bridge) if span => {
                        self.out.features[bridge].associations.push(Association {
                            code: "BridgeAggregation",
                            role: "theComponent",
                            feature,
                        });
                    }
                    Some(_) => {}
                }
            }
            if any {
                self.summary.converted += 1;
                self.mark_position(i);
            } else {
                self.drop(i);
            }
        }
    }

    /// Give a feature one more attribute, if it may have it and has none yet.
    fn give(&mut self, feature: usize, attribute: Attribute) {
        let feature = &mut self.out.features[feature];
        let mut attributes = std::mem::take(&mut feature.attributes);
        attributes.push(attribute);
        feature.attributes = Catalogue::get().conform(feature.code, attributes);
    }

    /// `QUAPOS` from 3 on (but for 10, precisely known) is approximate.
    fn mark_position(&mut self, i: usize) {
        let object = &self.objects[i];
        let quality = object.values.number("QUAPOS").unwrap_or(0.0) as u8;
        if matches!(quality, 3..=9 | 11) {
            Geometry::mark_approximate(&object.geometry, &mut self.out);
        }
    }

    /// A text on the chart: nearly always a name. S-101 has names on features
    /// only, so it becomes one at that place, unless one there has it already.
    fn add_text(&mut self, i: usize, named: &HashSet<String>) {
        let values = &self.objects[i].values;
        let text = match values.get("_texta") {
            "" => values.get("$TXSTR"),
            text => text,
        };
        if text.is_empty() || named.contains(&letters(text)) {
            self.summary.converted += 1;
            return;
        }
        let mut attributes = vec![name(text, "eng", 1)];
        if !values.get("SCAMIN").is_empty() {
            attributes.push(Attribute::simple("scaleMinimum", values.get("SCAMIN")));
        }
        let on_land = self.objects[i]
            .at
            .is_some_and(|p| self.ground.at(p).any(|g| matches!(g, Ground::Land)));
        let code = if on_land {
            "LandRegion"
        } else {
            "SeaAreaNamedWaterArea"
        };
        match self.add(i, converted(code, attributes), Vec::new()) {
            Some(_) => self.summary.converted += 1,
            None => self.drop(i),
        }
    }

    /// Lights: one feature each, but the sectors of a light together.
    fn add_lights(&mut self) {
        let mut sectored: Vec<(Vec<String>, Vec<usize>)> = Vec::new();
        for i in 0..self.objects.len() {
            let object = &self.objects[i];
            if !matches!(object.class, "LIGHTS" | "LITMOI") {
                continue;
            }
            let v = &object.values;
            let moire = object.class == "LITMOI";
            let directional = moire || v.has("CATLIT", "1") && !v.get("ORIENT").is_empty();
            if !directional && sector(v).is_none() {
                let light = all_round_light(v);
                let own = v.translate();
                if self.add(i, light, own).is_some() {
                    self.summary.converted += 1;
                    self.mark_position(i);
                } else {
                    self.drop(i);
                }
                continue;
            }
            if v.has("LITVIS", "7") {
                self.drop(i); // obscured
                continue;
            }
            let place = object.at.map(|p| format!("{} {}", p.x, p.y));
            let mut key = vec![place.unwrap_or_default(), object.class.to_string()];
            for shared in [
                "LITCHR", "SIGGRP", "SIGPER", "HEIGHT", "CATLIT", "EXCLIT", "STATUS",
            ] {
                key.push(v.get(shared).to_string());
            }
            match sectored.iter_mut().find(|(k, _)| *k == key) {
                Some((_, sectors)) => sectors.push(i),
                None => sectored.push((key, vec![i])),
            }
        }
        for (_, objects) in sectored {
            let first = &self.objects[objects[0]];
            let mut characteristics = rhythm(&first.values);
            for &i in &objects {
                let object = &self.objects[i];
                characteristics.push(light_sector(&object.values, object.class == "LITMOI"));
            }
            let mut attributes = vec![Attribute::complex("sectorCharacteristics", characteristics)];
            attributes.extend(light_categories(&first.values));
            let own = first.values.translate();
            let light = converted("LightSectored", attributes);
            let added = self.add(objects[0], light, own);
            for i in objects {
                match added {
                    Some(feature) => {
                        self.became.insert(i, feature);
                        self.summary.converted += 1;
                    }
                    None => self.drop(i),
                }
            }
        }
    }

    /// The feature of the buoy or beacon at each place that has one.
    fn carriers(&self) -> HashMap<(u16, u16), usize> {
        let mut found = HashMap::new();
        for (i, object) in self.objects.iter().enumerate() {
            let class = object.class;
            let carries = class.starts_with("BOY") || class.starts_with("BCN") || class == "LITFLT";
            if carries
                && let Some(at) = object.at
                && let Some(&feature) = self.became.get(&i)
            {
                found.entry((at.x, at.y)).or_insert(feature);
            }
        }
        found
    }

    fn add_topmarks(&mut self) {
        let carriers = self.carriers();
        for i in 0..self.objects.len() {
            if self.objects[i].class != "TOPMAR" {
                continue;
            }
            let v = &self.objects[i].values;
            let mut look = vec![Attribute::simple("topmarkDaymarkShape", topmark_shape(v))];
            look.extend(
                v.list("COLOUR")
                    .map(|colour| Attribute::simple("colour", colour)),
            );
            let bordered = v.get("COLPAT") == "4" && v.remarks("border stripe");
            let pattern = if bordered { "6" } else { v.get("COLPAT") };
            look.push(Attribute::simple("colourPattern", pattern));

            let carrier = self.objects[i]
                .at
                .and_then(|at| carriers.get(&(at.x, at.y)).copied())
                .filter(|&f| {
                    let feature = &self.out.features[f];
                    Catalogue::get().has_attribute(feature.code, "topmark")
                        && !feature.attributes.iter().any(|a| a.code == "topmark")
                });
            if let Some(feature) = carrier {
                self.give(feature, Attribute::complex("topmark", look));
                self.summary.converted += 1;
                continue;
            }
            // On anything else, and for a second one, it is a daymark.
            let mut own = v.translate();
            own.extend(v.described_look());
            if self.add(i, converted("Daymark", look), own).is_some() {
                self.summary.converted += 1;
            } else {
                self.drop(i);
            }
        }
    }

    /// CM93 collects what is mounted on one structure; S-101 links them.
    fn link_equipment(&mut self) {
        for feature in &self.cell.features {
            let members: Vec<usize> = feature
                .related_object_indices
                .iter()
                .filter_map(|&i| self.became.get(&usize::from(i)).copied())
                .collect();
            let Some(&structure) = members
                .iter()
                .find(|&&f| is_structure(self.out.features[f].code))
            else {
                continue;
            };
            let code = self.out.features[structure].code;
            for &equipment in &members {
                let link = Association {
                    code: "StructureEquipment",
                    role: "theEquipment",
                    feature: equipment,
                };
                if carries(code, self.out.features[equipment].code)
                    && !self.out.features[structure].associations.contains(&link)
                {
                    self.out.features[structure].associations.push(link);
                }
            }
        }
    }
}

fn converted(code: &'static str, attributes: Vec<Attribute>) -> Converted {
    Converted { code, attributes }
}

/// Features with none of the attributes of the object they come from.
fn object_is_split(code: &str) -> bool {
    code == "SeabedArea"
}

fn object<'a>(
    class: &'a str,
    values: Values,
    feature: &Cm93Feature,
    cell: &Cell,
    geometry: &mut Geometry,
    out: &mut Dataset,
) -> (Object<'a>, Option<Area>) {
    let mut object = Object {
        class,
        values,
        geometry: Vec::new(),
        at: None,
        outline: Vec::new(),
        primitive: 'n',
    };
    // No use for their geometry.
    if classes::is_redundant(class) {
        return (object, None);
    }
    let mut area = None;
    match feature.geometry_flags & 0x0f {
        1 => {
            object.primitive = 'p';
            object.geometry = geometry.point_feature(feature, out);
            let index = feature.point2d_index.map(usize::from);
            object.at = index.and_then(|i| cell.point2d_records.get(i)).copied();
        }
        2 => {
            object.primitive = 'c';
            object.geometry = geometry.line(feature, out);
        }
        4 => {
            object.primitive = 's';
            let (surface, polygon) = geometry.surface(feature, out);
            object.geometry = surface;
            if let Some(outer) = polygon.rings.first() {
                let step = outer.len().div_ceil(32);
                object.outline = outer.iter().step_by(step).copied().collect();
            }
            area = Some(polygon);
        }
        8 => {
            object.primitive = 'm';
            object.geometry = geometry.soundings(feature, out);
        }
        _ => {}
    }
    (object, area)
}

/// A text without what does not make it another: case, spaces, punctuation.
fn letters(text: &str) -> String {
    let kept = text.chars().filter(|c| c.is_alphanumeric());
    kept.flat_map(char::to_lowercase).collect()
}

/// The sounding datum, where CM93's code for it is one of S-57's.
fn datum(code: &str) -> Option<(&'static str, u8)> {
    Some(match code {
        "1" => ("mean low water springs", 1),
        "2" => ("mean lower low water springs", 2),
        "3" => ("mean sea level", 3),
        "4" => ("lowest low water", 4),
        "5" => ("mean low water", 5),
        "6" => ("lowest low water springs", 6),
        "7" => ("approximate mean low water springs", 7),
        "8" => ("Indian spring low water", 8),
        "9" => ("low water springs", 9),
        "10" => ("approximate lowest astronomical tide", 10),
        "11" => ("nearly lowest low water", 11),
        "12" => ("mean lower low water", 12),
        "13" => ("low water", 13),
        "14" => ("approximate mean low water", 14),
        "15" => ("approximate mean lower low water", 15),
        "19" => ("approximate mean sea level", 19),
        "22" => ("equinoctial spring low water", 22),
        "23" => ("lowest astronomical tide", 23),
        _ => return None,
    })
}

const BUOYS_AND_BEACONS: &[&str] = &[
    "CardinalBeacon",
    "CardinalBuoy",
    "InstallationBuoy",
    "IsolatedDangerBeacon",
    "IsolatedDangerBuoy",
    "LateralBeacon",
    "LateralBuoy",
    "LightFloat",
    "LightVessel",
    "MooringBuoy",
    "SafeWaterBeacon",
    "SafeWaterBuoy",
    "SpecialPurposeGeneralBeacon",
    "SpecialPurposeGeneralBuoy",
];

fn is_structure(code: &str) -> bool {
    BUOYS_AND_BEACONS.contains(&code)
        || matches!(
            code,
            "Landmark" | "OffshorePlatform" | "Pile" | "Dolphin" | "Building" | "SiloTank"
        )
}

/// Whether the catalogue lets `structure` have `equipment`.
fn carries(structure: &str, equipment: &str) -> bool {
    match equipment {
        "LightAllAround"
        | "LightFogDetector"
        | "FogSignal"
        | "RadarTransponderBeacon"
        | "Daymark" => true,
        "LightSectored" => {
            !structure.ends_with("Buoy") && !matches!(structure, "LightFloat" | "LightVessel")
        }
        "LightAirObstruction" => {
            matches!(
                structure,
                "Landmark" | "OffshorePlatform" | "Building" | "SiloTank"
            )
        }
        "RadarStation" => matches!(structure, "Landmark" | "Building"),
        _ => false,
    }
}

/// The two limits of a light's sector, unless it shines all round.
fn sector(v: &Values) -> Option<(f64, f64)> {
    let (one, two) = (v.number("SECTR1")?, v.number("SECTR2")?);
    ((two - one).rem_euclid(360.0) > 0.0).then_some((one, two))
}

/// What the character of a light is, for both kinds of light.
fn rhythm(v: &Values) -> Vec<Attribute> {
    let character = match v.get("LITCHR") {
        // Two or three fixed lights are told as such elsewhere.
        "21" | "22" | "23" | "24" => "1",
        // Interrupted quick lights are no longer told apart.
        "9" => "4",
        "10" => "5",
        "20" => "28",
        other => other,
    };
    let mut parts = vec![Attribute::simple("lightCharacteristic", character)];
    parts.extend(signal_groups(v.get("SIGGRP")));
    if let Some(period) = v.number("SIGPER") {
        parts.push(Attribute::simple("signalPeriod", period));
    }
    parts.extend(signal_sequence(v.get("SIGSEQ")));
    parts
}

fn light_categories(v: &Values) -> Vec<Attribute> {
    let mut found: Vec<_> = v
        .list("CATLIT")
        .map(|c| match c {
            // In CM93 the rear and the front light of a range.
            "2" => "13",
            "3" => "12",
            other => other,
        })
        .map(|c| Attribute::simple("categoryOfLight", c))
        .collect();
    let (count, disposition) = match v.get("LITCHR") {
        "21" => (2, 20),
        "22" => (2, 19),
        "23" => (3, 20),
        "24" => (3, 19),
        _ => return found,
    };
    found.push(Attribute::simple("categoryOfLight", disposition));
    found.push(Attribute::simple("numberOfFeatures", count));
    found
}

fn all_round_light(v: &Values) -> Converted {
    let mut attributes = vec![Attribute::complex("rhythmOfLight", rhythm(v))];
    attributes.extend(light_categories(v));
    let code = if v.has("CATLIT", "6") {
        "LightAirObstruction"
    } else if v.has("CATLIT", "7") {
        "LightFogDetector"
    } else {
        // As the conversion guidance has it, from ten miles on.
        let major = v.number("VALNMR").is_some_and(|range| range >= 10.0);
        attributes.push(Attribute::simple("majorLight", u8::from(major)));
        "LightAllAround"
    };
    attributes.extend(
        v.list("LITVIS")
            .map(|visibility| Attribute::simple("lightVisibility", visibility)),
    );
    converted(code, attributes)
}

fn light_sector(v: &Values, moire: bool) -> Attribute {
    let mut parts: Vec<_> = v
        .list("COLOUR")
        .map(|colour| Attribute::simple("colour", colour))
        .collect();
    if moire || v.has("CATLIT", "1") {
        let mut direction = Vec::new();
        if moire {
            direction.push(Attribute::simple("moireEffect", 1));
        }
        if let Some(orientation) = v.number("ORIENT") {
            direction.push(Attribute::complex(
                "orientation",
                vec![Attribute::simple("orientationValue", orientation)],
            ));
        }
        parts.push(Attribute::complex("directionalCharacter", direction));
    }
    parts.extend(
        v.list("LITVIS")
            .map(|visibility| Attribute::simple("lightVisibility", visibility)),
    );
    if let Some((one, two)) = sector(v) {
        let limit = |code, bearing| {
            Attribute::complex(code, vec![Attribute::simple("sectorBearing", bearing)])
        };
        parts.push(Attribute::complex(
            "sectorLimit",
            vec![limit("sectorLimitOne", one), limit("sectorLimitTwo", two)],
        ));
    }
    if let Some(range) = v.number("VALNMR") {
        parts.push(Attribute::simple("valueOfNominalRange", range));
    }
    Attribute::complex("lightSector", parts)
}

/// The shape of a topmark or daymark; what CM93 has no code for is in the remarks.
fn topmark_shape(v: &Values) -> &str {
    const SHAPES: &[(&str, &str)] = &[
        ("rectangle, horizontal", "20"),
        ("rectangle", "21"),
        ("square", "19"),
        ("triangle, point down", "25"),
        ("triangle", "24"),
        ("trapezium, down", "23"),
        ("trapezium", "22"),
        ("rhombus", "12"),
        ("circle", "26"),
    ];
    match v.get("TOPSHP") {
        "" => {
            let shape = SHAPES.iter().find(|(words, _)| v.remarks(words));
            shape.map_or("", |(_, code)| code)
        }
        shape => shape,
    }
}
