use crate::backup_host::{Cloud, Report};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agenda {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CalendarOverview {
    pub link: Cloud,
    pub working: Option<String>,
    pub cancellable: bool,
    pub report: Option<Report>,
    pub calendars: Option<Vec<Agenda>>,
    pub updated: Option<String>,
}

// Every call returns at once: the network is used on another thread and reported through `overview`.
pub trait CalendarHost: Send + Sync {
    fn overview(&self) -> CalendarOverview;
    fn busy(&self) -> bool;
    fn connect(&self);
    fn disconnect(&self);
    fn cancel(&self);
    fn list(&self);
    fn refresh(&self);
    fn refresh_if_due(&self);
    // Writes what was read, on the calling thread; true when the data may have changed.
    fn collect(&self) -> bool;
    fn shutdown(&self);
}
