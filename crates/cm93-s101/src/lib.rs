//! Converts CM93 charts to S-101, the IHO's successor to S-57.
//!
//! One CM93 cell becomes one dataset. [`convert_dataset`] converts a whole
//! directory to an S-100 exchange set; [`convert_cell`] does a single cell.
//!
//! The result can be drawn by the IHO's portrayal catalogue. It is not a valid
//! ENC: it is unsigned, it is not from a hydrographic office, and what CM93 does
//! not tell is marked as unknown.

mod attributes;
mod catalogue;
mod classes;
mod convert;
mod dataset;
mod exchange_set;
mod geometry;
mod iso8211;

pub use convert::{Band, ConvertedCell, Summary, convert_cell};
pub use dataset::{Attribute, Dataset, Feature};
pub use exchange_set::{Error, Options, Report, convert_dataset};
