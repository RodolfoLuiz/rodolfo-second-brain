use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use adapter_llm::{ClaudeCode, ClaudeCodeConfig};
use adapter_sqlite::{Database, SqliteSettings};
use brain::Embedder;
use driving_desktop::assistant::Assistant;
use driving_desktop::card_meaning::CardMeaning;
use driving_desktop::search::ModelLease;
use kernel::{Clock, IdGenerator};
use sync::{DEFAULT_PROVIDER, Providers};

use crate::Layout;

const MCP_SERVER: &str = "rodolfo-second-brain-mcp.exe";

fn claude_override() -> Option<PathBuf> {
    std::env::var_os("BRAIN_TEST_CLAUDE")
        .filter(|_| cfg!(debug_assertions))
        .map(PathBuf::from)
}

pub(crate) fn assistant(
    database: &Database,
    layout: &Layout,
    studies: Arc<dyn cards::Studies>,
    clock: &Arc<dyn Clock>,
    ids: &Arc<dyn IdGenerator>,
    embedder: Arc<dyn Embedder>,
) -> Assistant {
    let beside = std::env::current_exe().ok();
    let beside = beside.and_then(|executable| Some(executable.parent()?.join(MCP_SERVER)));
    let scratch = layout.root.join("llm");
    let claude = Arc::new(ClaudeCode::new(ClaudeCodeConfig {
        executable: claude_override(),
        mcp_server: beside.unwrap_or_else(|| MCP_SERVER.into()),
        mcp_arguments: vec![OsString::from("--home"), layout.root.clone().into_os_string()],
        scratch: scratch.clone(),
        environment: std::env::vars_os().collect(),
    }));
    let mut providers = Providers::default();
    providers.register_cards(DEFAULT_PROVIDER, claude.clone());
    providers.register_concepts(DEFAULT_PROVIDER, claude.clone());
    let model_lease = Arc::new(ModelLease::default());
    let meaning = Arc::new(CardMeaning::new(Arc::clone(&embedder), Arc::clone(&model_lease)));
    Assistant {
        queue: Arc::new(database.sync_queue()),
        drafts: Arc::new(database.drafts()),
        studies,
        origins: Arc::new(database.origins()),
        notes: Arc::new(database.notes()),
        books: Arc::new(database.books()),
        index: Arc::new(database.brain()),
        embedder,
        model_lease,
        meaning,
        providers: Arc::new(providers),
        provider_check: claude,
        settings: Arc::new(SqliteSettings::new(database.clone())),
        clock: Arc::clone(clock),
        ids: Arc::clone(ids),
        scratch,
    }
}
