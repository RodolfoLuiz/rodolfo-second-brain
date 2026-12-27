use std::time::Duration;

use brain::{Interval, Language, Question, QuestionSet, QuestionSetError, Row as Measured, Run, Summary};
use rusqlite::{Row, params};
use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::Database;

const NANOS_PER_MILLI: i128 = 1_000_000;

#[derive(Debug, Clone)]
pub struct SqliteEvaluation {
    database: Database,
}

impl SqliteEvaluation {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }
}

fn failed(error: rusqlite::Error) -> QuestionSetError {
    QuestionSetError(error.to_string())
}

fn damaged() -> QuestionSetError {
    QuestionSetError("há um registro fora do formato esperado".to_owned())
}

fn millis(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos().div_euclid(NANOS_PER_MILLI)).unwrap_or(i64::MAX)
}

fn instant(millis: i64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(millis) * NANOS_PER_MILLI).ok()
}

fn text(row: &Row<'_>, column: usize) -> Result<String, QuestionSetError> {
    row.get(column).map_err(failed)
}

fn parsed(row: &Row<'_>, column: usize) -> Result<Value, QuestionSetError> {
    serde_json::from_str(&text(row, column)?).map_err(|_| damaged())
}

fn question(row: &Row<'_>) -> Result<Question, QuestionSetError> {
    let expected = parsed(row, 4)?;
    let expected = expected.as_array().ok_or_else(damaged)?;
    let sources = expected.iter().map(|source| source.as_str()?.parse().ok());
    Ok(Question {
        id: text(row, 0)?,
        space: text(row, 1)?.parse().map_err(|_| damaged())?,
        language: Language::from_code(&text(row, 2)?).ok_or_else(damaged)?,
        text: text(row, 3)?,
        expected: sources.collect::<Option<_>>().ok_or_else(damaged)?,
    })
}

fn summary_value(summary: &Summary) -> Value {
    json!({
        "questions": summary.questions,
        "recall": summary.recall,
        "mrr": summary.mrr,
        "ndcg": summary.ndcg,
        "p95_us": u64::try_from(summary.p95.as_micros()).unwrap_or(u64::MAX),
    })
}

fn read_summary(value: &Value) -> Option<Summary> {
    let number = |key: &str| value.get(key)?.as_f64();
    let count = |key: &str| value.get(key)?.as_u64();
    Some(Summary {
        questions: usize::try_from(count("questions")?).ok()?,
        recall: number("recall")?,
        mrr: number("mrr")?,
        ndcg: number("ndcg")?,
        p95: Duration::from_micros(count("p95_us")?),
    })
}

fn row_value(row: &Measured) -> Value {
    let summaries: Vec<Value> = row.summaries.iter().map(summary_value).collect();
    json!({"language": row.language.map(Language::code), "summaries": summaries})
}

fn read_row(value: &Value) -> Option<Measured> {
    let language = match value.get("language")? {
        Value::Null => None,
        code => Some(Language::from_code(code.as_str()?)?),
    };
    let [one, other] = value.get("summaries")?.as_array()?.as_slice() else {
        return None;
    };
    Some(Measured {
        language,
        summaries: [read_summary(one)?, read_summary(other)?],
    })
}

fn read_run(id: String, at: i64, configuration: &Value, metrics: &Value) -> Option<Run> {
    let [one, other] = configuration.get("variants")?.as_array()?.as_slice() else {
        return None;
    };
    let difference = metrics.get("difference")?;
    let number = |key: &str| difference.get(key)?.as_f64();
    let count = |key: &str| usize::try_from(metrics.get(key)?.as_u64()?).ok();
    let rows = metrics.get("rows")?.as_array()?.iter().map(read_row);
    Some(Run {
        id,
        at: instant(at)?,
        variants: [one.as_str()?.to_owned(), other.as_str()?.to_owned()],
        model: configuration.get("model")?.as_str().map(str::to_owned),
        rows: rows.collect::<Option<_>>()?,
        difference: Interval {
            mean: number("mean")?,
            low: number("low")?,
            high: number("high")?,
        },
        skipped: count("skipped")?,
        absent: count("absent")?,
    })
}

impl QuestionSet for SqliteEvaluation {
    fn questions(&self) -> Result<Vec<Question>, QuestionSetError> {
        let connection = self.database.connection();
        let sql = "SELECT id, space_id, language, question, expected FROM eval_question ORDER BY created_at, id";
        let mut statement = connection.prepare(sql).map_err(failed)?;
        let mut rows = statement.query([]).map_err(failed)?;
        let mut all = Vec::new();
        while let Some(row) = rows.next().map_err(failed)? {
            all.push(question(row)?);
        }
        Ok(all)
    }

    fn add(&self, question: &Question, at: OffsetDateTime) -> Result<(), QuestionSetError> {
        let expected: Vec<String> = question.expected.iter().map(ToString::to_string).collect();
        let sql = "INSERT INTO eval_question (id, space_id, language, question, expected, created_at) \
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
        let values = params![
            question.id,
            question.space.to_string(),
            question.language.code(),
            question.text,
            json!(expected).to_string(),
            millis(at)
        ];
        self.database.connection().execute(sql, values).map_err(failed)?;
        Ok(())
    }

    fn remove(&self, id: &str) -> Result<(), QuestionSetError> {
        let sql = "DELETE FROM eval_question WHERE id = ?1";
        self.database.connection().execute(sql, [id]).map_err(failed)?;
        Ok(())
    }

    fn record(&self, run: &Run) -> Result<(), QuestionSetError> {
        let configuration = json!({"variants": run.variants, "model": run.model});
        let rows: Vec<Value> = run.rows.iter().map(row_value).collect();
        let metrics = json!({
            "rows": rows,
            "difference": {"mean": run.difference.mean, "low": run.difference.low, "high": run.difference.high},
            "skipped": run.skipped,
            "absent": run.absent,
        });
        let sql = "INSERT INTO eval_run (id, created_at, configuration, metrics) VALUES (?1, ?2, ?3, ?4)";
        let values = params![run.id, millis(run.at), configuration.to_string(), metrics.to_string()];
        self.database.connection().execute(sql, values).map_err(failed)?;
        Ok(())
    }

    fn runs(&self) -> Result<Vec<Run>, QuestionSetError> {
        let connection = self.database.connection();
        let sql = "SELECT id, created_at, configuration, metrics FROM eval_run ORDER BY created_at DESC, id DESC";
        let mut statement = connection.prepare(sql).map_err(failed)?;
        let mut rows = statement.query([]).map_err(failed)?;
        let mut all = Vec::new();
        while let Some(row) = rows.next().map_err(failed)? {
            let (configuration, metrics) = (parsed(row, 2)?, parsed(row, 3)?);
            let at = row.get(1).map_err(failed)?;
            all.push(read_run(text(row, 0)?, at, &configuration, &metrics).ok_or_else(damaged)?);
        }
        Ok(all)
    }
}
