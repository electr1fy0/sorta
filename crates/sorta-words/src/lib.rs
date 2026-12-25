//! Reads what someone types, such as `PDFs in Downloads to Work`, and says what to do. The app's ⌘K bar, its rule
//! builder and the `sorta` command all read words here, so that they never disagree.

mod ask;
mod once;
pub mod sentence;
mod spots;

pub use ask::{Ask, Split, question};
pub use once::{Planned, plan_once, roots};
pub use spots::{
    Meant, Spot, Spots, Understood, as_sentence, folders_of, longer_name, meant, name_of, understand, understand_in,
};
