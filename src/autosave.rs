// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! A copy of unsaved work, so a crash or power cut costs seconds instead of
//! an evening. One file per running Film, removed on a normal close.

use crate::project::Project;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub fn dir() -> PathBuf {
    dirs::state_dir()
        .unwrap_or_else(crate::engines::data_home)
        .join("phosphor-film/recovery")
}

#[derive(Serialize, Deserialize)]
struct Copy_ {
    path: Option<PathBuf>,
    project: Project,
}

/// This run's copy. A lock held for as long as Film runs tells other runs
/// that the copy is in use (process numbers can't: Flatpak repeats them).
pub struct Session {
    file: PathBuf,
    _lock: std::fs::File,
}

impl Session {
    pub fn start(dir: &Path) -> std::io::Result<Session> {
        std::fs::create_dir_all(dir)?;
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let file = dir.join(format!("{id}-{}.json", std::process::id()));
        let lock = std::fs::File::create(file.with_extension("lock"))?;
        lock.try_lock().map_err(std::io::Error::other)?;
        Ok(Session { file, _lock: lock })
    }

    pub fn write(&self, p: &Project, path: Option<&Path>) -> std::io::Result<()> {
        let tmp = self.file.with_extension("tmp");
        let c = Copy_ {
            path: path.map(|p| p.to_path_buf()),
            project: p.clone(),
        };
        std::fs::write(&tmp, serde_json::to_vec(&c)?)?;
        std::fs::rename(tmp, &self.file)
    }

    /// Everything is saved: no copy needed.
    pub fn clear(&self) {
        let _ = std::fs::remove_file(&self.file);
    }

    /// Film is closing normally.
    pub fn end(&self) {
        self.clear();
        let _ = std::fs::remove_file(self.file.with_extension("lock"));
    }
}

pub struct Recovered {
    pub project: Project,
    pub path: Option<PathBuf>,
    file: PathBuf,
}

impl Recovered {
    pub fn name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.project.name.clone())
    }
    pub fn forget(&self) {
        let _ = std::fs::remove_file(&self.file);
        let _ = std::fs::remove_file(self.file.with_extension("lock"));
    }
}

/// Is the Film that wrote this copy still running?
fn alive(copy: &Path) -> bool {
    match std::fs::File::open(copy.with_extension("lock")) {
        Ok(f) => f.try_lock().is_err(),
        Err(_) => false,
    }
}

/// The newest copy left by a Film that isn't running any more.
pub fn find(dir: &Path) -> Option<Recovered> {
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter(|e| !alive(&e.path()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    v.sort();
    while let Some((_, f)) = v.pop() {
        if let Some(c) = std::fs::read(&f)
            .ok()
            .and_then(|b| serde_json::from_slice::<Copy_>(&b).ok())
        {
            return Some(Recovered {
                project: c.project,
                path: c.path,
                file: f,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_films_from_dead_sessions_come_back() {
        let d = tempfile::tempdir().unwrap();
        let mut p = Project::default();
        p.name = "Wedding".into();
        let s = Session::start(d.path()).unwrap();
        s.write(&p, None).unwrap();
        assert!(find(d.path()).is_none(), "it's still open");
        drop(s); // the lock goes with the process, however it ends
        std::fs::write(d.path().join("9999999999999999999-1.json"), "half a fi").unwrap();
        let r = find(d.path()).unwrap();
        assert_eq!(r.name(), "Wedding");
        r.forget();
        assert!(find(d.path()).is_none());
        let s = Session::start(d.path()).unwrap();
        s.write(&p, None).unwrap();
        s.end();
        drop(s);
        assert!(find(d.path()).is_none(), "a normal close leaves nothing");
    }
}
