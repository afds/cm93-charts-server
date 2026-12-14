//! CM93 class-name → vector-tile layer-name mapping.
//!
//! Port of `LayerMapping()` and `DetermineLayerName()` in `src/cm93/tiler.cpp`.
//! Known S-57 / CM93 class codes map to canonical snake_case layer names that
//! downstream renderers (SignalK, Freeboard, MapLibre styles) expect. Unmapped
//! classes fall back to a lowercased, space-to-underscore form of the class
//! name (or class code, or `"unknown"`).

use cm93_normalize::NormalizedFeature;

/// Look up the canonical layer name for a CM93 class code, or `None` if it
/// isn't in the mapping table.
fn mapped_layer_name(class_name: &str) -> Option<&'static str> {
    // The table is the same set of pairs as the C++ std::map; duplicate keys in
    // the C++ source (e.g. VEGARE) carry identical values, so a flat match is
    // equivalent.
    let name = match class_name {
        "DEPARE" => "depth_areas",
        "M_COVR" => "coverage",
        "DRGARE" => "dredged_areas",
        "SOUNDG" => "soundings",
        "LNDARE" => "land_areas",
        "COALNE" => "coastlines",
        "LIGHTS" => "navigational_lights",
        "BOYSPP" => "special_buoys",
        "BOYGEN" => "general_buoys",
        "WRECKS" => "wrecks",
        "OBSTRN" => "obstructions",
        "RESARE" => "restricted_areas",
        "RCRDEF" => "recommended_routes",
        "ACHARE" => "anchorage_areas",

        "BOYCAR" => "cardinal_buoys",
        "BOYINB" => "installation_buoys",
        "BOYISD" => "isolated_danger_buoys",
        "BOYLAT" => "lateral_buoys",
        "BOYSAW" => "safe_water_buoys",

        "BCNCAR" => "cardinal_beacons",
        "BCNISD" => "isolated_danger_beacons",
        "BCNLAT" => "lateral_beacons",
        "BCNSAW" => "safe_water_beacons",
        "BCNSPP" => "special_purpose_beacons",

        "DEPCNT" => "depth_contours",
        "SBDARE" => "seabed_areas",
        "UWTROC" => "underwater_rocks",

        "BUAARE" => "built_up_areas",
        "LAKARE" => "lake_areas",
        "RIVERS" => "rivers",
        "VEGARE" => "vegetation_areas",
        "FORSTC" => "shoreline_constructs",

        "FAIRWY" => "fairways",
        "NAVLNE" => "navigation_lines",
        "DWRTCL" => "deep_water_routes_centerlines",
        "DWRTPT" => "deep_water_route_parts",
        "RCRTCL" => "recommended_route_centerlines",
        "RECTRC" => "recommended_tracks",
        "PILBOP" => "pilot_boarding",

        "CTNARE" => "caution_areas",
        "OFSPLF" => "offshore_platforms",
        "PIPSOL" => "submarine_pipelines",
        "PIPOHD" => "overhead_pipelines",
        "CBLSUB" => "submarine_cables",
        "CBLOHD" => "overhead_cables",
        "BRIDGE" => "bridges",

        "TSSLPT" => "traffic_separation_parts",
        "TSSCRS" => "traffic_separation_crossings",
        "TSSBND" => "traffic_separation_boundaries",
        "TSEZNE" => "traffic_separation_zones",
        "PRCARE" => "precautionary_areas",
        "FSHZNE" => "fishing_zones",
        "EXEZNE" => "exclusive_economic_zones",
        "COSARE" => "coastline_areas",

        "M_PROD" => "meta_product",
        "M_SOR" => "meta_source",
        "M_QUAL" => "meta_quality",
        "M_NPUB" => "meta_publications",
        "M_NSYS" => "meta_navigation_system",
        "M_ACCY" => "meta_accuracy",
        "M_HDAT" => "meta_horizontal_datum",
        "M_VDAT" => "meta_vertical_datum",
        "M_SDAT" => "meta_sounding_datum",
        "M_CSCL" => "meta_compilation_scale",
        "M_UNIT" => "meta_units",

        "_TEXTO" => "text_objects",
        "_EXTGN" => "extended_features",
        "_M_SOR" => "meta_source_alt",
        "_BCNGN" => "generic_beacons",
        "_BOYGN" => "generic_buoys",
        "_CMAPA" => "cm93_internal_areas",
        "_CMAPL" => "cm93_internal_lines",
        "_SLGTO" => "cm93_internal_slgto",

        "AIRARE" => "airport_areas",
        "AIRPOR" => "airports",

        "ACHBRT" => "anchor_berths",
        "ACHPNT" => "anchor_points",
        "ANCHOR" => "anchorages",

        "BRTFAC" => "berthing_facilities",
        "MORFAC" => "mooring_facilities",
        "MORTRO" => "mooring_trots",

        "BUIREL" => "religious_buildings",
        "BUISGL" => "single_buildings",
        "CHIMNY" => "chimneys",
        "FLASTK" => "flare_stacks",
        "FLGSTF" => "flagstaffs",
        "MONUMT" => "monuments",
        "PYLONS" => "pylons",
        "SILBUI" => "silos",
        "TOWERS" => "towers",
        "WNDMIL" => "windmills",
        "RADDOM" => "radomes",

        "CBLARE" => "cable_areas",
        "PIPARE" => "pipeline_areas",

        "CHAEDG" => "channel_edges",
        "DUNARE" => "dune_areas",
        "DYKARE" => "dyke_areas",
        "DYKCRW" => "dyke_crowns",
        "HILARE" => "hill_areas",
        "LAKSHR" => "lake_shores",
        "LNDELV" => "land_elevations",
        "LNDPLC" => "named_places",
        "LNDRGN" => "land_regions",
        "LNDSTS" => "land_settlements",
        "NATARE" => "natural_areas",
        "PINGOS" => "pingos",
        "RIVBNK" => "river_banks",
        "SLOGRD" => "sloping_ground",
        "SLOTOP" => "slope_tops",
        "WATFAL" => "waterfalls",
        "WEDKLP" => "kelp_areas",

        "CRANES" => "cranes",
        "DAMCON" => "dams",
        "FNCLNE" => "fences",
        "GATCON" => "gates",
        "SLCONS" => "shoreline_constructions",

        "DEFWAT" => "default_water",
        "DRYDOC" => "dry_docks",
        "FLODOC" => "floating_docks",
        "DOCARE" => "dock_areas",
        "LOKBSN" => "lock_basins",
        "PONTON" => "pontoons",
        "SLIPWY" => "slipways",
        "DPWTRT" => "deep_water_routes",
        "ICEARE" => "ice_areas",
        "ICNARE" => "incineration_areas",

        "DIFFUS" => "diffusers",
        "DMPGRD" => "dumping_grounds",
        "FSHFAC" => "fishing_facilities",
        "FSHGRD" => "fishing_grounds",
        "FSHHAV" => "fishing_havens",
        "OFSPRD" => "offshore_production_areas",
        "OILBAR" => "oil_barriers",
        "PRDINS" => "production_installations",
        "SPOGRD" => "spoil_grounds",
        "SPRING" => "springs",
        "WATTUR" => "water_turbulence",

        "FOGSIG" => "fog_signals",
        "LITFLT" => "light_floats",
        "LITHOU" => "light_houses",
        "LITMOI" => "minor_lights",
        "LITVES" => "light_vessels",
        "RADRFL" => "radar_reflectors",
        "RADSTA" => "radar_stations",
        "RDOCAL" => "radio_calling_in_points",
        "RDOSTA" => "radio_stations",
        "RTPBCN" => "radio_transponder_beacons",
        "SISTAT" => "signal_stations_traffic",
        "SISTAW" => "signal_stations_warning",
        "TOPMAR" => "topmarks",
        "DISMAR" => "distance_marks",

        "CONZNE" => "contiguous_zones",
        "CTSARE" => "control_areas",
        "CUSZNE" => "customs_zones",
        "FRPARE" => "free_port_areas",
        "HRBARE" => "harbour_areas",
        "HRBFAC" => "harbour_facilities",
        "ITDARE" => "intertidal_areas",
        "MIPARE" => "military_practice_areas",
        "RMPARE" => "ramp_areas",
        "SEAARE" => "sea_areas",
        "TESARE" => "territorial_seas",
        "TSSRON" => "traffic_separation_roundabouts",
        "TSSSYS" => "traffic_separation_systems",
        "TSELNE" => "traffic_separation_lines",

        "CANALS" => "canals",
        "CANBNK" => "canal_banks",
        "CAUSWY" => "causeways",
        "FERYRT" => "ferry_routes",
        "RAILWY" => "railways",
        "ROADPT" => "road_parts",
        "RUNWAY" => "runways",
        "TIDEWY" => "tideways",

        "MARCUL" => "marine_culture",

        "RADLNE" => "radio_lines",
        "RANGES" => "ranges",
        "RCTLPT" => "route_control_points",
        "RSCSTA" => "rescue_stations",

        "NAMFIX" => "name_fixes",
        "NAMFLO" => "name_flows",
        "STSLNE" => "strait_lines",
        "SUBTLN" => "submarine_tunnels",
        "TWRTPT" => "two_way_route_parts",

        "GRIDRN" => "gridirons",
        "SNDWAV" => "sand_waves",

        "CAIRNS" => "cairns",
        "CEMTRY" => "cemeteries",
        "CGUSTA" => "coastguard_stations",
        "CHKPNT" => "checkpoints",
        "CHNWIR" => "chain_wires",
        "CTRPNT" => "control_points",
        "HULKES" => "hulks",
        "LOCMAG" => "local_magnetic_anomalies",
        "LOGPON" => "log_ponds",
        "MSTCON" => "mast_conspicuous",
        "PILPNT" => "pile_points",
        "RAPIDS" => "rapids",
        "SLTPAN" => "salt_pans",
        "SMCFAC" => "small_craft_facilities",
        "SPLARE" => "special_areas",
        "SQUARE" => "squares",
        "TELPHC" => "telephone_lines",
        "TNKCON" => "tanks_conspicuous",
        "TNLENT" => "tunnel_entrances",
        "TREPNT" => "tree_points",
        "WIRLNE" => "wire_lines",
        "ZEMCNT" => "zone_of_confidence",

        "$AREAS" => "render_areas",
        "$LINES" => "render_lines",
        "$COMPS" => "render_compositions",
        "$CSYMB" => "render_symbols",
        "$CLOLN" => "render_color_lines",
        "$NTEXT" => "render_named_text",
        "$SHABL" => "render_shading",
        "$TEXTS" => "render_texts",

        _ => return None,
    };
    Some(name)
}

/// Lowercase and replace spaces with underscores. Mirrors
/// `ToLowerCaseAndNormalize`.
fn to_lowercase_and_normalize(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c == ' ' {
                '_'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

/// Determine the layer name for a normalized feature: mapped name, else
/// normalized class name, else normalized class code, else `"unknown"`.
pub fn determine_layer_name(feature: &NormalizedFeature) -> String {
    if !feature.class_name.is_empty() {
        if let Some(mapped) = mapped_layer_name(&feature.class_name) {
            return mapped.to_string();
        }
        return to_lowercase_and_normalize(&feature.class_name);
    }
    if !feature.class_code.is_empty() {
        return to_lowercase_and_normalize(&feature.class_code);
    }
    "unknown".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm93_normalize::NormalizedFeature;

    fn feature_with(class_name: &str, class_code: &str) -> NormalizedFeature {
        NormalizedFeature {
            class_name: class_name.to_string(),
            class_code: class_code.to_string(),
            ..NormalizedFeature::default()
        }
    }

    #[test]
    fn mapped_classes_use_canonical_names() {
        assert_eq!(
            determine_layer_name(&feature_with("DEPARE", "42")),
            "depth_areas"
        );
        assert_eq!(
            determine_layer_name(&feature_with("M_COVR", "1")),
            "coverage"
        );
    }

    #[test]
    fn unmapped_class_name_is_normalized() {
        assert_eq!(
            determine_layer_name(&feature_with("FOO BAR", "9")),
            "foo_bar"
        );
    }

    #[test]
    fn falls_back_to_class_code_then_unknown() {
        assert_eq!(determine_layer_name(&feature_with("", "AB CD")), "ab_cd");
        assert_eq!(determine_layer_name(&feature_with("", "")), "unknown");
    }
}
