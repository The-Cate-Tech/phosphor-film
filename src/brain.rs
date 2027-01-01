// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The assistant: a GGUF chat model run by llama.cpp's llama-server.
//!
//! Loaded and ejected by hand. The server listens on 127.0.0.1 only, on a
//! random port, behind a random key, and dies with Film. The model never
//! touches the project: it answers with words and proposals, each checked
//! against the command list, and only the user's Apply runs one.

use crate::commands::{self, Command};
use crate::project::{ClipKind, Project};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Brain {
    child: Mutex<Child>,
    /// Ends the thread that started the engine (see `spawn_kept`).
    _keeper: std::sync::mpsc::Sender<()>,
    port: u16,
    key: String,
    pub model: PathBuf,
    /// Can it look at pictures (an mmproj file is loaded)?
    pub eyes: bool,
    log: Arc<Mutex<Vec<String>>>,
}

impl Drop for Brain {
    fn drop(&mut self) {
        let mut c = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = c.kill();
        let _ = c.wait();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub user: bool,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub say: String,
    pub proposals: Vec<Command>,
    /// Suggestions that weren't valid commands (told to the user, not run).
    pub dropped: usize,
}

/// The vision half that belongs to a model: "mmproj…gguf" beside it.
pub fn find_mmproj(model: &Path) -> Option<PathBuf> {
    let dir = model.parent()?;
    let stem = model.file_stem()?.to_string_lossy().to_lowercase();
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            n.contains("mmproj") && n.ends_with(".gguf")
        })
        .collect();
    found.sort();
    let family: String = stem.chars().take(6).collect();
    // Only sure when it shares the model's name, or nothing else is there.
    found
        .iter()
        .find(|p| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
                .contains(&family)
        })
        .cloned()
        .or_else(|| {
            let ggufs = std::fs::read_dir(dir)
                .ok()?
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "gguf"))
                .count();
            (found.len() == 1 && ggufs == 2).then(|| found[0].clone())
        })
}

pub fn check_model(p: &Path) -> Result<(), String> {
    let mut m = [0u8; 4];
    std::fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut m))
        .map_err(|e| format!("can't read that file: {e}"))?;
    if &m != b"GGUF" {
        return Err("that isn't a GGUF model".into());
    }
    if p.file_name()
        .is_some_and(|n| n.to_string_lossy().to_lowercase().contains("mmproj"))
    {
        return Err("that's the vision half of a model: pick the model itself, Film finds this file on its own".into());
    }
    Ok(())
}

/// Start the engine from a thread that lives as long as the returned handle.
///
/// PR_SET_PDEATHSIG kills a child when the *thread* that made it ends, not
/// the program. Worker pools retire idle threads, so a model started from
/// one died half a minute into the chat.
fn spawn_kept(
    mut c: std::process::Command,
) -> std::io::Result<(Child, std::sync::mpsc::Sender<()>)> {
    unsafe {
        use std::os::unix::process::CommandExt;
        c.pre_exec(|| {
            // If Film dies, the model doesn't stay behind in the GPU.
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let (keep, kept) = std::sync::mpsc::channel::<()>();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("film-model".into())
        .spawn(move || {
            let _ = tx.send(c.spawn());
            let _ = kept.recv(); // until the Brain is dropped
        })?;
    let child = rx.recv().map_err(std::io::Error::other)??;
    Ok((child, keep))
}

fn random_key() -> String {
    let mut b = [0u8; 24];
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_err()
    {
        // No key is worse than a slow failure: refuse to guess.
        return String::new();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Brain {
    /// Start the engine and wait until the model is in memory. Slow: run it
    /// off the GUI thread.
    pub fn load(exe: &Path, model: &Path) -> Result<Brain, String> {
        check_model(model)?;
        let key = random_key();
        if key.is_empty() {
            return Err("this system gave no random numbers for the engine's key".into());
        }
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|e| e.to_string())?
            .port();
        let mmproj = find_mmproj(model);
        let mut c = std::process::Command::new(exe);
        c.arg("-m").arg(model);
        if let Some(m) = &mmproj {
            c.arg("--mmproj").arg(m);
        }
        c.args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["-c", "8192", "-np", "1"])
            // In the environment, not the arguments: those show in `ps`.
            .env("LLAMA_API_KEY", &key)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // The copy Phosphor installed keeps its libraries beside it.
        if let Some(d) = exe.canonicalize().ok().as_deref().and_then(Path::parent) {
            let mut v = d.as_os_str().to_os_string();
            if let Some(old) = std::env::var_os("LD_LIBRARY_PATH") {
                v.push(":");
                v.push(old);
            }
            c.env("LD_LIBRARY_PATH", v);
        }
        let (mut child, keeper) =
            spawn_kept(c).map_err(|e| format!("llama.cpp didn't start: {e}"))?;
        let log = Arc::new(Mutex::new(Vec::new()));
        if let Some(e) = child.stderr.take() {
            let log = log.clone();
            std::thread::spawn(move || {
                for l in BufReader::new(e).lines().map_while(Result::ok) {
                    let mut g = log.lock().unwrap();
                    g.push(l);
                    if g.len() > 60 {
                        g.remove(0);
                    }
                }
            });
        }
        let b = Brain {
            child: Mutex::new(child),
            _keeper: keeper,
            port,
            key,
            model: model.to_path_buf(),
            eyes: mmproj.is_some(),
            log,
        };
        let t = Instant::now();
        loop {
            if let Ok(Some(st)) = b.child.lock().unwrap().try_wait() {
                std::thread::sleep(Duration::from_millis(50));
                return Err(format!("the model didn't load ({st}): {}", b.last_error()));
            }
            if let Ok((200, _)) = b.http("GET", "/health", "", Duration::from_secs(2)) {
                return Ok(b);
            }
            if t.elapsed() > Duration::from_secs(300) {
                return Err("the model took more than five minutes to load".into());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.lock().unwrap().id()
    }

    fn last_error(&self) -> String {
        let g = self.log.lock().unwrap();
        g.iter()
            .rev()
            .find(|l| {
                let l = l.to_lowercase();
                l.contains("error") || l.contains("failed") || l.contains("unable")
            })
            .or(g.last())
            .cloned()
            .unwrap_or_else(|| "no reason given".into())
    }

    fn http(
        &self,
        method: &str,
        path: &str,
        body: &str,
        wait: Duration,
    ) -> Result<(u16, String), String> {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], self.port));
        let mut s =
            TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| e.to_string())?;
        s.set_read_timeout(Some(wait)).map_err(|e| e.to_string())?;
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.key,
            body.len()
        )
        .map_err(|e| e.to_string())?;
        read_response(BufReader::new(s))
    }

    fn stopped(&self) -> bool {
        !matches!(self.child.lock().unwrap().try_wait(), Ok(None))
    }

    /// Ask about the film. `picture` is a JPEG of the frame on screen.
    pub fn ask(
        &self,
        film: &Project,
        playhead: f64,
        chat: &[Turn],
        picture: Option<&[u8]>,
    ) -> Result<Answer, String> {
        let mut msgs = vec![json!({"role": "system", "content": system_prompt(film, playhead)})];
        // Short memory: small models lose the thread, and the window is 8k.
        let recent = &chat[chat.len().saturating_sub(8)..];
        for (i, t) in recent.iter().enumerate() {
            let last = i + 1 == recent.len();
            let content = match picture {
                Some(jpg) if last && t.user && self.eyes => json!([
                    {"type": "image_url",
                     "image_url": {"url": format!("data:image/jpeg;base64,{}", base64(jpg))}},
                    {"type": "text", "text": t.text}
                ]),
                _ => json!(t.text),
            };
            msgs.push(json!({"role": if t.user {"user"} else {"assistant"}, "content": content}));
        }
        let body = json!({
            "messages": msgs,
            "temperature": 0.3,
            "max_tokens": 900,
            "chat_template_kwargs": {"enable_thinking": false},
            "response_format": {"type": "json_schema", "json_schema": {"name": "answer", "schema": {
                "type": "object",
                "properties": {
                    "say": {"type": "string", "maxLength": 1500},
                    "do": {"type": "array", "maxItems": 8, "items": proposal_schema(film)}
                },
                "required": ["say", "do"]
            }}}
        });
        let (code, text) = self
            .http(
                "POST",
                "/v1/chat/completions",
                &body.to_string(),
                Duration::from_secs(600),
            )
            .map_err(|e| {
                if self.stopped() {
                    format!(
                        "the model stopped ({}). Eject it and load it again",
                        self.last_error()
                    )
                } else {
                    e
                }
            })?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|_| "the model's answer was garbled".to_string())?;
        if code != 200 {
            return Err(v["error"]["message"]
                .as_str()
                .unwrap_or("the model refused that")
                .to_string());
        }
        let content = v["choices"][0]["message"]["content"].as_str().unwrap_or("");
        Ok(read_answer(content, film))
    }
}

/// The shape a proposal must have: one of the real commands, with real clip
/// ids. llama.cpp can't generate anything else, so small models can't invent
/// commands (what they say is still checked in `read_answer`).
pub fn proposal_schema(film: &Project) -> Value {
    let all: Vec<u64> = Project::all_tracks()
        .into_iter()
        .flat_map(|t| film.track(t).clips.iter().map(|c| c.id))
        .collect();
    let some = |f: &dyn Fn(&ClipKind) -> bool| -> Vec<u64> {
        all.iter()
            .copied()
            .filter(|id| film.find(*id).is_some_and(|(_, c)| f(&c.kind)))
            .collect()
    };
    let titles = some(&|k| matches!(k, ClipKind::Title(_)));
    let media = some(&|k| matches!(k, ClipKind::Media { .. }));
    let scenes: Vec<u64> = film.video.clips.iter().map(|c| c.id).collect();
    let num = |lo: f64, hi: f64| json!({"type": "number", "minimum": lo, "maximum": hi});
    let end = film.duration().ceil().max(1.0);
    let time = num(0.0, end);
    let bit = json!({"type": "boolean"});
    let text = json!({"type": "string", "maxLength": 200});
    let fx = json!({"type": "object", "minProperties": 1, "additionalProperties": false, "properties": {
        "fade_in": num(0.0, 10.0), "fade_out": num(0.0, 10.0),
        "sound_fade_in": num(0.0, 10.0), "sound_fade_out": num(0.0, 10.0),
        "rotate": {"enum": [0, 90, 180, 270]}, "flip_h": bit, "flip_v": bit,
        "zoom": num(0.1, 4.0), "opacity": num(0.0, 1.0),
        "motion": {"enum": ["none", "slow_zoom_in", "slow_zoom_out", "pulse", "shake"]},
        "remove_voice": bit,
        "spatial": {"type": "object", "additionalProperties": false, "properties": {
            "blur": num(0.0, 100.0), "vhs": num(0.0, 100.0), "grain": num(0.0, 100.0),
            "vignette": num(0.0, 100.0), "flash": bit
        }}
    }});
    let anim = json!({"enum": ["none", "fade", "rise", "drift", "drop"]});
    let mut v = Vec::new();
    // (name, clips it can go on or None, needed fields, optional fields)
    let mut add = |cmd: &str, ids: Option<&Vec<u64>>, need: Value, may: Value| {
        let mut props = json!({"cmd": {"const": cmd}});
        let mut req = vec![json!("cmd")];
        if let Some(ids) = ids {
            if ids.is_empty() {
                return;
            }
            props["id"] = json!({"enum": ids});
            req.push(json!("id"));
        }
        for (k, x) in need.as_object().into_iter().flatten() {
            props[k] = x.clone();
            req.push(json!(k));
        }
        for (k, x) in may.as_object().into_iter().flatten() {
            props[k] = x.clone();
        }
        v.push(
            json!({"type": "object", "properties": props, "required": req,
                      "additionalProperties": false}),
        );
    };
    let none = json!({});
    add("delete", None, json!({"a": time, "b": time}), none.clone());
    add("split", None, json!({"t": time}), none.clone());
    add(
        "speed",
        None,
        json!({"a": time, "b": time, "speed": num(0.1, 8.0)}),
        none.clone(),
    );
    add(
        "speed",
        Some(&media),
        json!({"speed": num(0.1, 8.0)}),
        none.clone(),
    );
    add(
        "set_duration",
        Some(&all),
        json!({"seconds": num(0.2, 600.0)}),
        none.clone(),
    );
    let slide = num(-100.0, 100.0);
    add(
        "grade",
        Some(&all),
        none.clone(),
        json!({
            "temperature": slide, "tint": slide, "brightness": num(-3.0, 3.0), "shadows": slide,
            "highlights": slide, "contrast": slide, "saturation": slide,
            "style": {"enum": ["none", "black_white", "sepia", "vintage", "cinema", "cold"]},
            "camera": {"enum": ["normal", "v_log", "hlg", "s_log3"]}
        }),
    );
    let later: Vec<u64> = scenes.iter().skip(1).copied().collect();
    add(
        "transition",
        Some(&later),
        json!({
            "kind": {"enum": ["crossfade", "dip_black", "slide_left", "slide_up", "push", "zoom"]},
            "seconds": num(0.2, 5.0)
        }),
        none.clone(),
    );
    add("fx", Some(&all), json!({"set": fx}), none.clone());
    add(
        "volume",
        Some(&media),
        none.clone(),
        json!({"volume": num(0.0, 2.0), "muted": bit}),
    );
    add(
        "green_screen",
        Some(&media),
        json!({"on": bit}),
        none.clone(),
    );
    add(
        "move_scene",
        Some(&scenes),
        json!({"to": time}),
        none.clone(),
    );
    add("close_gaps", None, none.clone(), none.clone());
    add(
        "caption.add",
        None,
        json!({"start": time, "end": time, "text": text}),
        none.clone(),
    );
    add(
        "title.add",
        None,
        json!({"text": text, "over": bit}),
        json!({
            "at": time, "seconds": num(0.5, 60.0), "animation": anim
        }),
    );
    add(
        "title.edit",
        Some(&titles),
        json!({"text": text}),
        none.clone(),
    );
    add(
        "title.animate",
        Some(&titles),
        json!({"animation": anim}),
        none,
    );
    json!({ "anyOf": v })
}

/// Would it go through? Tried on a copy, so nothing impossible is offered.
fn works(c: &Command, film: &Project) -> bool {
    match c {
        // Has to read the footage: found out when it's applied.
        Command::GreenScreen { .. } => true,
        // Past the end there's nothing to split or take out.
        Command::Split { t } | Command::Delete { a: t, .. } if *t >= film.duration() => false,
        _ => matches!(commands::apply(&mut film.clone(), c, 0.0), Some(Ok(_))),
    }
}

/// Words and checked proposals out of whatever the model wrote.
pub fn read_answer(content: &str, film: &Project) -> Answer {
    let body = match (content.find('{'), content.rfind('}')) {
        (Some(a), Some(b)) if a < b => &content[a..=b],
        _ => "",
    };
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return Answer {
            say: content.trim().to_string(),
            ..Default::default()
        };
    };
    let mut ans = Answer {
        say: v["say"].as_str().unwrap_or("").trim().to_string(),
        ..Default::default()
    };
    for item in v["do"].as_array().into_iter().flatten() {
        let name = item["cmd"].as_str().unwrap_or("");
        let real_clip = match item.get("id") {
            Some(id) => id.as_u64().is_some_and(|id| film.find(id).is_some()),
            None => true,
        };
        match commands::parse(&item.to_string()) {
            Ok(c) if commands::proposable(name) && real_clip && works(&c, film) => {
                // Small models repeat themselves; half speed twice is quarter speed.
                if !ans.proposals.contains(&c) {
                    ans.proposals.push(c)
                }
            }
            _ => ans.dropped += 1,
        }
    }
    ans
}

fn system_prompt(p: &Project, playhead: f64) -> String {
    let mut s = String::from(
        "You help a beginner edit a film in Phosphor Film. Be short, plain and honest. \
         You can't see or hear the footage unless a picture is attached; say so rather than guess. \
         Answer as JSON: {\"say\": your words, \"do\": [edits]}. Put edits in \"do\" only when \
         the person asks for a change or for ideas; otherwise leave it empty. The person decides \
         whether each edit is applied, so never say you have done it.\n\nEdits you may use:\n",
    );
    for (n, d, e) in commands::catalogue() {
        if commands::proposable(n) {
            s.push_str(&format!("- {d} {e}\n"));
        }
    }
    s.push_str(&format!(
        "\nThe film is {:.1} seconds long, {}x{}. The playhead is at {playhead:.1}.\nClips:\n",
        p.duration(),
        p.canvas.width,
        p.canvas.height
    ));
    for t in Project::all_tracks() {
        for c in p.track(t).clips.iter().take(40) {
            let kind = match &c.kind {
                ClipKind::Title(_) => "title",
                ClipKind::Image { .. } => "picture",
                ClipKind::Media {
                    has_video: true, ..
                } => "video",
                _ => "sound",
            };
            s.push_str(&format!(
                "- id {} on {}: {kind} \"{}\", {:.1} to {:.1}\n",
                c.id,
                t.label(),
                c.name().replace(['"', '\n'], " "),
                c.start,
                c.end()
            ));
        }
    }
    let words: String = p
        .captions
        .iter()
        .map(|c| format!("[{:.1}] {} ", c.start, c.text))
        .collect();
    if !words.is_empty() {
        s.push_str("\nWhat is said (captions): ");
        s.extend(words.chars().take(5000));
    }
    s
}

fn read_response(mut r: impl BufRead) -> Result<(u16, String), String> {
    let mut line = String::new();
    r.read_line(&mut line).map_err(|e| e.to_string())?;
    let code: u16 = line
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or("the engine didn't answer")?;
    let (mut len, mut chunked) = (None, false);
    loop {
        line.clear();
        if r.read_line(&mut line).map_err(|e| e.to_string())? == 0 || line.trim().is_empty() {
            break;
        }
        let l = line.to_ascii_lowercase();
        if let Some(v) = l.strip_prefix("content-length:") {
            len = v.trim().parse::<usize>().ok();
        }
        chunked |= l.starts_with("transfer-encoding:") && l.contains("chunked");
    }
    const MOST: usize = 16 << 20;
    let mut body = Vec::new();
    if chunked {
        loop {
            line.clear();
            r.read_line(&mut line).map_err(|e| e.to_string())?;
            let n = usize::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16)
                .map_err(|_| "the engine's answer was garbled")?;
            if n == 0 {
                break;
            }
            if body.len() + n > MOST {
                return Err("the engine's answer was too long".into());
            }
            let at = body.len();
            body.resize(at + n, 0);
            r.read_exact(&mut body[at..]).map_err(|e| e.to_string())?;
            r.read_line(&mut line).map_err(|e| e.to_string())?;
        }
    } else if let Some(n) = len {
        body.resize(n.min(MOST), 0);
        r.read_exact(&mut body).map_err(|e| e.to_string())?;
    } else {
        r.take(MOST as u64)
            .read_to_end(&mut body)
            .map_err(|e| e.to_string())?;
    }
    Ok((code, String::from_utf8_lossy(&body).into_owned()))
}

fn base64(d: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Clip, TrackRef};

    fn film() -> Project {
        let mut p = Project::default();
        crate::edit::add_clip(
            &mut p,
            TrackRef::Video,
            Clip::new(ClipKind::Title(Default::default()), 0.0, 5.0),
            0.0,
        );
        p
    }

    #[test]
    fn base64_matches_the_standard() {
        for (a, b) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(a.as_bytes()), b);
        }
    }

    #[test]
    fn only_real_and_allowed_edits_are_proposed() {
        let p = film();
        let id = p.video.clips[0].id;
        let a = read_answer(
            &format!(
                r#"{{"say":"Try this","do":[
                {{"cmd":"title.animate","id":{id},"animation":"rise"}},
                {{"cmd":"title.animate","id":999,"animation":"rise"}},
                {{"cmd":"export","path":"/etc/x","preset":{{"preset":"web"}}}},
                {{"cmd":"save","path":"/home/me/x"}},
                {{"cmd":"make_it_pop"}},
                {{"cmd":"speed","id":{id}}}]}}"#
            ),
            &p,
        );
        assert_eq!(a.say, "Try this");
        assert_eq!(a.proposals.len(), 1);
        assert_eq!(a.dropped, 5);
        let twice = r#"{"say":"","do":[{"cmd":"close_gaps"},{"cmd":"close_gaps"}]}"#;
        assert_eq!(read_answer(twice, &p).proposals.len(), 1);
        let a = read_answer("Just words.", &p);
        assert_eq!((a.say.as_str(), a.proposals.len()), ("Just words.", 0));
    }

    #[test]
    fn the_schema_only_offers_real_commands_and_clips() {
        let p = film();
        let id = p.video.clips[0].id;
        let s = proposal_schema(&p);
        let list = s["anyOf"].as_array().unwrap();
        assert!(list.len() > 8);
        for v in list {
            let name = v["properties"]["cmd"]["const"].as_str().unwrap();
            assert!(commands::proposable(name), "{name}");
            if let Some(ids) = v["properties"]["id"]["enum"].as_array() {
                assert_eq!(ids, &[json!(id)], "{name}");
            }
        }
        // One title: no speed for a clip, no transition into a first scene.
        assert!(!s.to_string().contains("crossfade"));
    }

    #[test]
    fn the_engine_outlives_the_thread_that_asked_for_it() {
        let (mut child, keep) = std::thread::spawn(|| {
            let mut c = std::process::Command::new("sleep");
            c.arg("30");
            spawn_kept(c).unwrap()
        })
        .join()
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            matches!(child.try_wait(), Ok(None)),
            "it died with the thread"
        );
        drop(keep);
        std::thread::sleep(Duration::from_millis(500));
        assert!(matches!(child.try_wait(), Ok(Some(_))), "it stayed behind");
    }

    #[test]
    fn reads_plain_and_chunked_answers() {
        let r = |s: &str| read_response(BufReader::new(s.as_bytes())).unwrap();
        assert_eq!(
            r("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi"),
            (200, "hi".into())
        );
        assert_eq!(
            r("HTTP/1.1 503 X\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"),
            (503, "abcde".into())
        );
        assert!(read_response(BufReader::new(&b"nonsense"[..])).is_err());
    }

    #[test]
    fn vision_half_is_only_used_when_it_belongs() {
        let d = tempfile::tempdir().unwrap();
        let f = |n: &str| {
            let p = d.path().join(n);
            std::fs::write(&p, b"GGUFxxxx").unwrap();
            p
        };
        let m = f("gemma-3-4b.gguf");
        let v = f("mmproj-gemma-3.gguf");
        assert_eq!(find_mmproj(&m), Some(v.clone()));
        let other = f("Mistral-7b.gguf");
        assert_eq!(find_mmproj(&other), None);
        assert!(check_model(&v).is_err());
        assert!(check_model(&m).is_ok());
    }
}
