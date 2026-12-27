use std::ffi::OsString;

const KEPT: [&str; 3] = [
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_GIT_BASH_PATH",
];
const SET: [(&str, &str); 11] = [
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ("CLAUDE_CODE_DISABLE_ARTIFACT", "1"),
    ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
    ("CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL", "1"),
    ("CLAUDE_CODE_SKIP_PROMPT_HISTORY", "1"),
    ("DISABLE_AUTOUPDATER", "1"),
    ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
    ("ENABLE_TOOL_SEARCH", "false"),
    // Keeps a `.cmd` shim from resolving names in the working directory.
    ("NoDefaultCurrentDirectoryInExePath", "1"),
];

// Every other variable of these families can carry a key, pick another provider or change what is loaded.
fn dropped(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let family = ["ANTHROPIC_", "CLAUDE"].iter().any(|prefix| name.starts_with(prefix));
    (family && !KEPT.contains(&name.as_str())) || name == "AWS_BEARER_TOKEN_BEDROCK"
}

pub(crate) fn isolated(inherited: &[(OsString, OsString)]) -> Vec<(OsString, OsString)> {
    let replaced = |name: &str| SET.iter().any(|(set, _)| set.eq_ignore_ascii_case(name));
    let mut environment: Vec<(OsString, OsString)> = inherited
        .iter()
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            !dropped(&name) && !replaced(&name)
        })
        .cloned()
        .collect();
    environment.extend(SET.map(|(name, value)| (name.into(), value.into())));
    environment
}
