mod repository;
mod scope;
mod service;
mod space;

pub use repository::{SpaceRepository, SpaceRepositoryError};
pub use scope::SearchScope;
pub use service::{SpaceError, Spaces};
pub use space::{Space, SpaceKind, SpaceLink, SpaceName};

#[cfg(doctest)]
#[doc = include_str!("../search_scope.md")]
struct SearchScopeIsOnlyCreatedHere;
