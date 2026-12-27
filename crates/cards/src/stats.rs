use crate::{Retention, StudyDay};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observed {
    pub recalled: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    pub desired: Retention,
    pub observed: Option<Observed>,
    // Units already scheduled, per study day starting today; overdue ones count today.
    pub load: Vec<(StudyDay, u32)>,
}
