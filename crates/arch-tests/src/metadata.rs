use std::path::Path;

use cargo_metadata::{DependencyKind, MetadataCommand};

use crate::{Dependency, Kind, Package};

pub fn read_workspace(manifest_path: &Path) -> Result<Vec<Package>, cargo_metadata::Error> {
    let metadata = MetadataCommand::new().manifest_path(manifest_path).no_deps().exec()?;
    let members = metadata.workspace_packages();
    let member_dirs: Vec<_> = members
        .iter()
        .filter_map(|member| member.manifest_path.parent())
        .collect();
    let packages = members.iter().map(|member| Package {
        name: member.name.to_string(),
        dependencies: member
            .dependencies
            .iter()
            .map(|dependency| Dependency {
                name: dependency.name.clone(),
                kind: match dependency.kind {
                    DependencyKind::Development => Kind::Dev,
                    DependencyKind::Build => Kind::Build,
                    _ => Kind::Normal,
                },
                internal: dependency
                    .path
                    .as_deref()
                    .is_some_and(|path| member_dirs.contains(&path)),
            })
            .collect(),
    });
    Ok(packages.collect())
}
