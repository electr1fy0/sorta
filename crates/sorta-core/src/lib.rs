//! Everything Sorta does without a user interface: rules, scanning, hashing and planning.
//!
//! Start with [`Sorta::plan`]. It reads a folder and proposes changes without making any.
//! [`Sorta::apply`] makes them, and [`Sorta::undo_plan`] proposes the way back.

mod across;
mod actions;
pub mod case;
mod compile;
pub mod conditions;
pub mod config;
mod document;
mod dropped;
mod duplicates;
mod elsewhere;
mod error;
mod folders;
mod guard;
mod hash;
pub mod i18n;
pub mod ignore;
mod legacy;
mod linked;
pub mod names;
mod notices;
mod past;
pub mod paths;
mod places;
mod plan;
mod platform;
mod previews;
mod review;
mod rewind;
mod scan;
mod sorta;
mod templates;
mod together;
mod transactions;
mod trash;
mod watch;

pub use across::{Across, Same, apart, full_path, own, owner};
pub use actions::{Extras, run_command};
pub use duplicates::Member;
pub use elsewhere::{is_elsewhere, shown};
pub use error::{Error, Result};
pub use hash::write_atomic;
pub use past::{FileNow, Past, Place};
pub use places::{refused_folder, refused_rule};
pub use plan::{
    DuplicateGroup, Fingerprint, FolderCopy, Kind, Mode, Operation, Plan, Progress, Skipped, rule_behind, rule_text,
};
pub use platform::{HAS_TAGS, is_here};
pub use review::review_token;
pub use rewind::{Loose, Rewind, Stop, Then, Trace};
pub use sorta::{ConfigDocument, Job, Request, Rules, Sorta, Trial, Trying, Verdict, count_files, count_items};
pub use sorta_convert::Format;
pub use templates::Template;
pub use transactions::{Record, Status};
pub use watch::Watch;
