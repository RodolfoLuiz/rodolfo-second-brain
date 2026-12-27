use arch_tests::{Dependency, Kind, Package, Rule, Violation, violations};

const CONTEXTS: [&str; 7] = ["spaces", "notes", "reading", "cards", "brain", "projects", "classes"];

fn internal(name: &str, kind: Kind) -> Dependency {
    Dependency {
        name: name.to_owned(),
        kind,
        internal: true,
    }
}

fn external(name: &str, kind: Kind) -> Dependency {
    Dependency {
        name: name.to_owned(),
        kind,
        internal: false,
    }
}

fn check(package: &str, dependency: Dependency) -> Vec<Violation> {
    violations(&[Package {
        name: package.to_owned(),
        dependencies: vec![dependency],
    }])
}

fn assert_allowed(package: &str, dependency: Dependency) {
    let found = check(package, dependency.clone());
    assert!(found.is_empty(), "{package} -> {dependency:?}: {found:?}");
}

fn assert_rejected(package: &str, dependency: Dependency, rule: Rule) {
    let expected = Violation {
        package: package.to_owned(),
        dependency: Some((dependency.name.clone(), dependency.kind)),
        rule,
    };
    assert_eq!(check(package, dependency), vec![expected]);
}

#[test]
fn contexts_may_depend_on_kernel() {
    for context in CONTEXTS {
        assert_allowed(context, internal("kernel", Kind::Normal));
    }
}

#[test]
fn contexts_may_not_depend_on_other_contexts() {
    assert_rejected("notes", internal("spaces", Kind::Normal), Rule::ForbiddenInternal);
    assert_rejected("spaces", internal("brain", Kind::Normal), Rule::ForbiddenInternal);
    assert_rejected("cards", internal("notes", Kind::Build), Rule::ForbiddenInternal);
}

#[test]
fn only_brain_may_depend_on_spaces() {
    assert_allowed("brain", internal("spaces", Kind::Normal));
    assert_rejected("brain", internal("notes", Kind::Normal), Rule::ForbiddenInternal);
    for context in CONTEXTS
        .into_iter()
        .filter(|context| !["brain", "spaces"].contains(context))
    {
        assert_rejected(context, internal("spaces", Kind::Normal), Rule::ForbiddenInternal);
    }
}

#[test]
fn contexts_may_not_depend_on_outer_layers() {
    for outer in [
        "sync",
        "backup",
        "adapter-sqlite",
        "driving-desktop",
        "app",
        "arch-tests",
    ] {
        assert_rejected("notes", internal(outer, Kind::Normal), Rule::ForbiddenInternal);
    }
}

#[test]
fn kernel_depends_on_nothing_internal() {
    for other in ["spaces", "sync", "adapter-system", "driving-desktop", "app"] {
        assert_rejected("kernel", internal(other, Kind::Normal), Rule::ForbiddenInternal);
    }
}

#[test]
fn orchestration_depends_only_on_contexts_and_kernel() {
    for package in ["sync", "backup"] {
        for allowed in CONTEXTS.into_iter().chain(["kernel"]) {
            assert_allowed(package, internal(allowed, Kind::Normal));
        }
        for forbidden in ["adapter-sqlite", "driving-desktop", "app"] {
            assert_rejected(package, internal(forbidden, Kind::Normal), Rule::ForbiddenInternal);
        }
    }
    assert_rejected("sync", internal("backup", Kind::Normal), Rule::ForbiddenInternal);
}

#[test]
fn adapters_depend_only_inwards() {
    for allowed in ["kernel", "notes", "sync", "backup"] {
        assert_allowed("adapter-sqlite", internal(allowed, Kind::Normal));
    }
    for forbidden in ["adapter-system", "driving-desktop", "app"] {
        for kind in [Kind::Normal, Kind::Dev, Kind::Build] {
            assert_rejected("adapter-sqlite", internal(forbidden, kind), Rule::ForbiddenInternal);
        }
    }
}

#[test]
fn entries_never_depend_on_adapters() {
    for allowed in ["kernel", "notes", "sync", "backup"] {
        assert_allowed("driving-desktop", internal(allowed, Kind::Normal));
    }
    for forbidden in ["adapter-sqlite", "driving-mcp", "app"] {
        for kind in [Kind::Normal, Kind::Dev, Kind::Build] {
            assert_rejected("driving-desktop", internal(forbidden, kind), Rule::ForbiddenInternal);
        }
    }
}

#[test]
fn app_is_the_only_one_that_knows_adapters() {
    for allowed in ["kernel", "notes", "sync", "backup", "adapter-sqlite", "driving-desktop"] {
        assert_allowed("app", internal(allowed, Kind::Normal));
    }
    assert_rejected("app", internal("arch-tests", Kind::Normal), Rule::ForbiddenInternal);
}

#[test]
fn domain_allows_only_listed_external_crates() {
    for package in CONTEXTS.into_iter().chain(["kernel"]) {
        for allowed in ["thiserror", "uuid", "time", "serde"] {
            assert_allowed(package, external(allowed, Kind::Normal));
        }
        for kind in [Kind::Normal, Kind::Build] {
            assert_rejected(package, external("rusqlite", kind), Rule::ForbiddenExternal);
            assert_rejected(package, external("proptest", kind), Rule::ForbiddenExternal);
        }
    }
}

#[test]
fn external_crate_named_like_a_workspace_layer_is_still_external() {
    assert_rejected("notes", external("kernel", Kind::Normal), Rule::ForbiddenExternal);
}

#[test]
fn domain_dev_dependencies_accept_testkit_and_test_libraries_only() {
    for package in ["kernel", "notes"] {
        assert_allowed(package, internal("testkit", Kind::Dev));
        assert_allowed(package, external("proptest", Kind::Dev));
        assert_allowed(package, external("serde", Kind::Dev));
        assert_rejected(package, external("rusqlite", Kind::Dev), Rule::ForbiddenExternal);
        assert_rejected(package, internal("adapter-sqlite", Kind::Dev), Rule::ForbiddenInternal);
    }
}

#[test]
fn testkit_is_only_a_dev_dependency() {
    for package in ["kernel", "notes", "sync", "adapter-sqlite", "driving-desktop", "app"] {
        assert_allowed(package, internal("testkit", Kind::Dev));
        for kind in [Kind::Normal, Kind::Build] {
            assert_rejected(package, internal("testkit", kind), Rule::TestkitOutsideDev);
        }
    }
}

#[test]
fn testkit_depends_only_on_the_inner_layers() {
    for allowed in ["kernel", "notes", "sync", "backup"] {
        assert_allowed("testkit", internal(allowed, Kind::Normal));
    }
    assert_allowed("testkit", external("proptest", Kind::Normal));
    for forbidden in ["adapter-sqlite", "driving-desktop", "app"] {
        assert_rejected("testkit", internal(forbidden, Kind::Normal), Rule::ForbiddenInternal);
    }
}

#[test]
fn a_crate_may_dev_depend_on_itself() {
    assert_allowed("notes", internal("notes", Kind::Dev));
}

#[test]
fn unclassified_crate_is_a_violation() {
    let package = Package {
        name: "misc".to_owned(),
        dependencies: Vec::new(),
    };
    let expected = Violation {
        package: "misc".to_owned(),
        dependency: None,
        rule: Rule::Unclassified,
    };
    assert_eq!(violations(&[package]), vec![expected]);
}

#[test]
fn only_adapters_link_the_storage_engine() {
    for package in ["sync", "backup", "driving-mcp", "driving-desktop", "app"] {
        for kind in [Kind::Normal, Kind::Build] {
            assert_rejected(package, external("rusqlite", kind), Rule::StorageOutsideAdapter);
        }
        assert_allowed(package, external("rusqlite", Kind::Dev));
    }
    assert_allowed("adapter-sqlite", external("rusqlite", Kind::Normal));
}
