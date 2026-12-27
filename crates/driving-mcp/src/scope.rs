use std::path::Path;
use std::sync::{Mutex, PoisonError};

use kernel::SpaceId;
use spaces::{Space, SpaceError, SpaceName, Spaces};

use crate::refusal::Refusal;

// The scope given by the repository the server starts in, used when none is configured.
pub trait RepositoryScope {
    fn spaces(&self, directory: &Path) -> Vec<String>;
}

pub struct NoRepositoryScope;

impl RepositoryScope for NoRepositoryScope {
    fn spaces(&self, _: &Path) -> Vec<String> {
        Vec::new()
    }
}

// First resolution holds: a rename cannot hand the connection another space.
pub(crate) struct Scope {
    configured: Vec<(String, Mutex<Option<SpaceId>>)>,
}

impl Scope {
    pub fn new(configured: &[String]) -> Self {
        Self {
            configured: configured.iter().map(|one| (one.clone(), Mutex::new(None))).collect(),
        }
    }

    pub fn authorized(&self, spaces: &Spaces<'_>) -> Result<Vec<Space>, Refusal> {
        if self.configured.is_empty() {
            return Err(Refusal::new(
                "no_scope",
                "Nenhum espaço foi autorizado nesta conexão. Inicie o servidor dentro de um repositório ligado a \
                 um projeto (no app, abra o projeto e use \"Ligar repositório\") ou configure --space <nome ou \
                 identificador>, repetindo a opção para autorizar mais de um. Detalhes em docs/mcp.md.",
            ));
        }
        let all = spaces.list()?;
        let mut found: Vec<Space> = Vec::new();
        for (configured, resolved) in &self.configured {
            let mut resolved = resolved.lock().unwrap_or_else(PoisonError::into_inner);
            let id = match *resolved {
                Some(id) => id,
                None => match named(&all, configured)? {
                    Some(id) => *resolved.insert(id),
                    None => continue,
                },
            };
            // Links widen searches, never what a connection may list, read or write.
            let id = match spaces.search_scope(id) {
                Ok(scope) => scope.origin(),
                Err(SpaceError::Archived | SpaceError::NotFound) => continue,
                Err(error) => return Err(error.into()),
            };
            if found.iter().all(|space| space.id != id) {
                found.extend(all.iter().find(|space| space.id == id).cloned());
            }
        }
        if found.is_empty() {
            return Err(Refusal::new(
                "no_scope",
                "Nenhum dos espaços indicados em --space existe e está ativo. Confira os nomes no app.",
            ));
        }
        Ok(found)
    }

    pub fn choose(&self, spaces: &Spaces<'_>, asked: Option<&str>) -> Result<SpaceId, Refusal> {
        let authorized = self.authorized(spaces)?;
        let listed = || {
            let names: Vec<String> = authorized
                .iter()
                .map(|space| format!("\"{}\" ({})", space.name.as_str(), space.id))
                .collect();
            names.join(", ")
        };
        match asked {
            None => match authorized.as_slice() {
                [only] => Ok(only.id),
                _ => Err(Refusal::new(
                    "space_required",
                    format!("Indique o campo space. Espaços autorizados: {}.", listed()),
                )),
            },
            // The answer is the same for a space that does not exist and for one out of reach.
            Some(asked) => named(&authorized, asked).ok().flatten().ok_or_else(|| {
                Refusal::new(
                    "not_authorized",
                    format!(
                        "Espaço não autorizado nesta conexão. Espaços autorizados: {}.",
                        listed()
                    ),
                )
            }),
        }
    }
}

fn named(spaces: &[Space], asked: &str) -> Result<Option<SpaceId>, Refusal> {
    if let Ok(id) = asked.parse::<SpaceId>() {
        return Ok(spaces.iter().find(|space| space.id == id).map(|space| space.id));
    }
    let Ok(name) = SpaceName::new(asked) else {
        return Ok(None);
    };
    let mut matches: Vec<&Space> = spaces.iter().filter(|space| space.name.key() == name.key()).collect();
    if matches.iter().any(|space| !space.archived) {
        matches.retain(|space| !space.archived);
    }
    match matches.as_slice() {
        [] => Ok(None),
        [only] => Ok(Some(only.id)),
        _ => Err(Refusal::new(
            "ambiguous_space",
            "Há mais de um espaço com esse nome; use o identificador.",
        )),
    }
}
