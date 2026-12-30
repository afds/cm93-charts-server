//! A CM93 directory as an S-100 exchange set: a folder of datasets with a catalogue.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use cm93_decode::{Cell, Dictionary, discover_cells, load_bounds, load_cell};
use cm93_normalize::{edition_date, feature_attributes};

use crate::convert::{Band, ConvertedCell, Summary, convert_cell};
use crate::dataset::{COORDINATE_FACTOR, Dataset, RecordType};

/// The four characters S-101 file names have for who made them.
const PRODUCER: &str = "CM93";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no CM93 cells found under {0}")]
    NoCells(PathBuf),
    #[error("{0} exists already")]
    Exists(PathBuf),
    #[error("cannot write {0}: {1}")]
    Write(PathBuf, io::Error),
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Only cells reaching into this area: west, south, east, north in degrees.
    pub bounds: Option<[f64; 4]>,
    /// How many cells to convert at once; 0 for as many as there are processors.
    pub threads: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Datasets written.
    pub datasets: usize,
    /// Cells that cannot be read.
    pub unreadable: usize,
    /// Cells without any coverage, which are left out.
    pub empty: usize,
    /// Cells left out because an object has more to it than S-101 can hold.
    pub too_large: usize,
    /// Size of the datasets.
    pub bytes: u64,
    /// The largest dataset.
    pub largest: u64,
    pub summary: Summary,
}

struct Entry {
    file_name: String,
    date: String,
    minimum_scale: Option<u32>,
    optimum_scale: u32,
    /// West, south, east, north.
    bounds: [f64; 4],
}

/// Convert the charts in `source` to an exchange set in `out`, which gets a folder
/// `S100_ROOT`. `progress` is told how many cells of how many are done.
pub fn convert_dataset(
    source: &Path,
    dictionary: &Dictionary,
    out: &Path,
    options: &Options,
    progress: impl Fn(usize, usize) + Sync,
) -> Result<Report, Error> {
    let cells = cells_in(source, options.bounds);
    if cells.is_empty() {
        return Err(Error::NoCells(source.to_path_buf()));
    }
    let root = out.join("S100_ROOT");
    if root.exists() {
        return Err(Error::Exists(root));
    }
    let files = root.join("S-101").join("DATASET_FILES");
    fs::create_dir_all(&files).map_err(|e| Error::Write(files.clone(), e))?;

    let threads = match options.threads {
        0 => std::thread::available_parallelism().map_or(1, usize::from),
        n => n,
    };
    let next = AtomicUsize::new(0);
    let done = Mutex::new((Report::default(), Vec::new(), None::<Error>));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(editions) = cells.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let result = convert_editions(editions, dictionary, &files);
                    let mut done = done.lock().unwrap();
                    let (report, entries, error) = &mut *done;
                    match result {
                        Ok(Outcome::Written(entry, bytes, summary)) => {
                            report.datasets += 1;
                            report.bytes += bytes;
                            report.largest = report.largest.max(bytes);
                            report.summary.add(summary);
                            entries.push(entry);
                        }
                        Ok(Outcome::Unreadable) => report.unreadable += 1,
                        Ok(Outcome::Empty) => report.empty += 1,
                        Ok(Outcome::TooLarge) => report.too_large += 1,
                        Err(e) => {
                            *error = Some(e);
                            next.store(cells.len(), Ordering::Relaxed);
                        }
                    }
                    progress(
                        report.datasets + report.unreadable + report.empty + report.too_large,
                        cells.len(),
                    );
                }
            });
        }
    });
    let (report, mut entries, error) = done.into_inner().unwrap();
    if let Some(error) = error {
        return Err(error);
    }
    entries.sort_by(|a: &Entry, b| a.file_name.cmp(&b.file_name));
    let catalogue = root.join("CATALOG.XML");
    fs::write(&catalogue, catalogue_xml(&entries)).map_err(|e| Error::Write(catalogue, e))?;
    Ok(report)
}

/// The cells of a directory, each with all its editions: a dataset can hold the
/// same cell more than once, in different folders.
fn cells_in(source: &Path, bounds: Option<[f64; 4]>) -> Vec<Vec<PathBuf>> {
    let mut by_name: BTreeMap<OsString, Vec<PathBuf>> = BTreeMap::new();
    for path in discover_cells(source) {
        if let Some(wanted) = bounds
            && !load_bounds(&path).is_ok_and(|cell| overlap(cell, wanted))
        {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_os_string();
        by_name.entry(name).or_default().push(path);
    }
    by_name.into_values().collect()
}

/// Whether two areas meet. One that ends west of where it starts crosses the
/// antimeridian.
fn overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    let unrolled = |[west, _, east, _]: [f64; 4]| {
        if west <= east {
            (west, east)
        } else {
            (west, east + 360.0)
        }
    };
    let ((aw, ae), (bw, be)) = (unrolled(a), unrolled(b));
    let across = [-360.0, 0.0, 360.0]
        .iter()
        .any(|turn| aw + turn <= be && bw <= ae + turn);
    across && a[1] <= b[3] && b[1] <= a[3]
}

enum Outcome {
    Written(Entry, u64, Summary),
    Unreadable,
    Empty,
    TooLarge,
}

/// Convert the most recent edition of a cell.
fn convert_editions(
    editions: &[PathBuf],
    dictionary: &Dictionary,
    folder: &Path,
) -> Result<Outcome, Error> {
    let readable = editions
        .iter()
        .filter_map(|path| load_cell(path).ok())
        .map(|loaded| loaded.into_cell());
    let mut newest: Option<(Option<String>, Cell)> = None;
    for cell in readable {
        // Dates only matter where there is a choice.
        let date = (editions.len() > 1).then(|| date_of(&cell, dictionary));
        let date = date.flatten();
        if newest.as_ref().is_none_or(|(best, _)| date > *best) {
            newest = Some((date, cell));
        }
    }
    let Some((_, cell)) = newest else {
        return Ok(Outcome::Unreadable);
    };

    let path = &editions[0];
    let text = |part: Option<&OsStr>| dataset_name(part.unwrap_or_default());
    let letter = text(path.extension());
    let file_name = format!("101{PRODUCER}{}{letter}.000", text(path.file_stem()));
    let band = Band::new(letter.chars().next().unwrap_or('?'));
    let Some(converted) = convert_cell(&cell, dictionary, band, &file_name) else {
        return Ok(Outcome::Empty);
    };
    let ConvertedCell {
        dataset,
        band,
        optimum_scale,
        summary,
    } = converted;
    let Ok(bytes) = dataset.encode() else {
        return Ok(Outcome::TooLarge);
    };
    let target = folder.join(&file_name);
    fs::write(&target, &bytes).map_err(|e| Error::Write(target, e))?;
    let entry = Entry {
        bounds: coverage_bounds(&dataset),
        date: dataset.date,
        file_name,
        minimum_scale: band.minimum_scale,
        optimum_scale,
    };
    Ok(Outcome::Written(entry, bytes.len() as u64, summary))
}

/// `name` in the characters S-101 file names can have.
fn dataset_name(name: &OsStr) -> String {
    let allowed = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    name.to_string_lossy()
        .chars()
        .map(allowed)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn date_of(cell: &Cell, dictionary: &Dictionary) -> Option<String> {
    let attributes: Vec<_> = cell
        .features
        .iter()
        .flat_map(|f| feature_attributes(dictionary, f))
        .collect();
    edition_date(&attributes).map(str::to_string)
}

/// The box around where a dataset has data.
fn coverage_bounds(dataset: &Dataset) -> [f64; 4] {
    let mut bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let covered = dataset.features.iter().filter(|f| f.code == "DataCoverage");
    let mut open: Vec<_> = covered.flat_map(|f| f.geometry.clone()).collect();
    while let Some(r) = open.pop() {
        let index = r.id as usize - 1;
        match r.record {
            RecordType::Surface => open.extend(&dataset.surfaces[index]),
            RecordType::CompositeCurve => open.extend(&dataset.composites[index]),
            RecordType::Curve => {
                for p in &dataset.curves[index].coordinates {
                    let (lon, lat) = (
                        f64::from(p.lon) / COORDINATE_FACTOR,
                        f64::from(p.lat) / COORDINATE_FACTOR,
                    );
                    bounds[0] = bounds[0].min(lon);
                    bounds[1] = bounds[1].min(lat);
                    bounds[2] = bounds[2].max(lon);
                    bounds[3] = bounds[3].max(lat);
                }
            }
            _ => {}
        }
    }
    // The few overview cells across the antimeridian. A box that ends west of where
    // it starts makes Freeboard-SK drop the whole chart; the overview is not missed
    // on the far side, where cells of a larger scale begin.
    bounds[2] = bounds[2].min(180.0);
    bounds
}

/// The exchange catalogue (S-100 Part 17). Nothing in it needs
/// escaping: dates are digits and file names come from [`dataset_name`].
fn catalogue_xml(entries: &[Entry]) -> String {
    let newest = entries.iter().map(|e| e.date.as_str()).max().unwrap_or("");
    let day = |date: &str| match date.len() {
        8 => format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..]),
        _ => "1970-01-01".to_string(),
    };
    let mut xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<S100XC:S100_ExchangeCatalogue xmlns:S100XC="http://www.iho.int/s100/xc/5.2" xmlns:gex="http://standards.iso.org/iso/19115/-3/gex/1.0" xmlns:gco="http://standards.iso.org/iso/19115/-3/gco/1.0">
  <S100XC:identifier>
    <S100XC:identifier>CM93</S100XC:identifier>
    <S100XC:dateTime>{}T00:00:00Z</S100XC:dateTime>
  </S100XC:identifier>
  <S100XC:exchangeCatalogueName>CATALOG.XML</S100XC:exchangeCatalogueName>
  <S100XC:exchangeCatalogueDescription>Converted from CM93. Not for navigation.</S100XC:exchangeCatalogueDescription>
  <S100XC:datasetDiscoveryMetadata>
"#,
        day(newest)
    );
    for e in entries {
        let [west, south, east, north] = e.bounds;
        let minimum = e.minimum_scale.map_or(String::new(), |s| {
            format!("        <S100XC:minimumDisplayScale>{s}</S100XC:minimumDisplayScale>\n")
        });
        xml.push_str(&format!(
            r#"    <S100XC:S100_DatasetDiscoveryMetadata>
      <S100XC:fileName>file:/S-101/DATASET_FILES/{file}</S100XC:fileName>
      <S100XC:compressionFlag>false</S100XC:compressionFlag>
      <S100XC:dataProtection>false</S100XC:dataProtection>
      <S100XC:copyright>true</S100XC:copyright>
      <S100XC:purpose>newDataset</S100XC:purpose>
      <S100XC:notForNavigation>true</S100XC:notForNavigation>
      <S100XC:editionNumber>1</S100XC:editionNumber>
      <S100XC:issueDate>{date}</S100XC:issueDate>
      <S100XC:boundingBox>
        <gex:westBoundLongitude><gco:Decimal>{west:.7}</gco:Decimal></gex:westBoundLongitude>
        <gex:eastBoundLongitude><gco:Decimal>{east:.7}</gco:Decimal></gex:eastBoundLongitude>
        <gex:southBoundLatitude><gco:Decimal>{south:.7}</gco:Decimal></gex:southBoundLatitude>
        <gex:northBoundLatitude><gco:Decimal>{north:.7}</gco:Decimal></gex:northBoundLatitude>
      </S100XC:boundingBox>
      <S100XC:productSpecification>
        <S100XC:name>S-101</S100XC:name>
        <S100XC:version>2.1.0</S100XC:version>
        <S100XC:productIdentifier>S-101</S100XC:productIdentifier>
        <S100XC:number>1</S100XC:number>
      </S100XC:productSpecification>
      <S100XC:dataCoverage>
        <S100XC:optimumDisplayScale>{optimum}</S100XC:optimumDisplayScale>
        <S100XC:maximumDisplayScale>{maximum}</S100XC:maximumDisplayScale>
{minimum}      </S100XC:dataCoverage>
    </S100XC:S100_DatasetDiscoveryMetadata>
"#,
            file = e.file_name,
            date = day(&e.date),
            optimum = e.optimum_scale,
            maximum = e.optimum_scale / 2,
        ));
    }
    xml.push_str("  </S100XC:datasetDiscoveryMetadata>\n</S100XC:S100_ExchangeCatalogue>\n");
    xml
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_hold_nothing_special() {
        assert_eq!(dataset_name(OsStr::new("a&<\u{e9}b1")), "A___B1");
    }

    #[test]
    fn areas_meet_across_the_antimeridian() {
        let fiji = [176.0, -20.0, -178.0, -16.0];
        assert!(overlap(fiji, [-179.0, -18.0, -170.0, -17.0]));
        assert!(overlap([177.0, -18.0, 178.0, -17.0], fiji));
        assert!(!overlap(fiji, [0.0, -18.0, 10.0, -17.0]));
        assert!(!overlap(fiji, [177.0, 0.0, 178.0, 1.0]));
    }
}
