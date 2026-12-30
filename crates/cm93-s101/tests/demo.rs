//! Converts the charts in `demo/`, which unlike real CM93 data can be in the
//! repository.

use std::path::Path;

use cm93_decode::Dictionary;
use cm93_s101::{Options, convert_dataset};

#[test]
fn converts_every_demo_chart() {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
    let mut dictionary = Dictionary::default();
    assert!(dictionary.load(&demo));
    let out = std::env::temp_dir().join(format!("cm93-s101-demo-{}", std::process::id()));
    let options = Options {
        bounds: None,
        threads: 1,
    };
    let report = convert_dataset(&demo, &dictionary, &out, &options, |_, _| {});
    std::fs::remove_dir_all(&out).unwrap();
    assert_eq!(report.unwrap().datasets, 4);
}
