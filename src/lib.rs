//! legato: seamless data flows, backed by Git. Today it reads and writes
//! DSS projects through their public API.
//!
//! Everything that needs data or logic is computed in process and reaches the
//! native window ready to paint: the flow layout arrives as final coordinates.

pub mod app;
pub mod config;
pub mod doc;
pub mod dss;
pub mod gojson;
pub mod i18n;
pub mod journal;
pub mod layout;
pub mod model;
pub mod secret;
pub mod snowflake;
pub mod ui;
