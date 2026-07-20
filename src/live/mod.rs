pub mod attach;
pub mod capture;
pub mod discover;
pub mod error;
pub mod watch;

pub use attach::{LiveEvaluator, LiveSession};
pub use discover::{find_target_page, find_target_page_at, InspectorPage};
pub use watch::watch_for_changes;
