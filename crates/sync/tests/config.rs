#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kernel::{SettingError, SettingStore};
use sync::{ConfigError, Effort, LlmConfig, ProviderId, Providers, TaskConfig, TaskKind, UntrustedText};
use testkit::FakeProvider;

#[derive(Default)]
struct Settings(Mutex<BTreeMap<String, String>>);

impl SettingStore for Settings {
    fn get(&self, key: &str) -> Result<Option<String>, SettingError> {
        Ok(self.0.lock().expect("settings").get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SettingError> {
        let mut settings = self.0.lock().expect("settings");
        settings.insert(key.to_owned(), value.to_owned());
        Ok(())
    }
}

fn config(provider: &str, model: &str, seconds: u64) -> TaskConfig {
    TaskConfig {
        provider: ProviderId(provider.to_owned()),
        model: model.to_owned(),
        effort: Effort::High,
        timeout: Duration::from_secs(seconds),
    }
}

#[test]
fn cada_tarefa_tem_sua_configuracao_e_o_claude_code_e_o_padrao() {
    let settings = Settings::default();
    let llm = LlmConfig::new(&settings);
    let default = llm.get(TaskKind::CardGeneration).expect("default");
    assert_eq!(
        (default.provider.0.as_str(), default.model.as_str(), default.effort),
        ("claude-code", "claude-sonnet-5-6", Effort::Medium)
    );

    let changed = config("claude-code", "claude-opus-5-6", 600);
    llm.set(TaskKind::CardGeneration, changed.clone()).expect("set");

    assert_eq!(llm.get(TaskKind::CardGeneration), Ok(changed));
    assert_eq!(llm.get(TaskKind::ConceptExtraction), Ok(TaskConfig::default()));
}

#[test]
fn configuracao_invalida_ou_ilegivel_nao_vira_padrao() {
    let settings = Settings::default();
    let llm = LlmConfig::new(&settings);
    let cases = [
        (config("", "m", 60), ConfigError::InvalidName),
        (
            config("p", "--dangerously-skip-permissions", 60),
            ConfigError::InvalidName,
        ),
        (config("p", "a b", 60), ConfigError::InvalidName),
        (config("p", "m", 9), ConfigError::InvalidTimeout),
        (config("p", "m", 3601), ConfigError::InvalidTimeout),
    ];
    for (bad, expected) in cases {
        assert_eq!(llm.set(TaskKind::CardGeneration, bad), Err(expected));
    }
    settings.set("llm.cards", "{").expect("corrupt");

    assert_eq!(llm.get(TaskKind::CardGeneration), Err(ConfigError::Unreadable));
}

#[test]
fn provedor_nao_registrado_nao_cai_em_outro() {
    let mut providers = Providers::default();
    providers.register_cards("claude-code", Arc::new(FakeProvider::default()));
    let unknown = ProviderId("outro".to_owned());

    assert!(providers.cards(&ProviderId("claude-code".to_owned())).is_ok());
    let error = providers.cards(&unknown).map(|_| ()).expect_err("unknown");
    assert_eq!(error.0, unknown);
    assert!(providers.concepts(&ProviderId("claude-code".to_owned())).is_err());
}

#[test]
fn texto_do_usuario_nao_aparece_no_debug() {
    let text = UntrustedText::new("SEGREDO");

    assert!(!format!("{text:?}").contains("SEGREDO"));
    assert_eq!(text.as_data(), "SEGREDO");
}
