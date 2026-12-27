#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOffer {
    pub name: String,
    pub size: String,
    pub source: String,
    pub revision: String,
    pub license: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelState {
    Absent,
    Downloading { progress: String },
    Installed,
    Failed { message: String },
}

pub trait ModelHost: Send + Sync {
    fn offer(&self) -> ModelOffer;
    fn state(&self) -> ModelState;
    // Only ever called after the person confirmed the offer.
    fn download(&self);
    fn cancel(&self);
    fn remove(&self) -> Result<(), String>;
}
