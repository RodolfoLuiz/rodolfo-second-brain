use serde_json::Value;
use sync::ProviderError;

use crate::process::Finished;

const SIGNED_OUT: [&str; 7] = [
    "not logged in",
    "/login",
    "invalid api key",
    "authentication",
    "failed to authenticate",
    "login expired",
    "oauth",
];
const OUT_OF_QUOTA: [&str; 6] = [
    "hit your session limit",
    "hit your weekly limit",
    "limit reached",
    "usage limit",
    "spend limit",
    "credit balance is too low",
];
const INCOMPATIBLE: [&str; 2] = ["unknown option", "unknown argument"];

fn mentions(text: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| text.contains(phrase))
}

fn classify(status: Option<u64>, text: &str) -> ProviderError {
    let text = text.to_lowercase();
    let model_limit = text.contains("hit your") && text.contains("limit");
    match status {
        Some(401 | 403) => ProviderError::NotAuthenticated,
        Some(429) => ProviderError::QuotaExhausted,
        _ if model_limit || mentions(&text, &OUT_OF_QUOTA) => ProviderError::QuotaExhausted,
        _ if mentions(&text, &SIGNED_OUT) => ProviderError::NotAuthenticated,
        _ if mentions(&text, &INCOMPATIBLE) => ProviderError::Unavailable,
        _ => ProviderError::Failed,
    }
}

pub(crate) fn result(finished: &Finished) -> Result<Value, ProviderError> {
    let parsed: Option<Value> = serde_json::from_slice(&finished.stdout).ok();
    let envelope = parsed.filter(|value| value["type"] == "result");
    let Some(envelope) = envelope else {
        if finished.status.success() {
            return Err(ProviderError::InvalidResponse);
        }
        let printed = [finished.stderr.as_slice(), &finished.stdout].concat();
        return Err(classify(None, &String::from_utf8_lossy(&printed)));
    };
    let succeeded = finished.status.success() && envelope["is_error"] == false && envelope["subtype"] == "success";
    if succeeded {
        return Ok(envelope);
    }
    let text = envelope["result"].as_str().unwrap_or_default();
    Err(classify(envelope["api_error_status"].as_u64(), text))
}
