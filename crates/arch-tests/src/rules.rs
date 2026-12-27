const CONTEXTS: [&str; 7] = ["spaces", "notes", "reading", "cards", "brain", "projects", "classes"];
const ORCHESTRATION: [&str; 2] = ["sync", "backup"];
const DOMAIN_EXTERNAL: [&str; 4] = ["thiserror", "uuid", "time", "serde"];
const TEST_LIBRARIES: [&str; 1] = ["proptest"];
const STORAGE_ENGINE: &str = "rusqlite";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Normal,
    Dev,
    Build,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    pub kind: Kind,
    pub internal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Unclassified,
    ForbiddenInternal,
    ForbiddenExternal,
    TestkitOutsideDev,
    StorageOutsideAdapter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub package: String,
    pub dependency: Option<(String, Kind)>,
    pub rule: Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    Kernel,
    Context,
    Orchestration,
    Adapter,
    Entry,
    App,
    Testkit,
    ArchTests,
}

impl Layer {
    fn of(name: &str) -> Option<Self> {
        match name {
            "kernel" => Some(Self::Kernel),
            "app" => Some(Self::App),
            "testkit" => Some(Self::Testkit),
            "arch-tests" => Some(Self::ArchTests),
            _ if CONTEXTS.contains(&name) => Some(Self::Context),
            _ if ORCHESTRATION.contains(&name) => Some(Self::Orchestration),
            _ if name.starts_with("adapter-") => Some(Self::Adapter),
            _ if name.starts_with("driving-") => Some(Self::Entry),
            _ => None,
        }
    }

    fn is_domain(self) -> bool {
        matches!(self, Self::Kernel | Self::Context)
    }
}

pub fn violations(packages: &[Package]) -> Vec<Violation> {
    packages.iter().flat_map(package_violations).collect()
}

fn package_violations(package: &Package) -> Vec<Violation> {
    let violation = |dependency, rule| Violation {
        package: package.name.clone(),
        dependency,
        rule,
    };
    let Some(layer) = Layer::of(&package.name) else {
        return vec![violation(None, Rule::Unclassified)];
    };
    package
        .dependencies
        .iter()
        .filter_map(|dependency| {
            let broken = broken_rule(&package.name, layer, dependency)?;
            Some(violation(Some((dependency.name.clone(), dependency.kind)), broken))
        })
        .collect()
}

fn broken_rule(package: &str, layer: Layer, dependency: &Dependency) -> Option<Rule> {
    let name = dependency.name.as_str();
    let dev = dependency.kind == Kind::Dev;
    if !dependency.internal {
        if name == STORAGE_ENGINE && !dev && layer != Layer::Adapter && !layer.is_domain() {
            return Some(Rule::StorageOutsideAdapter);
        }
        let listed = DOMAIN_EXTERNAL.contains(&name) || (dev && TEST_LIBRARIES.contains(&name));
        return (layer.is_domain() && !listed).then_some(Rule::ForbiddenExternal);
    }
    if name == "testkit" {
        return (!dev).then_some(Rule::TestkitOutsideDev);
    }
    if dev && name == package {
        return None;
    }
    (!may_depend_on(package, layer, name)).then_some(Rule::ForbiddenInternal)
}

fn may_depend_on(package: &str, layer: Layer, dependency: &str) -> bool {
    let Some(target) = Layer::of(dependency) else {
        return false;
    };
    match layer {
        Layer::Kernel | Layer::ArchTests => false,
        Layer::Context => target == Layer::Kernel || (package == "brain" && dependency == "spaces"),
        Layer::Orchestration => matches!(target, Layer::Kernel | Layer::Context),
        Layer::Adapter | Layer::Entry | Layer::Testkit => {
            matches!(target, Layer::Kernel | Layer::Context | Layer::Orchestration)
        }
        Layer::App => !matches!(target, Layer::App | Layer::Testkit | Layer::ArchTests),
    }
}
