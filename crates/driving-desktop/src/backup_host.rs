// What the backup screen needs from the composition root; the screen never sees credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Folder,
    Drive,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Cloud {
    #[default]
    NoClient,
    Disconnected,
    Connected,
    Reconnect,
    VaultFailed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBackup {
    pub id: String,
    pub when: String,
    pub size: String,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub place: Place,
    pub backups: Vec<StoredBackup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub when: String,
    pub size: String,
    pub contents: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub text: String,
    pub failure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Previous {
    pub id: String,
    pub when: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overview {
    pub folder: String,
    pub client_id: String,
    pub cloud: Cloud,
    pub last_folder: Option<String>,
    pub last_drive: Option<String>,
    pub daily_failure: Option<String>,
    pub working: Option<String>,
    pub cancellable: bool,
    pub report: Option<Report>,
    pub listing: Option<Listing>,
    pub ready: Option<Ready>,
    pub previous: Vec<Previous>,
}

// Only `restore` and `revert` block: everything else returns at once and reports through `overview`.
pub trait BackupHost: Send + Sync {
    fn overview(&self) -> Overview;
    fn set_folder(&self, folder: &str);
    fn back_up(&self, place: Place);
    fn list(&self, place: Place);
    fn prepare(&self, place: Place, id: &str);
    fn discard(&self);
    fn save_client(&self, client_id: &str, client_secret: &str);
    fn connect(&self);
    fn disconnect(&self);
    fn cancel(&self);
    fn restore(&self) -> Result<(), String>;
    fn revert(&self, previous: &str) -> Result<(), String>;
    fn relaunch(&self);
    fn start_daily(&self);
    fn shutdown(&self);
    fn take_notice(&self, model_installed: bool) -> Option<String>;
}
