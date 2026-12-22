// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Finding the speech and language engines Phosphor already installed, so
//! Film can use them without Phosphor running. Film downloads nothing: if
//! an engine isn't here, it says what to install and where to look.

use std::path::{Path, PathBuf};

pub fn data_home() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from("/nonexistent"))
}

pub fn phosphor_dir() -> PathBuf {
    data_home().join("phosphor")
}

fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

pub fn which(name: &str) -> Option<PathBuf> {
    let extra = [
        dirs::home_dir().unwrap_or_default().join(".local/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .chain(extra)
        .map(|d| d.join(name))
        .find(|p| runnable(p))
}

/// The llama-server to run: Phosphor's own copy first, then the system's.
/// Same search order as Phosphor itself.
pub fn llama_server() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PHOSPHOR_LLAMA_SERVER").map(PathBuf::from) {
        if runnable(&p) {
            return Some(p);
        }
    }
    llama_server_in(&phosphor_dir().join("llama.cpp"))
        .or_else(|| which("llama-server"))
        .or_else(|| which("llama-cpp-server"))
}

pub fn llama_server_in(dir: &Path) -> Option<PathBuf> {
    let current = dir.join("current/llama-server");
    if runnable(&current) {
        return Some(current);
    }
    let mut own: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|d| d.path().join("llama-server"))
        .filter(|p| runnable(p))
        .collect();
    own.sort();
    own.pop()
}

/// A way to turn speech into captions on this machine.
#[derive(Clone, Debug, PartialEq)]
pub enum Ears {
    /// Phosphor's own speech engine and one of its models.
    Phosphor { python: PathBuf, model: PathBuf },
    /// whisper.cpp with a ggml model file.
    WhisperCpp { exe: PathBuf, model: PathBuf },
}

impl Ears {
    pub fn label(&self) -> String {
        let (m, how) = match self {
            Ears::Phosphor { model, .. } => (model, "Phosphor's speech engine"),
            Ears::WhisperCpp { model, .. } => (model, "whisper.cpp"),
        };
        let name = m
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = name.trim_start_matches("ggml-").trim_end_matches(".bin");
        format!("{name} · {how}")
    }
}

/// Every engine + model pair found, Phosphor's first.
pub fn ears(extra_model: Option<&Path>) -> Vec<Ears> {
    let mut v = Vec::new();
    let ph = phosphor_dir();
    let python = ph.join("venv/bin/python");
    if runnable(&python) {
        if let Ok(d) = std::fs::read_dir(ph.join("whisper")) {
            let mut models: Vec<PathBuf> = d
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.join("model.bin").is_file())
                .collect();
            models.sort();
            v.extend(models.into_iter().map(|model| Ears::Phosphor {
                python: python.clone(),
                model,
            }));
        }
    }
    if let Some(exe) = which("whisper-cli").or_else(|| which("whisper-cpp")) {
        let mut models: Vec<PathBuf> = extra_model.map(|p| p.to_path_buf()).into_iter().collect();
        for d in [
            data_home().join("phosphor-film/whisper"),
            ph.join("whisper"),
            data_home().join("whisper.cpp/models"),
            PathBuf::from("/usr/share/whisper.cpp/models"),
        ] {
            let mut here: Vec<PathBuf> = std::fs::read_dir(d)
                .map(|r| r.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            here.retain(|p| {
                p.extension().is_some_and(|e| e == "bin")
                    && p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("ggml-"))
            });
            here.sort();
            models.extend(here);
        }
        models.dedup();
        v.extend(
            models
                .into_iter()
                .filter(|m| m.is_file())
                .map(|model| Ears::WhisperCpp {
                    exe: exe.clone(),
                    model,
                }),
        );
    }
    v
}

pub const NO_EARS: &str =
    "No speech engine was found. If you install Phosphor with a speech model, Film uses \
     that one automatically. Or install whisper.cpp (the whisper-cli program) and pick a \
     ggml-….bin model. Everything runs on this computer; Film never downloads it for you.";

pub const NO_BRAIN: &str =
    "The llama.cpp engine wasn't found. Open Phosphor once and let it set up llama.cpp, and \
     Film will use that copy (Phosphor doesn't have to be open afterwards). A llama-server \
     on your PATH works too.";

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn exe(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn finds_phosphors_llama_the_way_phosphor_does() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(llama_server_in(d.path()), None);
        exe(&d.path().join("b100-cpu/llama-server"));
        exe(&d.path().join("b200-cuda/llama-server"));
        std::fs::create_dir_all(d.path().join("b300-broken")).unwrap();
        std::fs::write(d.path().join("b300-broken/llama-server"), "").unwrap();
        assert!(llama_server_in(d.path())
            .unwrap()
            .ends_with("b200-cuda/llama-server"));
        exe(&d.path().join("current/llama-server"));
        assert!(llama_server_in(d.path())
            .unwrap()
            .ends_with("current/llama-server"));
    }
}
