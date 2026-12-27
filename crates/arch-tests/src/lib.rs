mod metadata;
mod rules;

pub use metadata::read_workspace;
pub use rules::{Dependency, Kind, Package, Rule, Violation, violations};
