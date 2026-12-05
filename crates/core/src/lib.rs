//! Finance logic: the canonical model built from the ledger, and the reports
//! and decisions every screen shows. A Rust port of the old Python service;
//! each module names the Python module it replaces.

pub mod adjustments;
pub mod ai;
pub mod alerts;
pub mod allocation;
pub mod bank_sync;
pub mod bill_forecast;
pub mod brief;
pub mod budget;
pub mod cash;
pub mod catalog;
pub mod closure;
pub mod context;
pub mod daily;
pub mod dashboard;
pub mod day_summary;
pub mod events;
pub mod forecast;
pub mod forecast_model;
pub mod goals;
pub mod groups;
pub mod limits;
pub mod load;
pub mod manage;
pub mod model;
pub mod outlook;
pub mod period;
pub mod personal;
pub mod plans;
pub mod plot;
pub mod push;
pub mod pyfmt;
pub mod rafael;
pub mod reporting;
pub mod review;
pub mod service;
pub mod spending_email;
pub mod subscriptions;
pub mod text;
pub mod timing;
pub mod transfers;
pub mod trends;
pub mod ui_layout;
pub mod wishes;
pub mod writes;

pub use context::Ctx;
pub use load::Snapshot;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] this_is_giedrius_storage::Error),
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("stored value is not valid: {0}")]
    Invalid(String),
    /// A request the owner can fix; the message is shown as is.
    #[error("{0}")]
    Rejected(String),
}

pub type Result<T> = std::result::Result<T, Error>;
