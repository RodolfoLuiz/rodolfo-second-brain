#![cfg(test)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use adapter_llm::{ClaudeCode, ClaudeCodeConfig};
use sync::{ProviderCheck, ProviderStatus};
use tempfile::TempDir;
use testkit::build_fake_claude;

const HELP: &str = "-p, --print --output-format --tools --restricted --disable-slash-commands --no-chrome \
                    --no-session-persistence --strict-mcp-config --permission-mode --permission-prompts --settings \
                    --system-prompt --model --effort --mcp-config --allowedTools --json-schema";
const SIGNED_IN: &str = r#"{"loggedIn":true,"authMethod":"claude.ai","email":"pessoa@exemplo.com"}"#;

fn fake() -> &'static Path {
    static FAKE: OnceLock<PathBuf> = OnceLock::new();
    FAKE.get_or_init(|| build_fake_claude(&Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-claude-check")))
}

fn status(executable: PathBuf, record: &TempDir) -> ProviderStatus {
    let mut environment: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    environment.push(("FAKE_CLAUDE_DIR".into(), record.path().into()));
    environment.push(("ANTHROPIC_API_KEY".into(), "sk-never".into()));
    ClaudeCode::new(ClaudeCodeConfig {
        executable: Some(executable),
        mcp_server: "unused.exe".into(),
        mcp_arguments: Vec::new(),
        scratch: record.path().join("scratch"),
        environment,
    })
    .check()
}

fn installed(version: &str, help: &str, auth: &str) -> (ProviderStatus, TempDir) {
    let record = tempfile::tempdir().expect("record");
    for (name, value) in [("plan", "check"), ("version", version), ("help", help), ("auth", auth)] {
        fs::write(record.path().join(name), value).expect("instructions");
    }
    (status(fake().to_owned(), &record), record)
}

fn calls(record: &TempDir) -> Vec<String> {
    let calls = fs::read_to_string(record.path().join("calls")).unwrap_or_default();
    calls.lines().map(str::to_owned).collect()
}

#[test]
fn a_ready_installation_is_recognized_without_calling_the_model() {
    let (status, record) = installed("2.1.358 (Claude Code)", HELP, SIGNED_IN);

    assert_eq!(
        status,
        ProviderStatus::Ready {
            version: "2.1.358".to_owned()
        }
    );
    assert_eq!(calls(&record), ["--version", "--help", "auth status --json"]);
    let shown = format!("{status:?} {}", status.guidance());
    assert!(!shown.contains("pessoa@exemplo.com"));
    assert!(
        fs::read_dir(record.path().join("scratch"))
            .expect("scratch")
            .next()
            .is_none()
    );
}

#[test]
fn newer_versions_and_a_token_login_are_accepted() {
    let token = r#"{"loggedIn":true,"authMethod":"oauth_token"}"#;
    for version in ["2.1.400 (Claude Code)", "2.2.0 (Claude Code)", "3.0.1 (Claude Code)"] {
        let (status, _record) = installed(version, HELP, token);
        assert!(matches!(status, ProviderStatus::Ready { .. }), "{version}: {status:?}");
    }
}

#[test]
fn a_missing_executable_is_reported_as_absent_with_how_to_solve_it() {
    let record = tempfile::tempdir().expect("record");

    let status = status(record.path().join("claude.exe"), &record);

    assert_eq!(status, ProviderStatus::Absent);
    assert!(status.guidance().contains("Instale"), "{}", status.guidance());
}

#[test]
fn no_login_or_an_api_key_login_asks_to_sign_in_with_the_subscription() {
    for auth in [
        r#"{"loggedIn":false,"authMethod":"none"}"#,
        r#"{"loggedIn":true,"authMethod":"api_key"}"#,
        r#"{"loggedIn":true,"authMethod":"console"}"#,
    ] {
        let (status, _record) = installed("2.1.358 (Claude Code)", HELP, auth);
        assert_eq!(
            status,
            ProviderStatus::SignedOut {
                version: "2.1.358".to_owned()
            },
            "{auth}"
        );
        assert!(status.guidance().contains("assinatura"), "{}", status.guidance());
    }
}

#[test]
fn an_older_version_or_a_missing_option_is_incompatible() {
    for (version, help) in [
        ("2.1.357 (Claude Code)", HELP.to_owned()),
        ("2.0.999 (Claude Code)", HELP.to_owned()),
        ("2.1.358 (Claude Code)", HELP.replace("--restricted", "")),
        ("2.1.358 (Claude Code)", HELP.replace("--tools", "--toolset")),
        ("outra coisa", HELP.to_owned()),
    ] {
        let (status, _record) = installed(version, &help, SIGNED_IN);
        assert!(
            matches!(status, ProviderStatus::Incompatible { .. }),
            "{version}: {status:?}"
        );
        assert!(status.guidance().contains("Atualize"), "{}", status.guidance());
    }
}

#[test]
fn an_unreadable_answer_about_the_login_is_reported_as_unknown() {
    let (status, _record) = installed("2.1.358 (Claude Code)", HELP, "erro");
    assert_eq!(status, ProviderStatus::Unknown);
}

#[test]
#[ignore = "consulta o Claude Code instalado (versão, ajuda e login), sem chamar o modelo"]
fn the_installed_claude_code_is_ready() {
    let scratch = tempfile::tempdir().expect("scratch");
    let claude = ClaudeCode::new(ClaudeCodeConfig {
        executable: None,
        mcp_server: "unused.exe".into(),
        mcp_arguments: Vec::new(),
        scratch: scratch.path().to_owned(),
        environment: std::env::vars_os().collect(),
    });

    let status = claude.check();

    assert!(matches!(status, ProviderStatus::Ready { .. }), "{status:?}");
}
