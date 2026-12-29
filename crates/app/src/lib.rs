mod assistant;
mod backup;
mod calendar;
mod classes;
mod compose;
mod data;
mod google_setup;
mod mcp;
mod model;
mod projects;
mod reach;
mod studies;
#[cfg(debug_assertions)]
mod test_model;
mod training;

pub use backup::{BackupCenter, BackupParts, GoogleSetup, Waits};
pub use calendar::CalendarCenter;
pub use classes::{LiveClassNotes, ReadingClasses, SpacesClasses};
pub use compose::{Layout, LogJournal, compose, home_folder, log_panics_without_their_message, webview_overrides};
pub use data::{DataError, open_data};
pub use mcp::{Mcp, compose_mcp};
pub use projects::{LiveProjectNotes, SpacesProjects};
pub use reach::{ReadingStudies, SpacesReach};
pub use studies::CardStudies;
pub use training::{IsolatedTrainer, TRAINER_ARGUMENT, serve_training};

// Set on the process started after a restore, which waits for the old one to leave.
pub const RELAUNCHED: &str = "BRAIN_RELAUNCH";
