// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The command bus: the hook for Phosphor and GGUF models.
//!
//! Every button in Film that changes the project goes through a `Command`.
//! The same commands can arrive as JSON, one per line, over a Unix socket at
//! `$XDG_RUNTIME_DIR/phosphor-film.sock`, or from the terminal with
//! `phosphor-film --cmd '<json>'`. So whatever a person can do with the
//! mouse, Phosphor can ask for in words once a model turns those words into
//! one of these lines. docs/COMMANDS.md is the reference; `list_commands`
//! returns it machine-readably for a model's prompt.
//!
//! Privacy and safety: the socket is OFF until you switch it on in
//! Preferences, it is created with owner-only permissions (0600) and it
//! only ever listens locally. Nothing is sent anywhere.

use crate::edit::Scope;
use crate::export::Preset;
use crate::project::TrackRef;
use crate::titles::{Animation, TitleKind};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    Ping,
    ListCommands,
    Status,
    Play,
    Pause,
    Seek {
        t: f64,
    },
    AddMedia {
        path: String,
        #[serde(default)]
        track: Option<TrackRef>,
        #[serde(default)]
        at: Option<f64>,
    },
    Cut {
        a: f64,
        b: f64,
        #[serde(default = "all")]
        scope: Scope,
    },
    Copy {
        a: f64,
        b: f64,
        #[serde(default = "all")]
        scope: Scope,
    },
    Delete {
        a: f64,
        b: f64,
        #[serde(default = "all")]
        scope: Scope,
    },
    Paste {
        at: f64,
    },
    Split {
        t: f64,
    },
    SetDuration {
        id: u64,
        seconds: f64,
    },
    Grade {
        id: u64,
        #[serde(default)]
        temperature: Option<f32>,
        #[serde(default)]
        tint: Option<f32>,
        #[serde(default)]
        brightness: Option<f32>,
        #[serde(default)]
        shadows: Option<f32>,
        #[serde(default)]
        highlights: Option<f32>,
    },
    Lut {
        id: u64,
        /// Path to .cube/.lut, or null to remove.
        path: Option<String>,
        #[serde(default)]
        strength: Option<f32>,
    },
    Desqueeze {
        id: u64,
        factor: f64,
        #[serde(default)]
        lens_coverage: Option<crate::desqueeze::Coverage>,
        #[serde(default)]
        footage_area: Option<crate::desqueeze::Coverage>,
        #[serde(default)]
        crop_to_aspect: Option<f64>,
    },
    DesqueezeAll {
        factor: f64,
        #[serde(default)]
        lens_coverage: Option<crate::desqueeze::Coverage>,
        #[serde(default)]
        footage_area: Option<crate::desqueeze::Coverage>,
    },
    SyncAudio {
        reference: u64,
        other: u64,
    },
    #[serde(rename = "title.add")]
    TitleAdd {
        text: String,
        #[serde(default)]
        kind: Option<TitleKind>,
        #[serde(default)]
        font: Option<String>,
        #[serde(default)]
        at: Option<f64>,
        #[serde(default)]
        seconds: Option<f64>,
        #[serde(default)]
        animation: Option<Animation>,
    },
    #[serde(rename = "title.edit")]
    TitleEdit {
        id: u64,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        font: Option<String>,
        #[serde(default)]
        size: Option<f64>,
    },
    #[serde(rename = "title.animate")]
    TitleAnimate {
        id: u64,
        animation: Animation,
    },
    Export {
        path: String,
        preset: Preset,
        /// Anamorphic: store squeezed pixels with an aspect flag.
        #[serde(default)]
        keep_pixels: bool,
    },
    Save {
        path: String,
    },
    Open {
        path: String,
    },
    Undo,
}

fn all() -> Scope {
    Scope::All
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Reply {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "serde_json::Value::is_null", default)]
    pub data: serde_json::Value,
}

impl Reply {
    pub fn ok(data: serde_json::Value) -> Reply {
        Reply {
            ok: true,
            error: None,
            data,
        }
    }
    pub fn err(e: impl Into<String>) -> Reply {
        Reply {
            ok: false,
            error: Some(e.into()),
            data: serde_json::Value::Null,
        }
    }
}

pub fn parse(line: &str) -> Result<Command, String> {
    serde_json::from_str(line.trim()).map_err(|e| format!("not a Phosphor Film command: {e}"))
}

/// Short machine-readable list for a model's prompt. Kept next to the enum
/// so it can't drift far; a test checks every example parses.
pub fn catalogue() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("ping", "Check Film is listening.", r#"{"cmd":"ping"}"#),
        ("list_commands", "This list.", r#"{"cmd":"list_commands"}"#),
        ("status", "Clips, length, playhead.", r#"{"cmd":"status"}"#),
        ("play", "Start playback.", r#"{"cmd":"play"}"#),
        ("pause", "Stop playback.", r#"{"cmd":"pause"}"#),
        (
            "seek",
            "Move the playhead (seconds).",
            r#"{"cmd":"seek","t":12.5}"#,
        ),
        (
            "add_media",
            "Add a video, audio or image file. Track and time are optional.",
            r#"{"cmd":"add_media","path":"/home/me/Videos/P1000123.MOV","track":"Video","at":0}"#,
        ),
        (
            "cut",
            "Cut a time range to the clipboard (all tracks unless scope says one).",
            r#"{"cmd":"cut","a":10,"b":14}"#,
        ),
        (
            "copy",
            "Copy a time range.",
            r#"{"cmd":"copy","a":10,"b":14,"scope":{"scope":"one","track":{"Audio":0}}}"#,
        ),
        (
            "delete",
            "Delete a time range and close the gap.",
            r#"{"cmd":"delete","a":3,"b":4.5}"#,
        ),
        (
            "paste",
            "Paste the clipboard at a time.",
            r#"{"cmd":"paste","at":30}"#,
        ),
        (
            "split",
            "Split clips at a time.",
            r#"{"cmd":"split","t":8}"#,
        ),
        (
            "set_duration",
            "Make a clip (e.g. a picture) longer or shorter.",
            r#"{"cmd":"set_duration","id":4,"seconds":6}"#,
        ),
        (
            "grade",
            "White balance, brightness (stops), shadows, highlights.",
            r#"{"cmd":"grade","id":2,"temperature":15,"brightness":0.3,"shadows":20}"#,
        ),
        (
            "lut",
            "Apply a .cube/.lut to a clip (null path removes it).",
            r#"{"cmd":"lut","id":2,"path":"/home/me/LUTs/VLog_to_V709.cube","strength":1.0}"#,
        ),
        (
            "desqueeze_all",
            "Same anamorphic desqueeze on every video clip, and make it the project lens.",
            r#"{"cmd":"desqueeze_all","factor":1.33,"lens_coverage":"FullFrame","footage_area":"FullFrame"}"#,
        ),
        (
            "desqueeze",
            "Anamorphic desqueeze for a clip.",
            r#"{"cmd":"desqueeze","id":2,"factor":1.33,"lens_coverage":"Super35","footage_area":"Super35","crop_to_aspect":2.39}"#,
        ),
        (
            "sync_audio",
            "Line up an audio clip with a camera clip by their sound.",
            r#"{"cmd":"sync_audio","reference":2,"other":5}"#,
        ),
        (
            "title.add",
            "Add a title card or credits.",
            r#"{"cmd":"title.add","text":"Phosphor Film","font":"Inter","seconds":5,"animation":"rise"}"#,
        ),
        (
            "title.edit",
            "Change a title's text, font or size.",
            r#"{"cmd":"title.edit","id":7,"text":"New words","font":"DejaVu Serif","size":0.1}"#,
        ),
        (
            "title.animate",
            "Animate a title: none, fade, rise, drift, drop.",
            r#"{"cmd":"title.animate","id":7,"animation":"fade"}"#,
        ),
        (
            "export",
            "Export with a preset.",
            r#"{"cmd":"export","path":"/home/me/Videos/film.mkv","preset":{"preset":"jellyfin","hevc":true},"keep_pixels":false}"#,
        ),
        (
            "save",
            "Save the project.",
            r#"{"cmd":"save","path":"/home/me/Videos/film.pfilm"}"#,
        ),
        (
            "open",
            "Open a project.",
            r#"{"cmd":"open","path":"/home/me/Videos/film.pfilm"}"#,
        ),
        ("undo", "Undo the last change.", r#"{"cmd":"undo"}"#),
    ]
}

pub fn socket_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("phosphor-film.sock")
}

/// A request handed to the GUI thread, with a way to answer it.
pub struct Request {
    pub command: Command,
    pub reply: mpsc::Sender<Reply>,
}

/// Start listening. Requests arrive on the returned receiver; the GUI polls
/// it on its main loop. Dropping the returned guard removes the socket.
pub struct Server {
    path: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn serve() -> std::io::Result<(Server, mpsc::Receiver<Request>)> {
    let path = socket_path();
    if path.exists() {
        // A live instance answers; a stale file is replaced.
        if UnixStream::connect(&path).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "another Phosphor Film is already listening",
            ));
        }
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let (tx, rx) = mpsc::channel::<Request>();
    std::thread::Builder::new()
        .name("film-commands".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx = tx.clone();
                std::thread::spawn(move || handle(stream, tx));
            }
        })?;
    Ok((Server { path }, rx))
}

fn handle(stream: UnixStream, tx: mpsc::Sender<Request>) {
    let mut out = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match parse(&line) {
            Ok(command) => {
                let (rtx, rrx) = mpsc::channel();
                if tx
                    .send(Request {
                        command,
                        reply: rtx,
                    })
                    .is_err()
                {
                    Reply::err("Film is closing")
                } else {
                    rrx.recv_timeout(std::time::Duration::from_secs(600))
                        .unwrap_or_else(|_| Reply::err("Film didn't answer in time"))
                }
            }
            Err(e) => Reply::err(e),
        };
        let mut s = serde_json::to_string(&reply).unwrap_or_else(|_| "{\"ok\":false}".into());
        s.push('\n');
        if out.write_all(s.as_bytes()).is_err() {
            break;
        }
    }
}

/// Send one command to a running Film (used by `--cmd`).
pub fn send(json: &str) -> Result<Reply, String> {
    parse(json)?;
    let mut s = UnixStream::connect(socket_path()).map_err(|_| {
        "Phosphor Film isn't listening. Open Film and switch on \
         Preferences > Let Phosphor control Film."
            .to_string()
    })?;
    s.write_all(json.trim().as_bytes())
        .map_err(|e| e.to_string())?;
    s.write_all(b"\n").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalogue_example_parses() {
        for (name, _, ex) in catalogue() {
            let c = parse(ex).unwrap_or_else(|e| panic!("{name}: {e}"));
            let back = serde_json::to_value(&c).unwrap();
            assert_eq!(back["cmd"], name, "{name}");
        }
    }

    #[test]
    fn scope_defaults_to_all() {
        assert_eq!(
            parse(r#"{"cmd":"delete","a":1,"b":2}"#).unwrap(),
            Command::Delete {
                a: 1.0,
                b: 2.0,
                scope: Scope::All
            }
        );
    }

    #[test]
    fn bad_json_is_a_friendly_error() {
        assert!(parse("make it pretty")
            .unwrap_err()
            .contains("not a Phosphor Film command"));
    }

    #[test]
    fn socket_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_RUNTIME_DIR", dir.path());
        let (_server, rx) = serve().unwrap();
        let mode = std::fs::metadata(socket_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        std::thread::spawn(move || {
            let req = rx.recv().unwrap();
            assert_eq!(req.command, Command::Ping);
            req.reply
                .send(Reply::ok(serde_json::json!("pong")))
                .unwrap();
        });
        let r = send(r#"{"cmd":"ping"}"#).unwrap();
        assert!(r.ok);
        assert_eq!(r.data, serde_json::json!("pong"));
    }
}
