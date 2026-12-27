use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

const NAMES: [&str; 2] = ["claude.exe", "claude.cmd"];

pub(crate) fn variable<'a>(environment: &'a [(OsString, OsString)], name: &str) -> Option<&'a OsStr> {
    let found = environment.iter().find(|(key, _)| key.eq_ignore_ascii_case(name));
    found.map(|(_, value)| value.as_os_str())
}

// Only absolute entries: a relative one would run what the current directory holds.
pub fn locate(environment: &[(OsString, OsString)]) -> Option<PathBuf> {
    let listed = variable(environment, "PATH").map(|path| std::env::split_paths(path).collect::<Vec<_>>());
    let installed = variable(environment, "USERPROFILE").map(|home| PathBuf::from(home).join(".local").join("bin"));
    listed
        .unwrap_or_default()
        .into_iter()
        .chain(installed)
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| NAMES.map(|name| folder.join(name)))
        .find(|candidate| candidate.is_file())
}
