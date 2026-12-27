use backup::{StoreError, StoreLock};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};

use super::api::{APP_PROPERTY, APP_QUERY, Api, KEY_PROPERTY, Remote};

pub(super) const LEASE_KEY: &str = "lock";

const TTL: Duration = Duration::hours(1);
const RENEW_BELOW: Duration = Duration::minutes(45);
const HOLDER: &str = "rsbHolder";
const EXPIRES: &str = "rsbExpires";

#[derive(Debug, Clone)]
pub(super) struct Lease {
    pub id: String,
    holder: String,
    expires: OffsetDateTime,
}

fn query() -> String {
    format!("appProperties has {{ key='{KEY_PROPERTY}' and value='{LEASE_KEY}' }} and {APP_QUERY}")
}

fn live(remote: &Remote, now: OffsetDateTime) -> bool {
    let expires = remote.properties[EXPIRES]
        .as_str()
        .and_then(|text| text.parse::<i64>().ok());
    expires.is_some_and(|expires| expires > now.unix_timestamp())
}

fn properties(holder: &str, expires: OffsetDateTime) -> Value {
    json!({
        APP_PROPERTY.0: APP_PROPERTY.1,
        KEY_PROPERTY: LEASE_KEY,
        HOLDER: holder,
        EXPIRES: expires.unix_timestamp().to_string(),
    })
}

// Best effort only: Drive has no lock, so a lagging listing or a wrong clock can let two machines pass.
pub(super) fn acquire(api: &Api, folder: &str) -> Result<Lease, StoreError> {
    let now = api.clock.now_utc();
    for found in api.search(&query(), None)? {
        if live(&found, now) {
            return Err(StoreError::Busy);
        }
        api.delete(&found.id)?;
    }
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| StoreError::Failed("sem fonte aleatória".to_owned()))?;
    let holder = format!("{:032x}", u128::from_le_bytes(bytes));
    let expires = now + TTL;
    let metadata = json!({
        "name": "rodolfo-second-brain.lock",
        "parents": [folder],
        "appProperties": properties(&holder, expires),
    });
    let mine = api.create(&metadata, None)?;
    let mut all = api.search(&query(), None)?;
    all.retain(|found| found.id != mine.id && live(found, now));
    all.push(mine.clone());
    let winner = all.iter().min_by_key(|found| (&found.created, &found.id));
    if winner.is_some_and(|winner| winner.properties[HOLDER].as_str() != Some(&holder)) {
        api.delete(&mine.id)?;
        return Err(StoreError::Busy);
    }
    Ok(Lease {
        id: mine.id,
        holder,
        expires,
    })
}

pub(super) fn renew(api: &Api, lease: &mut Lease) -> Result<(), StoreError> {
    let now = api.clock.now_utc();
    if lease.expires - now >= RENEW_BELOW {
        return Ok(());
    }
    let expires = now + TTL;
    let metadata = json!({"appProperties": properties(&lease.holder, expires)});
    if !api.update(&lease.id, &metadata)? {
        return Err(StoreError::Busy);
    }
    lease.expires = expires;
    Ok(())
}

pub(super) struct Held {
    pub release: Option<Box<dyn FnOnce() + Send>>,
}

impl StoreLock for Held {}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            release();
        }
    }
}
