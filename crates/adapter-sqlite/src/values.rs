use std::str::FromStr;

use rusqlite::types::Type;
use rusqlite::{Error, Row};
use time::OffsetDateTime;

const NANOS_PER_MILLI: i128 = 1_000_000;

pub(crate) fn invalid(column: usize) -> Error {
    Error::FromSqlConversionFailure(column, Type::Text, "valor inválido".into())
}

pub(crate) fn parsed<T: FromStr>(row: &Row<'_>, column: usize) -> rusqlite::Result<T> {
    row.get::<_, String>(column)?.parse().map_err(|_| invalid(column))
}

pub(crate) fn instant(row: &Row<'_>, column: usize) -> rusqlite::Result<OffsetDateTime> {
    let millis: i64 = row.get(column)?;
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(millis) * NANOS_PER_MILLI).map_err(|_| invalid(column))
}

pub(crate) fn millis(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / NANOS_PER_MILLI).unwrap_or(i64::MAX)
}
