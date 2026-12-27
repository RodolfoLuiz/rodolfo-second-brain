use adapter_sqlite::{Database, OpenError};
use adapter_system::DataRoot;
use backup::AreaError;

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("{0}")]
    Restore(#[from] AreaError),
    #[error("{0}")]
    Open(#[from] OpenError),
}

// A pending exchange is settled before anything can create or open a database.
pub fn open_data(root: &DataRoot) -> Result<Database, DataError> {
    root.recover()?;
    Ok(Database::open(&root.database())?)
}
