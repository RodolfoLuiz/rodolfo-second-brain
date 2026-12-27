use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use kernel::{SourceRef, SpaceId, SyncRunId};
use sync::{CancelToken, Change, ExcerptRef, Item, JobState, Preview, Progress, SyncError, SyncKind};
use tokio::sync::mpsc;

use super::background::off;
use super::controller::focus;
use super::llm::{ProviderLine, provider_name};
use super::shelf::Importing;
use super::{Action, Ctl, Screen};
use crate::journal::{Subject, sync_code};
use crate::wording::{failure_message, sync_message};

#[derive(Clone)]
pub struct Job {
    run: Option<SyncRunId>,
    cancel: CancelToken,
    running: bool,
    progress: Progress,
}

#[derive(Clone)]
pub struct Consent {
    space: SpaceId,
    preview: Preview,
    excluded: Vec<SourceRef>,
}

#[derive(Clone, Default)]
pub struct SyncState {
    jobs: BTreeMap<SpaceId, Job>,
    consent: Option<Consent>,
    workers: usize,
    closing: bool,
    // One indexing at a time; a request made meanwhile runs after it.
    indexing: Option<CancelToken>,
    index_again: bool,
}

const CLOSE_LIMIT: Duration = Duration::from_secs(10);

enum Update {
    Progress(SyncRunId, Progress),
    End(Result<Progress, SyncError>),
}

impl Ctl {
    pub(super) fn open_sync(mut self) {
        self.sync.write().consent = None;
        self.check_provider();
    }

    pub(super) fn decline_consent(mut self) -> bool {
        let asked = self.sync.peek().consent.is_some();
        if asked {
            self.sync.write().consent = None;
        }
        asked
    }

    fn sync_failed(self, operation: &'static str, space: SpaceId, error: &SyncError) {
        let services = self.services();
        services
            .journal
            .record(operation, Subject::Space(space), sync_code(error));
        self.warn(sync_message(error));
    }

    // Interrupting through the token, not through the queue, leaves the work pending for the next start.
    pub(super) fn stop_work(mut self) -> bool {
        let mut state = self.sync.write();
        state.closing = true;
        state.jobs.values().for_each(|job| job.cancel.cancel());
        state.indexing.iter().for_each(CancelToken::cancel);
        state.workers > 0
    }

    pub(super) fn working(&self) -> bool {
        self.calendar_host().busy()
            || self.services().tuning.busy()
            || self.sync.peek().workers > 0
            || self.importing.peek().as_ref().is_some_and(Importing::running)
    }

    pub(super) fn indexing_now(&self) -> bool {
        self.sync.peek().indexing.is_some()
    }

    pub(super) fn indexing(&self) -> bool {
        self.sync.read().indexing.is_some()
    }

    pub(super) fn cancel_indexing(mut self) {
        let mut state = self.sync.write();
        state.index_again = false;
        state.indexing.iter().for_each(CancelToken::cancel);
    }

    // Counts as work: the app waits for it when closing, and no backup is restored meanwhile.
    pub(super) fn index(mut self, catch_up: bool) {
        if self.sync.peek().closing {
            return;
        }
        if self.sync.peek().indexing.is_some() {
            self.sync.write().index_again = true;
            return;
        }
        let cancel = CancelToken::default();
        {
            let mut state = self.sync.write();
            state.indexing = Some(cancel.clone());
            state.workers += 1;
        }
        let assistant = self.services().assistant.clone();
        let spaces = self.services().spaces().list().unwrap_or_default();
        let spaces: Vec<SpaceId> = spaces.into_iter().map(|space| space.id).collect();
        spawn_forever(async move {
            let outcome = off(move || assistant.index(&spaces, catch_up, &cancel)).await;
            let again = {
                let mut state = self.sync.write();
                state.workers -= 1;
                state.indexing = None;
                std::mem::take(&mut state.index_again)
            };
            if !matches!(outcome, Some(Ok(()))) {
                self.services().journal.record("brain.index", Subject::App, "failed");
                self.warn("A indexação para a busca não terminou. Ela é retomada no próximo Sync.");
            }
            if again {
                self.index(false);
            }
        });
    }

    fn write_only(mut self, space: SpaceId, preview: Preview, excluded: Vec<SourceRef>) {
        self.dismiss();
        self.sync.write().workers += 1;
        let assistant = self.services().assistant.clone();
        spawn_forever(async move {
            let outcome = off(move || assistant.sync(|sync| sync.write(space, &preview, &excluded))).await;
            self.sync.write().workers -= 1;
            match outcome {
                Some(Ok(())) => {
                    self.inform("Gravado na busca. Os cards continuam pendentes para um próximo Sync.");
                    self.index(false);
                    self.changed();
                }
                Some(Err(error)) => self.sync_failed("sync.write", space, &error),
                None => {}
            }
        });
    }

    pub(super) async fn work_stopped(self) {
        let started = Instant::now();
        while self.sync.peek().workers > 0 && started.elapsed() < CLOSE_LIMIT {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn set_job(mut self, space: SpaceId, run: Option<SyncRunId>) -> CancelToken {
        let cancel = CancelToken::default();
        let job = Job {
            run,
            cancel: cancel.clone(),
            running: true,
            progress: Progress::default(),
        };
        self.sync.write().jobs.insert(space, job);
        cancel
    }

    fn drop_job(mut self, space: SpaceId) {
        self.sync.write().jobs.remove(&space);
    }

    fn generating(&self, space: SpaceId) -> bool {
        self.sync.peek().jobs.get(&space).is_some_and(|job| job.running)
    }

    fn generate(mut self, space: SpaceId, preview: Preview, excluded: Vec<SourceRef>, confirmed: bool) {
        if self.generating(space) {
            return;
        }
        self.dismiss();
        self.sync.write().consent = None;
        self.set_job(space, None);
        self.sync.write().workers += 1;
        let assistant = self.services().assistant.clone();
        let (sent, left_out) = (preview.clone(), excluded.clone());
        spawn_forever(async move {
            let outcome = off(move || {
                assistant.sync(|sync| {
                    if confirmed {
                        sync.confirm(&sent.provider)?;
                    }
                    sync.execute(space, &sent, &left_out)
                })
            })
            .await;
            self.sync.write().workers -= 1;
            // The brain was written before anything that needs the provider.
            self.index(false);
            match outcome {
                Some(Ok(Some(run))) => {
                    if !self.sync.peek().closing {
                        self.drive(space, vec![run], false);
                    }
                }
                Some(Ok(None)) => {
                    self.drop_job(space);
                    self.inform("Não há trechos novos para gerar cards.");
                    self.changed();
                }
                Some(Err(SyncError::ConsentNeeded(_))) => {
                    self.drop_job(space);
                    self.sync.write().consent = Some(Consent {
                        space,
                        preview,
                        excluded,
                    });
                }
                Some(Err(error)) => {
                    self.drop_job(space);
                    self.sync_failed("sync.execute", space, &error);
                }
                None => self.drop_job(space),
            }
        });
    }

    fn drive(mut self, space: SpaceId, runs: Vec<SyncRunId>, resume: bool) {
        if self.sync.peek().closing {
            return;
        }
        let cancel = self.set_job(space, runs.first().copied());
        self.sync.write().workers += 1;
        let assistant = self.services().assistant.clone();
        let (updates, mut received) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            let outcome = assistant.sync(|sync| {
                let mut finished = Progress::default();
                for run in runs {
                    if cancel.is_cancelled() {
                        break;
                    }
                    if resume {
                        sync.resume(space, run)?;
                    }
                    let report = |progress: Result<Progress, SyncError>| {
                        if let Ok(progress) = progress {
                            let _ = updates.send(Update::Progress(run, sum(&finished, progress)));
                        }
                    };
                    report(sync.progress(space, run));
                    let progress = sync.drive(space, run, &cancel, &mut |_| report(sync.progress(space, run)))?;
                    finished = sum(&finished, progress);
                }
                Ok(finished)
            });
            let _ = updates.send(Update::End(outcome));
        });
        spawn_forever(async move {
            while let Some(update) = received.recv().await {
                let (run, progress, ended) = match update {
                    Update::Progress(run, progress) => (Some(run), Some(progress), false),
                    Update::End(Ok(progress)) => (None, Some(progress), true),
                    Update::End(Err(error)) => {
                        self.sync_failed("sync.drive", space, &error);
                        (None, None, true)
                    }
                };
                if ended {
                    self.sync.write().workers -= 1;
                }
                if let Some(job) = self.sync.write().jobs.get_mut(&space) {
                    job.running = !ended;
                    job.run = run.or(job.run);
                    if let Some(progress) = progress {
                        job.progress = progress;
                    }
                }
                self.changed();
            }
        });
    }

    fn cancel_sync(self, space: SpaceId) {
        let job = self.sync.peek().jobs.get(&space).cloned();
        let Some(Job {
            run: Some(run), cancel, ..
        }) = job
        else {
            return;
        };
        cancel.cancel();
        if let Err(error) = self.services().assistant.sync(|sync| sync.cancel(space, run)) {
            self.sync_failed("sync.cancel", space, &error);
        }
        self.changed();
    }
}

fn left_out(preview: &Preview, excluded: &BTreeSet<String>) -> Vec<SourceRef> {
    let items = preview.items.iter();
    let unchecked = items.filter(|item| excluded.contains(&item.source.to_string()));
    unchecked.map(|item| item.source.clone()).collect()
}

fn sum(earlier: &Progress, mut progress: Progress) -> Progress {
    progress.pending += earlier.pending;
    progress.running += earlier.running;
    progress.done += earlier.done;
    progress.cancelled += earlier.cancelled;
    progress.waiting_approval += earlier.waiting_approval;
    progress.failures.extend(earlier.failures.iter().cloned());
    progress
}

fn unfinished(progress: &Progress) -> usize {
    progress.pending + progress.running
}

fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {many}")
    }
}

// Excerpts already waiting in a run: resuming sends them, a new run would not.
fn queued(ctl: Ctl, space: SpaceId) -> Vec<ExcerptRef> {
    let assistant = &ctl.services().assistant;
    let runs = assistant.runs(space).unwrap_or_default();
    let tasks = runs.into_iter().filter_map(|run| assistant.queue.run(space, run).ok());
    tasks
        .flat_map(|run| run.tasks)
        .filter(|task| matches!(task.state, JobState::Pending | JobState::Running))
        .map(|task| task.excerpt)
        .collect()
}

fn kind_label(item: &Item) -> &'static str {
    match item.kind {
        Some(SyncKind::Note) => "nota",
        Some(SyncKind::Highlight) => "marcação",
        Some(SyncKind::BookNote) => "nota de livro",
        None => "removida",
    }
}

fn summary(items: &[&Item]) -> String {
    let of = |kind| items.iter().filter(|item| item.kind == Some(kind)).count();
    format!(
        "Novos ou alterados: {}, {} e {}.",
        count(of(SyncKind::Note), "nota", "notas"),
        count(of(SyncKind::Highlight), "marcação", "marcações"),
        count(of(SyncKind::BookNote), "nota de livro", "notas de livro"),
    )
}

pub fn drafts_waiting(ctl: Ctl, space: SpaceId) -> usize {
    let drafts = ctl.services().assistant.drafting().list(space).unwrap_or_default();
    drafts.iter().filter(|draft| draft.state().is_pending()).count()
}

#[component]
pub fn SyncView(id: ReadSignal<SpaceId>) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let id = id();
    let name = ctl.services().spaces.find(id).ok().flatten();
    let name = name.map(|space| space.name.as_str().to_owned()).unwrap_or_default();
    let mut excluded = use_signal(BTreeSet::<String>::new);
    let preview = use_resource(move || {
        ctl.watch_data();
        let assistant = ctl.services().assistant.clone();
        async move { off(move || assistant.sync(|sync| sync.preview(id))).await }
    });
    let state = (ctl.sync)();
    let job = state.jobs.get(&id).cloned();
    let running = job.as_ref().is_some_and(|job| job.running);
    let consent = state.consent.filter(|consent| consent.space == id);
    let ready = ctl.provider_ready();
    let shown = preview.read().clone();
    let waiting = drafts_waiting(ctl, id);
    rsx! {
        div { class: "page",
            button { class: "link", onclick: move |_| ctl.request(Action::Go(Screen::Space(id))), "← {name}" }
            h1 { "Gerar cards de {name}" }
            ProviderLine {}
            div { class: "row",
                button {
                    id: "review-drafts",
                    onclick: move |_| ctl.request(Action::Go(Screen::Drafts(id))),
                    "Revisar rascunhos ({waiting})"
                }
            }
            if let Some(job) = job {
                SyncResult { id, job_running: job.running, progress: job.progress }
            }
            Unfinished { id, busy: running }
            match shown {
                None => rsx! { p { class: "muted", role: "status", "Lendo o material do estudo…" } },
                Some(None) => rsx! { p { class: "problem", role: "alert", "Não foi possível montar a prévia." } },
                Some(Some(Err(error))) => rsx! { p { class: "problem", role: "alert", {sync_message(&error)} } },
                Some(Some(Ok(preview))) => {
                    let known = ctl.services().assistant.providers.cards(&preview.provider).is_ok();
                    let queued = queued(ctl, id);
                    let pending: Vec<&Item> = preview
                        .items
                        .iter()
                        .filter(|item| matches!(item.change, Change::New | Change::Changed))
                        .filter(|item| item.excerpts.is_empty() || !item.excerpts.iter().all(|one| queued.contains(one)))
                        .collect();
                    let unchanged = preview.items.iter().filter(|item| item.change == Change::Unchanged).count();
                    let removed = preview.items.iter().filter(|item| item.change == Change::Removed).count();
                    let oversize: usize = preview.items.iter().map(|item| item.oversize).sum();
                    let chosen = pending
                        .iter()
                        .filter(|item| !excluded().contains(&item.source.to_string()) && !item.excerpts.is_empty())
                        .count();
                    let provider = provider_name(&preview.provider);
                    let sent = preview.clone();
                    let confirmed = preview.clone();
                    let written = preview.clone();
                    rsx! {
                        p { id: "sync-summary", {summary(&pending)} }
                        p { class: "muted",
                            "Sem mudança: {unchanged}. Removidos desde o último Sync: {removed}."
                        }
                        if oversize > 0 {
                            p { class: "problem",
                                {count(oversize, "bloco grande demais não será enviado.", "blocos grandes demais não serão enviados.")}
                            }
                        }
                        ul { class: "list", id: "sync-preview",
                            for item in pending {
                                {
                                    let source = item.source.to_string();
                                    let excerpts = count(item.excerpts.len(), "trecho", "trechos");
                                    let change = if item.change == Change::New { "novo" } else { "alterado" };
                                    rsx! {
                                        li { key: "{source}",
                                            label { class: "grow",
                                                input {
                                                    r#type: "checkbox",
                                                    aria_label: "Incluir {item.title}",
                                                    checked: !excluded().contains(&source),
                                                    onchange: move |event| {
                                                        if event.checked() {
                                                            excluded.write().remove(&source);
                                                        } else {
                                                            excluded.write().insert(source.clone());
                                                        }
                                                    },
                                                }
                                                " {item.title}"
                                            }
                                            span { class: "tag", "{kind_label(item)} · {change} · {excerpts}" }
                                        }
                                    }
                                }
                            }
                        }
                        if !known {
                            p { class: "problem", role: "alert",
                                "O provedor configurado é desconhecido: {provider}. Nada é enviado a outro provedor. Ajuste em Configurações."
                            }
                        }
                        if let Some(consent) = consent {
                            div { id: "consent", class: "alert info", role: "dialog", aria_label: "Confirmar o primeiro envio",
                                p { "Na primeira vez, confirme o envio. O provedor é o {provider}, que usa a sua assinatura e envia o conteúdo à Anthropic." }
                                p { "Vão para ele: o texto das notas selecionadas, os trechos marcados e as notas dos livros selecionados, com os títulos, e os cards deste estudo usados como exemplo e para evitar repetição." }
                                p { "O Claude Code acrescenta a cada pedido o e-mail da conta, o caminho da pasta de trabalho (que fica em {ctl.services().assistant.scratch.display()} e pode conter o seu nome de usuário do Windows), o sistema operacional e a data." }
                                div { class: "row",
                                    button {
                                        id: "decline-send",
                                        onmounted: focus,
                                        onclick: move |_| {
                                            ctl.decline_consent();
                                        },
                                        "Não enviar"
                                    }
                                    button {
                                        id: "confirm-send",
                                        class: "primary",
                                        onclick: move |_| {
                                            ctl.generate(id, consent.preview.clone(), consent.excluded.clone(), true);
                                        },
                                        "Enviar e gerar"
                                    }
                                }
                            }
                        } else {
                            div { class: "row",
                                button {
                                    id: "generate",
                                    class: "primary",
                                    disabled: !ready || !known || running || (chosen == 0 && removed == 0),
                                    onclick: move |_| {
                                        let left_out = left_out(&confirmed, &excluded.peek());
                                        ctl.generate(id, sent.clone(), left_out, false);
                                    },
                                    "Gerar cards dos selecionados"
                                }
                                if (!ready || !known) && (chosen > 0 || removed > 0) {
                                    button {
                                        disabled: running,
                                        onclick: move |_| {
                                            let left_out = left_out(&written, &excluded.peek());
                                            ctl.write_only(id, written.clone(), left_out);
                                        },
                                        "Gravar só na busca, sem gerar cards"
                                    }
                                }
                                span { class: "muted", "Envia ao {provider}." }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SyncResult(id: SpaceId, job_running: bool, progress: Progress) -> Element {
    let ctl = use_context::<Ctl>();
    let total = progress.done + progress.cancelled + unfinished(&progress);
    let failures: Vec<(String, &'static str)> = progress
        .failures
        .iter()
        .map(|(source, failure)| (source_title(ctl, id, source), failure_message(*failure)))
        .collect();
    rsx! {
        section { id: "sync-result", role: "status",
            if job_running {
                p { id: "sync-progress", "Gerando cards: {progress.done} de {total} trechos concluídos. Você pode continuar usando o app." }
                button { id: "cancel", onclick: move |_| ctl.cancel_sync(id), "Cancelar" }
            } else {
                p { "Concluídos: {progress.done}. Pendentes: {unfinished(&progress)}." }
                p { "Rascunhos aguardando aprovação: {progress.waiting_approval}." }
                if progress.cancelled > 0 {
                    p { "Cancelados: {progress.cancelled}. O material continua na prévia para gerar de novo." }
                }
            }
            ul { class: "list",
                for (number, (title, reason)) in failures.into_iter().enumerate() {
                    li { key: "{number}", span { class: "grow", "{title}" } span { class: "problem", "{reason}" } }
                }
            }
        }
    }
}

fn source_title(ctl: Ctl, space: SpaceId, source: &SourceRef) -> String {
    match source {
        SourceRef::Note { note } => {
            let found = ctl.services().notes().open(*note);
            found.map_or_else(|_| "Nota excluída".to_owned(), |note| note.title.as_str().to_owned())
        }
        SourceRef::EpubExcerpt { book, .. } => {
            let shelf = ctl.services().library.reading().shelf(space).unwrap_or_default();
            let found = shelf.into_iter().find(|one| one.book.sha256 == *book);
            found.map_or_else(|| "Livro removido".to_owned(), |one| one.title().as_str().to_owned())
        }
        SourceRef::Class { .. } | SourceRef::Repository { .. } => "Outra origem".to_owned(),
    }
}

#[component]
fn Unfinished(id: SpaceId, busy: bool) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let assistant = ctl.services().assistant.clone();
    let left: Vec<(SyncRunId, Progress)> = assistant
        .runs(id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|run| {
            let progress = assistant.sync(|sync| sync.progress(id, run)).ok()?;
            (unfinished(&progress) > 0).then_some((run, progress))
        })
        .collect();
    if busy || left.is_empty() {
        return rsx! {};
    }
    let done: usize = left.iter().map(|(_, progress)| progress.done).sum();
    let pending: usize = left.iter().map(|(_, progress)| unfinished(progress)).sum();
    let ready = ctl.provider_ready();
    rsx! {
        section { id: "unfinished",
            p { "Há trabalho pendente. Concluídos: {done}. Pendentes: {pending}." }
            button {
                id: "resume",
                disabled: !ready,
                onclick: move |_| ctl.drive(id, left.iter().map(|(run, _)| *run).collect(), true),
                "Retomar os pendentes"
            }
        }
    }
}
