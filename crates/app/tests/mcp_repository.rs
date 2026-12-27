#![cfg(test)]

#[allow(dead_code)]
#[path = "../../adapter-system/tests/support/mod.rs"]
mod git;
mod support;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use adapter_system::{FolderRepos, SystemClock};
use app::{LiveProjectNotes, SpacesProjects};
use brain::{Chunk, ChunkIndex};
use kernel::{ChunkId, Sha256, SourceRef, SpaceId};
use projects::{Ports, Projects};
use serde_json::{Value, json};
use spaces::SpaceKind;
use support::{Client, World, connect_from};

fn project(world: &World, name: &str, folder: &Path) -> SpaceId {
    let id = world
        .spaces(|spaces| spaces.create(SpaceKind::Project, name))
        .expect("project")
        .id;
    let repository = world.database.projects();
    let spaces = SpacesProjects(Arc::new(world.database.spaces()));
    let notes = LiveProjectNotes(Arc::new(world.database.notes()));
    let projects = Projects::new(Ports {
        repository: &repository,
        spaces: &spaces,
        notes: &notes,
        locator: &FolderRepos,
        clock: &SystemClock,
        ids: world.ids.as_ref(),
    });
    projects.link(id, Some(folder), None).expect("link");
    id
}

fn started_in(world: &World, directory: &Path, rest: &[&str]) -> Client {
    connect_from(Some(directory), &world.arguments(rest), &[])
}

fn names(client: &Client) -> Vec<String> {
    let listed = client.ok("list_spaces", json!({}));
    let spaces = listed["spaces"].as_array().expect("spaces");
    let mut names: Vec<String> = spaces
        .iter()
        .filter_map(|space| space["name"].as_str().map(str::to_owned))
        .collect();
    names.sort();
    names
}

fn indexed(world: &World, space: SpaceId, title: &str) {
    let source = SourceRef::note(world.note(space, title, "pulsar"));
    let chunk = Chunk {
        id: ChunkId::from(world.ids.next_id()),
        space,
        source: source.clone(),
        hash: Sha256::from_bytes([1; 32]),
        title: title.to_owned(),
        headings: Vec::new(),
        body: "pulsar".to_owned(),
    };
    let index = world.database.brain();
    index.replace(space, &source, &[chunk]).expect("chunk");
}

fn created(client: &Client) -> Value {
    client.ok("create_note", json!({"title": "Pelo repositório", "body": "quasar"}))
}

#[test]
fn repositorio_ligado_a_um_projeto() {
    let repos = git::repositories();
    let world = World::new();
    let study = world.study("ML");
    let id = project(&world, "brain", &repos.main);
    world.link(id, study);
    let apart = world.study("Francês");
    for (space, title) in [(id, "Do projeto"), (study, "Do estudo ligado"), (apart, "Alheia")] {
        indexed(&world, space, title);
    }
    let deep = repos.main.join("src").join("fundo");

    for directory in [&repos.main, &deep, &repos.worktree, &repos.worktree.join("src")] {
        let client = started_in(&world, directory, &[]);
        assert_eq!(names(&client), ["brain"], "{}", directory.display());
    }
    let client = started_in(&world, &deep, &[]);
    let found = client.ok("search_brain", json!({"question": "pulsar"}));
    let results = found["results"].as_array().expect("results");
    let mut titles: Vec<&str> = results.iter().filter_map(|one| one["title"].as_str()).collect();
    titles.sort_unstable();
    assert_eq!(titles, ["Do estudo ligado", "Do projeto"]);
    created(&client);
    assert_eq!(world.notes(|notes| notes.list(id)).expect("notes").len(), 2);
    client.refused("list_notes", json!({"space": "ML"}));
}

#[test]
fn repositorio_em_dois_projetos_exige_indicar_um() {
    let repos = git::repositories();
    let world = World::new();
    project(&world, "brain", &repos.main);
    let other = project(&world, "servidor", &repos.worktree);
    let client = started_in(&world, &repos.main, &[]);

    assert_eq!(names(&client), ["brain", "servidor"]);
    let refusal = client.refused("list_notes", json!({}));
    assert!(
        refusal.contains("\"brain\"") && refusal.contains("\"servidor\""),
        "{refusal}"
    );
    client.ok("create_note", json!({"space": "servidor", "title": "x", "body": ""}));
    assert_eq!(world.notes(|notes| notes.list(other)).expect("notes").len(), 1);
}

#[test]
fn outside_a_linked_repository_everything_is_refused_with_how_to_configure() {
    let repos = git::repositories();
    let world = World::new();
    project(&world, "brain", &repos.main);
    let outside = tempfile::tempdir().expect("tempdir");

    for directory in [outside.path(), repos.separate.as_path(), repos.submodule.as_path()] {
        let client = started_in(&world, directory, &[]);
        let refusal = client.refused("list_spaces", json!({}));
        assert!(refusal.contains("--space"), "{refusal}");
        assert!(refusal.contains("repositório"), "{refusal}");
        assert!(refusal.contains("Ligar repositório"), "{refusal}");
        assert!(!refusal.contains("brain\""), "{refusal}");
    }
}

#[test]
fn a_configured_space_wins_over_the_repository() {
    let repos = git::repositories();
    let world = World::new();
    world.study("ML");
    project(&world, "brain", &repos.main);

    let client = started_in(&world, &repos.main, &["--space", "ML"]);

    assert_eq!(names(&client), ["ML"]);
}

#[test]
fn an_archived_project_gives_no_scope() {
    let repos = git::repositories();
    let world = World::new();
    let id = project(&world, "brain", &repos.main);
    world.spaces(|spaces| spaces.archive(id)).expect("archive");

    let client = started_in(&world, &repos.main, &[]);

    client.refused("list_spaces", json!({}));
}

// Claude Code names the project folder here and does not promise the directory it starts servers in.
#[test]
fn the_project_folder_named_by_the_client_is_preferred() {
    let repos = git::repositories();
    let world = World::new();
    project(&world, "brain", &repos.main);
    let outside = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(outside.path().join("src")).expect("folder");
    let named = repos.main.display().to_string();

    let client = connect_from(
        Some(outside.path()),
        &world.arguments(&[]),
        &[("CLAUDE_PROJECT_DIR", named)],
    );

    assert_eq!(names(&client), ["brain"]);
}

#[test]
fn closing_the_client_waits_for_the_server_to_leave_its_folder() {
    let world = World::new();
    world.study("ML");

    for attempt in 0..20 {
        let folder = tempfile::tempdir().expect("tempdir");
        let client = started_in(&world, folder.path(), &["--space", "ML"]);

        drop(client);

        fs::remove_dir(folder.path()).unwrap_or_else(|error| panic!("attempt {attempt}: {error}"));
    }
}
