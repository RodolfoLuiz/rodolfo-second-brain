use brain::{
    Activation, Language, MAX_P95, MIN_PER_LANGUAGE, MIN_QUESTIONS, Question, QuestionSetError, Run, activation,
};
use std::collections::{HashMap, HashSet};

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use kernel::{SourceRef, SpaceId};
use spaces::{Space, Spaces};
use sync::{Library, Listed};

use super::background::off;
use super::controller::focus;
use super::{Action, Ctl, Screen};
use crate::evaluation::{Variant, evaluate};
use crate::journal::Subject;

const SHOWN: usize = 50;
const SNIPPET: usize = 80;

#[derive(Clone, PartialEq)]
pub struct EvaluationState {
    pub question: String,
    pub space: Option<SpaceId>,
    language: Language,
    filter: String,
    chosen: Vec<SourceRef>,
    variants: [Variant; 2],
    report: Option<Run>,
    problem: Option<String>,
    running: bool,
}

impl Default for EvaluationState {
    fn default() -> Self {
        Self {
            question: String::new(),
            space: None,
            language: Language::Portuguese,
            filter: String::new(),
            chosen: Vec::new(),
            variants: [Variant::Hybrid, Variant::HybridWithoutCommon],
            report: None,
            problem: None,
            running: false,
        }
    }
}

impl Ctl {
    // The question and space of the search on screen come filled in.
    pub(super) fn open_evaluation(mut self) {
        let (question, space) = self.search.peek().asked();
        {
            let mut state = self.evaluation.write();
            if !question.trim().is_empty() && state.question != question {
                state.question = question;
                state.chosen.clear();
            }
            state.space = space.or(state.space);
            state.problem = None;
        }
        self.request(Action::Go(Screen::Evaluation));
    }

    // The error may quote the database, never the question: the log gets fixed words only.
    fn saved(mut self, operation: &'static str, outcome: Result<(), QuestionSetError>) -> bool {
        let Err(error) = outcome else {
            return true;
        };
        self.services().journal.record(operation, Subject::App, "failed");
        self.evaluation.write().problem = Some(format!("A gravação falhou: {error}."));
        false
    }

    fn remove_question(mut self, id: &str) {
        let outcome = self.services().questions.remove(id);
        if self.saved("evaluation.remove", outcome) {
            self.evaluation.write().report = None;
        }
    }

    fn keep_question(mut self, space: SpaceId) {
        let question = {
            let state = self.evaluation.peek();
            Question {
                id: self.services().ids.next_id().to_string(),
                language: state.language,
                space,
                text: state.question.trim().to_owned(),
                expected: state.chosen.clone(),
            }
        };
        if question.text.is_empty() || question.expected.is_empty() {
            self.evaluation.write().problem =
                Some("Escreva a pergunta e marque ao menos uma resposta certa.".to_owned());
            return;
        }
        let services = self.services();
        let outcome = services.questions.add(&question, services.clock.now_utc());
        if self.saved("evaluation.add", outcome) {
            let mut state = self.evaluation.write();
            state.question.clear();
            state.filter.clear();
            state.chosen.clear();
            state.problem = None;
            state.report = None;
        }
    }

    fn run_evaluation(mut self) {
        let services = self.services();
        let assistant = services.assistant.clone();
        let (kept, spaces, ids) = (
            services.questions.clone(),
            services.spaces.clone(),
            services.ids.clone(),
        );
        let variants = {
            let mut state = self.evaluation.write();
            state.running = true;
            state.report = None;
            state.problem = None;
            state.variants
        };
        let at = services.clock.now_utc();
        spawn_forever(async move {
            let outcome = off(move || {
                let questions = kept.questions().map_err(|error| format!("{error}."))?;
                let id = ids.next_id().to_string();
                let spaces = Spaces::new(spaces.as_ref(), ids.as_ref());
                let run = evaluate(&assistant, spaces, &questions, variants, id, at)?;
                kept.record(&run).map_err(|error| format!("{error}."))?;
                Ok::<_, String>(run)
            })
            .await;
            let mut state = self.evaluation.write();
            state.running = false;
            match outcome {
                Some(Ok(report)) => state.report = Some(report),
                Some(Err(problem)) => state.problem = Some(problem),
                None => state.problem = Some("A avaliação parou antes de terminar.".to_owned()),
            }
        });
    }
}

// Every source of the space and of the linked ones, whatever a search would find.
fn candidates(ctl: Ctl, space: SpaceId) -> Vec<(SpaceId, Listed)> {
    let services = ctl.services();
    let Ok(scope) = services.spaces().search_scope(space) else {
        return Vec::new();
    };
    let library = Library::new(services.assistant.notes.as_ref(), services.assistant.books.as_ref());
    let mut found: Vec<(SpaceId, Listed)> = scope
        .spaces()
        .flat_map(|space| {
            let listed = library.listed(space).unwrap_or_default();
            listed.into_iter().map(move |one| (space, one))
        })
        .collect();
    found.sort_by_key(|(_, one)| (one.title.to_lowercase(), one.source.to_string()));
    found
}

fn named(one: &Listed) -> String {
    match one.source {
        SourceRef::EpubExcerpt { .. } => {
            let quote: String = one.text.chars().take(SNIPPET).collect();
            format!("trecho de “{}”: {quote}", one.title)
        }
        _ => format!("nota “{}”", one.title),
    }
}

fn count(questions: &[Question]) -> String {
    let of = |language| questions.iter().filter(|one| one.language == language).count();
    format!(
        "{} perguntas: {} em português, {} em inglês, {} em francês",
        questions.len(),
        of(Language::Portuguese),
        of(Language::English),
        of(Language::French)
    )
}

fn language_name(language: Language) -> &'static str {
    match language {
        Language::Portuguese => "Português",
        Language::English => "Inglês",
        Language::French => "Francês",
    }
}

fn label(code: &str) -> String {
    match Variant::from_code(code) {
        Some(variant) => variant.label().to_owned(),
        None => code.to_owned(),
    }
}

fn decimal(value: f64) -> String {
    format!("{value:.2}").replace('.', ",")
}

fn signed(value: f64) -> String {
    format!("{value:+.2}").replace('.', ",")
}

#[component]
pub fn EvaluationView() -> Element {
    let mut ctl = use_context::<Ctl>();
    ctl.watch_data();
    let spaces: Vec<Space> = ctl.services().spaces().list().unwrap_or_default();
    let mut active: Vec<Space> = spaces.into_iter().filter(|space| !space.archived).collect();
    active.sort_by(|one, other| one.name.key().cmp(other.name.key()));
    let state = ctl.evaluation.read().clone();
    let chosen_space = state
        .space
        .filter(|id| active.iter().any(|space| space.id == *id))
        .or_else(|| active.first().map(|space| space.id));
    let questions = ctl.services().questions.questions();
    let runs = ctl.services().questions.runs();
    rsx! {
        div { class: "page", id: "evaluation",
            button { class: "link", onmounted: focus, onclick: move |_| ctl.request(Action::Go(Screen::Search)), "← Busca" }
            h1 { "Avaliação da busca" }
            p { class: "muted",
                "As perguntas ficam nos dados do app, neste computador, e entram no backup."
            }
            if let Some(problem) = state.problem.clone() {
                p { id: "eval-problem", class: "problem", role: "alert", "{problem}" }
            }
            if let Some(space) = chosen_space {
                h2 { "Nova pergunta" }
                div { class: "row",
                    input {
                        id: "eval-question",
                        class: "grow",
                        aria_label: "Pergunta",
                        placeholder: "Pergunta, como você a faria na busca",
                        value: "{state.question}",
                        oninput: move |event| ctl.evaluation.write().question = event.value(),
                    }
                    select {
                        id: "eval-language",
                        aria_label: "Idioma da pergunta",
                        onchange: move |event| {
                            if let Some(language) = Language::from_code(&event.value()) {
                                ctl.evaluation.write().language = language;
                            }
                        },
                        for language in Language::ALL {
                            option {
                                key: "{language.code()}",
                                value: "{language.code()}",
                                selected: language == state.language,
                                "{language_name(language)}"
                            }
                        }
                    }
                    select {
                        id: "eval-space",
                        aria_label: "Estudo ou projeto da pergunta",
                        onchange: move |event| {
                            if let Ok(space) = event.value().parse::<SpaceId>() {
                                let mut state = ctl.evaluation.write();
                                state.space = Some(space);
                                state.chosen.clear();
                            }
                        },
                        for one in active.iter() {
                            option { key: "{one.id}", value: "{one.id}", selected: one.id == space, "{one.name.as_str()}" }
                        }
                    }
                }
                Candidates { space }
                button { class: "primary", onclick: move |_| ctl.keep_question(space), "Guardar pergunta" }
            } else {
                p { class: "muted", "Crie um estudo ou projeto para ter sobre o que perguntar." }
            }
            match questions {
                Ok(questions) => rsx! {
                    h2 { "Perguntas guardadas" }
                    p { id: "eval-count", "{count(&questions)}" }
                    ul { class: "list", id: "eval-questions",
                        for (one, about) in described(ctl, questions) {
                            li { key: "{one.id}",
                                span { class: "badge", "{one.language.code()}" }
                                span { class: "grow", "{one.text}" }
                                span { class: "muted", "{about}" }
                                button {
                                    class: "link",
                                    aria_label: "Remover a pergunta: {one.text}",
                                    onclick: move |_| {
                                        ctl.remove_question(&one.id);
                                    },
                                    "Remover"
                                }
                            }
                        }
                    }
                },
                Err(error) => rsx! {
                    p { class: "problem", role: "alert", "As perguntas não puderam ser lidas: {error}. O arquivo não foi alterado." }
                },
            }
            h2 { "Comparar duas configurações" }
            div { class: "row",
                for (at, id) in ["eval-first", "eval-second"].into_iter().enumerate() {
                    select {
                        key: "{id}",
                        id,
                        aria_label: if at == 0 { "Primeira configuração" } else { "Segunda configuração" },
                        onchange: move |event| {
                            let wanted = Variant::ALL.into_iter().find(|variant| variant.label() == event.value());
                            if let (Some(wanted), Some(held)) = (wanted, ctl.evaluation.write().variants.get_mut(at)) {
                                *held = wanted;
                            }
                        },
                        for variant in Variant::ALL {
                            option {
                                key: "{variant.label()}",
                                value: "{variant.label()}",
                                selected: state.variants.get(at) == Some(&variant),
                                "{variant.label()}"
                            }
                        }
                    }
                }
                button { disabled: state.running, onclick: move |_| ctl.run_evaluation(), "Avaliar" }
            }
            if state.running {
                p { class: "muted", role: "status", "Avaliando…" }
            }
            if let Some(report) = state.report {
                Outcome { report, current: true }
            }
            match runs {
                Ok(runs) => rsx! {
                    if !runs.is_empty() {
                        h2 { "Avaliações anteriores" }
                    }
                    div { id: "eval-runs",
                        for run in runs {
                            details { key: "{run.id}",
                                summary { "{title(ctl, &run)}" }
                                if let Some(model) = run.model.clone() {
                                    p { class: "muted", "Modelo do índice: {model}" }
                                }
                                Outcome { report: run, current: false }
                            }
                        }
                    }
                },
                Err(error) => rsx! {
                    p { class: "problem", role: "alert", "As avaliações anteriores não puderam ser lidas: {error}." }
                },
            }
        }
    }
}

#[component]
fn Candidates(space: SpaceId) -> Element {
    let mut ctl = use_context::<Ctl>();
    ctl.watch_data();
    let (filter, chosen) = {
        let state = ctl.evaluation.read();
        (state.filter.to_lowercase(), state.chosen.clone())
    };
    let all = candidates(ctl, space);
    let matching: Vec<_> = all
        .into_iter()
        .filter(|(_, one)| {
            chosen.contains(&one.source)
                || one.title.to_lowercase().contains(&filter)
                || one.text.to_lowercase().contains(&filter)
        })
        .collect();
    let total = matching.len();
    rsx! {
        p { class: "muted",
            "Marque a resposta certa entre tudo o que há no estudo e nos ligados a ele, apareça ou não na busca."
        }
        input {
            aria_label: "Filtrar as respostas pelo título ou pelo texto",
            size: "50",
            placeholder: "Filtrar pelo título ou pelo texto",
            oninput: move |event| ctl.evaluation.write().filter = event.value(),
        }
        ul { class: "list", id: "eval-candidates",
            for (_, one) in matching.into_iter().take(SHOWN) {
                li { key: "{one.source}",
                    label {
                        input {
                            r#type: "checkbox",
                            aria_label: "Resposta certa: {named(&one)}",
                            checked: chosen.contains(&one.source),
                            onchange: move |event| {
                                let mut state = ctl.evaluation.write();
                                state.chosen.retain(|source| *source != one.source);
                                if event.checked() {
                                    state.chosen.push(one.source.clone());
                                }
                            },
                        }
                        " {named(&one)}"
                    }
                }
            }
        }
        if total > SHOWN {
            p { class: "muted", "Mostrando {SHOWN} de {total}: use o filtro para achar as outras." }
        }
    }
}

// What is said beside each question: how many answers it has, and what became of them.
fn described(ctl: Ctl, questions: Vec<Question>) -> Vec<(Question, String)> {
    let mut held: HashMap<SpaceId, Option<HashSet<SourceRef>>> = HashMap::new();
    questions
        .into_iter()
        .map(|question| {
            let there = held.entry(question.space).or_insert_with(|| {
                ctl.services().spaces().search_scope(question.space).ok()?;
                let sources = candidates(ctl, question.space).into_iter().map(|(_, one)| one.source);
                Some(sources.collect())
            });
            let mut about = format!("respostas certas: {}", question.expected.len());
            match there {
                None => about.push_str(", de um estudo ou projeto arquivado"),
                Some(there) => match question.expected.iter().filter(|one| !there.contains(one)).count() {
                    0 => {}
                    1 => about.push_str(", das quais 1 não existe mais"),
                    gone => about.push_str(&format!(", das quais {gone} não existem mais")),
                },
            }
            (question, about)
        })
        .collect()
}

fn title(ctl: Ctl, run: &Run) -> String {
    let at = run.at.to_offset(ctl.services().clock.local_offset(run.at));
    let [first, second] = &run.variants;
    let questions = run.rows.first().map_or(0, |row| row.summaries[0].questions);
    format!(
        "{:02}/{:02}/{} {:02}:{:02} — {} × {} — {questions} perguntas",
        at.day(),
        u8::from(at.month()),
        at.year(),
        at.hour(),
        at.minute(),
        label(first),
        label(second)
    )
}

fn rule(activation: Activation) -> [(bool, String); 4] {
    let per_language: Vec<String> = activation
        .per_language
        .iter()
        .map(|(language, count)| format!("{} {count}", language.code()))
        .collect();
    [
        (
            activation.enough_questions(),
            format!("ao menos {MIN_QUESTIONS} perguntas (há {})", activation.questions),
        ),
        (
            activation.enough_of_each_language(),
            format!(
                "ao menos {MIN_PER_LANGUAGE} perguntas por idioma ({})",
                per_language.join(", ")
            ),
        ),
        (
            activation.gain,
            "ganho de nDCG@10 com o intervalo de 95% acima de zero".to_owned(),
        ),
        (
            activation.fast(),
            format!(
                "p95 abaixo de {} s ({} ms)",
                decimal_of(MAX_P95.as_secs_f64(), 1),
                activation.p95.as_millis()
            ),
        ),
    ]
}

fn decimal_of(value: f64, places: usize) -> String {
    format!("{value:.places$}").replace('.', ",")
}

// Only the run just made is told apart by ids; the earlier ones repeat its shape.
#[component]
fn Outcome(report: Run, current: bool) -> Element {
    let difference = report.difference;
    let activation = activation(&report.rows, difference);
    let id = |name: &'static str| current.then_some(name);
    rsx! {
        table { id: id("eval-report"), class: "report",
            thead {
                tr {
                    for head in ["Idioma", "Configuração", "Perguntas", "recall@10", "MRR", "nDCG@10", "p95"] {
                        th { key: "{head}", "{head}" }
                    }
                }
            }
            tbody {
                for row in report.rows {
                    for (at, (code, summary)) in report.variants.iter().zip(row.summaries).enumerate() {
                        tr { key: "{row.language.map_or(\"\", Language::code)}-{at}",
                            td { "{row.language.map_or(\"Geral\", Language::code)}" }
                            td { "{label(code)}" }
                            td { "{summary.questions}" }
                            td { "{decimal(summary.recall)}" }
                            td { "{decimal(summary.mrr)}" }
                            td { "{decimal(summary.ndcg)}" }
                            td { "{summary.p95.as_millis()} ms" }
                        }
                    }
                }
            }
        }
        p { id: id("eval-difference"),
            "nDCG@10, segunda menos primeira: {signed(difference.mean)} (intervalo de 95%: {signed(difference.low)} a {signed(difference.high)}; bootstrap por pergunta)."
        }
        h3 { "Regra de ativação da segunda no lugar da primeira" }
        ul { id: id("eval-rule"),
            for (met, item) in rule(activation) {
                li { key: "{item}",
                    if met { "atendido: {item}" } else { "não atendido: {item}" }
                }
            }
        }
        p { id: id("eval-rule-verdict"),
            if activation.met() {
                "A regra de ativação foi atendida."
            } else {
                "A regra de ativação não foi atendida."
            }
        }
        if report.skipped > 0 {
            p { class: "muted", "Perguntas de espaços arquivados, fora da conta: {report.skipped}." }
        }
        if report.absent > 0 {
            p { class: "muted",
                "Respostas certas que não estão no brain, e por isso não podem ser achadas: {report.absent}. Faça o Sync do estudo."
            }
        }
    }
}
