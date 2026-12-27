use kernel::SpaceId;

use crate::SpaceError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpaceKind {
    Study,
    Project,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceName {
    text: String,
    key: String,
}

impl SpaceName {
    pub fn new(text: &str) -> Result<Self, SpaceError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(SpaceError::EmptyName);
        }
        if text.chars().any(char::is_control) {
            return Err(SpaceError::InvalidName);
        }
        // Uppercasing first folds pairs that lowercasing alone keeps apart, such as ß/SS.
        let key = text.to_uppercase().to_lowercase();
        Ok(Self {
            text: text.to_owned(),
            key,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
    pub id: SpaceId,
    pub kind: SpaceKind,
    pub name: SpaceName,
    pub archived: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpaceLink {
    low: SpaceId,
    high: SpaceId,
}

impl SpaceLink {
    pub fn new(one: SpaceId, other: SpaceId) -> Result<Self, SpaceError> {
        if one == other {
            return Err(SpaceError::SelfLink);
        }
        Ok(Self {
            low: one.min(other),
            high: one.max(other),
        })
    }

    pub fn ends(&self) -> (SpaceId, SpaceId) {
        (self.low, self.high)
    }
}
