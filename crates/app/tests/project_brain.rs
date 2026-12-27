#![cfg(test)]

use adapter_system::FileLog;
use app::{Layout, compose};
use driving_desktop::project_brain::{Choice, record, states};
use driving_desktop::services::Services;
use kernel::{NoteId, SpaceId};
use notes::{NoteDraft, NoteEdit};
use projects::BrainState;
use spaces::SpaceKind;
use tempfile::TempDir;

struct World {
    services: Services,
    project: SpaceId,
    architecture: NoteId,
    ideas: NoteId,
    _dir: TempDir,
}

fn note(services: &Services, space: SpaceId, title: &str, body: &str) -> NoteId {
    let draft = NoteDraft { title, body, tags: &[] };
    services.notes().create(space, draft).expect("note").id
}

fn space(services: &Services, kind: SpaceKind, name: &str) -> SpaceId {
    services.spaces().create(kind, name).expect("space").id
}

fn world() -> World {
    let dir = tempfile::tempdir().expect("tempdir");
    let layout = Layout::new(dir.path().to_owned());
    let services = compose(&layout, FileLog::new(layout.logs.clone(), 1 << 20, 2))
        .unwrap_or_else(|failure| panic!("{}", failure.message));
    let project = space(&services, SpaceKind::Project, "brain");
    let architecture = note(
        &services,
        project,
        "Arquitetura",
        "As portas isolam o quasar do domínio.",
    );
    let ideas = note(&services, project, "Ideias", "Um quasar de ideias soltas.");
    World {
        services,
        project,
        architecture,
        ideas,
        _dir: dir,
    }
}

impl World {
    fn found(&self, from: SpaceId) -> Vec<String> {
        let scope = self.services.spaces().search_scope(from).expect("scope");
        let found = self.services.assistant.find_words(&scope, "quasar").expect("search");
        let mut titles: Vec<String> = found.into_iter().map(|one| one.chunk.title).collect();
        titles.sort();
        titles.dedup();
        titles
    }

    fn state(&self, note: NoteId) -> Option<BrainState> {
        let states = states(&self.services, self.project).expect("states");
        states.into_iter().find(|(one, _)| *one == note).map(|(_, state)| state)
    }

    fn edit(&self, note: NoteId, body: &str) {
        let revision = self.services.notes().open(note).expect("open").revision;
        let edit = NoteEdit {
            body: Some(body),
            ..NoteEdit::default()
        };
        self.services.notes().save(note, revision, edit).expect("edit");
    }

    fn record(&self, choice: &Choice) {
        record(&self.services, self.project, choice).expect("record");
    }

    fn untouched_by_the_provider(&self) {
        let assistant = &self.services.assistant;
        assert_eq!(assistant.drafts.drafts(self.project).expect("drafts"), []);
        assert_eq!(assistant.runs(self.project).expect("runs"), []);
    }
}

#[test]
fn gravar_uma_nota() {
    let world = world();
    assert_eq!(world.found(world.project), Vec::<String>::new());

    world.record(&Choice::Notes(vec![world.architecture]));

    assert_eq!(world.found(world.project), ["Arquitetura"]);
    assert_eq!(world.state(world.architecture), Some(BrainState::UpToDate));
    assert_eq!(world.state(world.ideas), Some(BrainState::NotRecorded));
}

#[test]
fn nota_nao_gravada() {
    let world = world();
    world.record(&Choice::Project);

    world.edit(world.ideas, "Outro quasar.");

    assert_eq!(world.state(world.ideas), Some(BrainState::Changed));
    assert_eq!(world.state(world.architecture), Some(BrainState::UpToDate));
    world.record(&Choice::Notes(vec![world.ideas]));
    assert_eq!(world.state(world.ideas), Some(BrainState::UpToDate));
}

#[test]
fn busca_em_estudo() {
    let world = world();
    let study = space(&world.services, SpaceKind::Study, "ML");

    world.record(&Choice::Project);

    assert_eq!(world.found(study), Vec::<String>::new());
    assert_eq!(world.found(world.project), ["Arquitetura", "Ideias"]);
}

#[test]
fn gravar_projeto_no_brain() {
    let world = world();

    world.record(&Choice::Project);

    assert_eq!(world.found(world.project), ["Arquitetura", "Ideias"]);
    world.untouched_by_the_provider();
}

#[test]
fn what_left_the_project_leaves_the_search_when_the_whole_project_is_recorded() {
    let world = world();
    world.record(&Choice::Project);
    world.services.notes().trash(world.ideas).expect("trash");
    assert_eq!(world.state(world.ideas), Some(BrainState::Removed));

    world.record(&Choice::Notes(vec![world.architecture]));
    assert_eq!(world.state(world.ideas), Some(BrainState::Removed));
    world.record(&Choice::Project);

    assert_eq!(world.state(world.ideas), None);
    assert_eq!(world.found(world.project), ["Arquitetura"]);
}

#[test]
fn only_live_notes_of_an_active_project_are_recorded() {
    let world = world();
    let other = space(&world.services, SpaceKind::Project, "servidor");
    let foreign = note(&world.services, other, "Alheia", "quasar");
    let study = space(&world.services, SpaceKind::Study, "ML");
    let studied = note(&world.services, study, "Aula", "quasar");

    let chosen = Choice::Notes(vec![world.architecture, foreign]);
    assert!(record(&world.services, world.project, &chosen).is_err());
    assert!(record(&world.services, study, &Choice::Notes(vec![studied])).is_err());
    world.services.spaces().archive(world.project).expect("archive");
    assert!(record(&world.services, world.project, &Choice::Project).is_err());

    for space in [world.project, study] {
        assert_eq!(world.services.assistant.index.sources(space).expect("sources"), []);
    }
}
