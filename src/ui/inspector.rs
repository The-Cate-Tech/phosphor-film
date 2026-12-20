// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The right-hand panel: settings for the selected clip.
//!
//!   Video / picture   Look (LUT, white balance, brightness, shadows,
//!                     highlights) and Anamorphic (desqueeze)
//!   Sound             Volume, mute, sync to camera sound
//!   Title / credits   Words, font, size, colours, animation
//!
//! Rebuilt whenever the selection changes; sliders edit live.

use super::App;
use crate::desqueeze::{self, Coverage, Direction};
use crate::grade::GradeParams;
use crate::project::{ClipKind, TrackRef};
use crate::titles::{Animation, HAlign, TitleKind, TitleSpec, VAlign};
use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

fn heading(text: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("title-4");
    l.set_xalign(0.0);
    l.set_margin_top(6);
    l
}

fn note(text: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("dim-label");
    l.set_wrap(true);
    l.set_xalign(0.0);
    l
}

/// A labelled slider. `f` gets the new value.
fn slider(
    label: &str,
    lo: f64,
    hi: f64,
    step: f64,
    value: f64,
    f: impl Fn(f64) + 'static,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let l = gtk::Label::new(Some(label));
    l.set_xalign(0.0);
    let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, lo, hi, step);
    s.set_value(value);
    s.set_draw_value(true);
    s.set_value_pos(gtk::PositionType::Right);
    s.set_hexpand(true);
    if lo < 0.0 && hi > 0.0 {
        s.add_mark(0.0, gtk::PositionType::Bottom, None);
    }
    s.connect_value_changed(move |s| f(s.value()));
    row.append(&l);
    row.append(&s);
    row
}

fn dropdown(items: &[&str], selected: usize, f: impl Fn(usize) + 'static) -> gtk::DropDown {
    let d = gtk::DropDown::from_strings(items);
    d.set_selected(selected as u32);
    d.connect_selected_notify(move |d| f(d.selected() as usize));
    d
}

pub fn labelled(label: &str, w: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let l = gtk::Label::new(Some(label));
    l.set_xalign(0.0);
    l.set_hexpand(true);
    b.append(&l);
    b.append(w);
    b
}

pub fn rebuild(app: &Rc<App>) {
    let Some(w) = app.w.get() else { return };
    let panel = w.inspector.clone();
    clear(&panel);
    let sel = app.state.borrow().selected_clip;
    let found = sel.and_then(|id| {
        app.state
            .borrow()
            .project
            .find(id)
            .map(|(t, c)| (t, c.clone()))
    });
    let Some((track, clip)) = found else {
        panel.append(&heading("Nothing selected"));
        panel.append(&note(
            "Click a clip on the timeline to change how it looks or sounds.\n\n\
             Drag across the timeline to pick a range to cut, copy or delete.\n\n\
             Right-click empty space to add a picture, a title card or credits.",
        ));
        return;
    };
    let id = clip.id;
    panel.append(&heading(&clip.name()));
    let mut info = format!(
        "{} · starts {:.2} s · {:.2} s long",
        track.label(),
        clip.start,
        clip.duration
    );
    if let ClipKind::Media { src_w, src_h, .. } | ClipKind::Image { src_w, src_h, .. } = &clip.kind
    {
        if *src_w > 0 {
            info.push_str(&format!(" · {src_w}×{src_h}"));
        }
    }
    panel.append(&note(&info));

    match &clip.kind {
        ClipKind::Title(spec) => title_section(app, &panel, id, spec, clip.duration),
        ClipKind::Media {
            has_video: true,
            src_w,
            src_h,
            ..
        } if track == TrackRef::Video => {
            look_section(app, &panel, id, &clip.grade);
            anamorphic_section(app, &panel, id, &clip.desqueeze, *src_w, *src_h);
            sound_section(app, &panel, id, clip.volume, clip.muted, false);
        }
        ClipKind::Image { src_w, src_h, .. } => {
            let b = slider(
                "How long it shows (seconds)",
                0.5,
                60.0,
                0.5,
                clip.duration,
                {
                    let a = app.clone();
                    move |v| {
                        let a2 = a.clone();
                        a.edit_live(&format!("dur{id}"), true, move |p| {
                            let _ = crate::edit::set_duration(p, id, v);
                        });
                        let _ = a2;
                    }
                },
            );
            panel.append(&b);
            panel.append(&note(
                "Tip: you can also drag the green handle on the picture's right edge.",
            ));
            look_section(app, &panel, id, &clip.grade);
            anamorphic_section(app, &panel, id, &clip.desqueeze, *src_w, *src_h);
        }
        ClipKind::Media { .. } => sound_section(
            app,
            &panel,
            id,
            clip.volume,
            clip.muted,
            track != TrackRef::Video,
        ),
    }
}

fn look_section(app: &Rc<App>, panel: &gtk::Box, id: u64, g: &GradeParams) {
    panel.append(&heading("Look"));
    // LUT row.
    let lut_name = g
        .lut
        .as_ref()
        .and_then(|p| {
            std::path::Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "No LUT".into());
    let lut_btn = gtk::Button::with_label(&lut_name);
    lut_btn.set_tooltip_text(Some(
        "Choose a .cube or .lut file, e.g. Panasonic's V-Log to V-709",
    ));
    let a = app.clone();
    lut_btn.connect_clicked(move |_| super::dialogs::pick_lut(&a, id));
    let clear_b = gtk::Button::from_icon_name("edit-clear-symbolic");
    clear_b.set_tooltip_text(Some("Remove the LUT"));
    clear_b.set_sensitive(g.lut.is_some());
    let a = app.clone();
    clear_b.connect_clicked(move |_| {
        a.edit(|p| {
            if let Some((_, c)) = p.find_mut(id) {
                c.grade.lut = None;
            }
        });
    });
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    lut_btn.set_hexpand(true);
    row.append(&lut_btn);
    row.append(&clear_b);
    panel.append(&labelled("LUT", &row));
    let grade_slider =
        |label: &str, lo: f64, hi: f64, step: f64, v: f64, set: fn(&mut GradeParams, f32)| {
            let a = app.clone();
            let key = format!("grade{id}{label}");
            slider(label, lo, hi, step, v, move |v| {
                a.edit_live(&key, true, move |p| {
                    if let Some((_, c)) = p.find_mut(id) {
                        set(&mut c.grade, v as f32);
                        c.grade = c.grade.clone().clamped();
                    }
                });
            })
        };
    if g.lut.is_some() {
        panel.append(&grade_slider(
            "LUT strength",
            0.0,
            1.0,
            0.05,
            g.lut_strength as f64,
            |g, v| g.lut_strength = v,
        ));
    }
    panel.append(&grade_slider(
        "Temperature (cool ← → warm)",
        -100.0,
        100.0,
        1.0,
        g.temperature as f64,
        |g, v| g.temperature = v,
    ));
    panel.append(&grade_slider(
        "Tint (green ← → magenta)",
        -100.0,
        100.0,
        1.0,
        g.tint as f64,
        |g, v| g.tint = v,
    ));
    panel.append(&grade_slider(
        "Brightness (stops)",
        -3.0,
        3.0,
        0.05,
        g.brightness as f64,
        |g, v| g.brightness = v,
    ));
    panel.append(&grade_slider(
        "Shadows",
        -100.0,
        100.0,
        1.0,
        g.shadows as f64,
        |g, v| g.shadows = v,
    ));
    panel.append(&grade_slider(
        "Highlights",
        -100.0,
        100.0,
        1.0,
        g.highlights as f64,
        |g, v| g.highlights = v,
    ));
    let btns = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let reset = gtk::Button::with_label("Reset look");
    let a = app.clone();
    reset.connect_clicked(move |_| {
        a.edit(|p| {
            if let Some((_, c)) = p.find_mut(id) {
                c.grade = GradeParams::default();
            }
        });
    });
    let all = gtk::Button::with_label("Use on every clip");
    all.set_tooltip_text(Some(
        "Copy this look (LUT included) to every video clip and picture",
    ));
    let a = app.clone();
    all.connect_clicked(move |_| {
        a.edit(|p| {
            let g = p.find(id).map(|(_, c)| c.grade.clone());
            if let Some(g) = g {
                for c in p.video.clips.iter_mut() {
                    if !c.is_title() {
                        c.grade = g.clone();
                    }
                }
            }
        });
    });
    btns.append(&reset);
    btns.append(&all);
    panel.append(&btns);
}

fn anamorphic_section(
    app: &Rc<App>,
    panel: &gtk::Box,
    id: u64,
    d: &desqueeze::Desqueeze,
    src_w: u32,
    src_h: u32,
) {
    panel.append(&heading("Anamorphic"));
    let set = {
        let a = app.clone();
        move |f: Box<dyn Fn(&mut desqueeze::Desqueeze)>| {
            a.edit(move |p| {
                if let Some((_, c)) = p.find_mut(id) {
                    f(&mut c.desqueeze);
                }
            });
        }
    };
    let set = Rc::new(set);
    let cov = |c: Coverage| if c == Coverage::FullFrame { 0 } else { 1 };
    let cov_items = ["Full frame", "Super 35 / APS-C"];
    let s2 = set.clone();
    panel.append(&labelled(
        "Shot in",
        &dropdown(&cov_items, cov(d.footage_area), move |i| {
            s2(Box::new(move |d| {
                d.footage_area = if i == 0 {
                    Coverage::FullFrame
                } else {
                    Coverage::Super35
                }
            }))
        }),
    ));
    let s2 = set.clone();
    panel.append(&labelled(
        "Lens covers",
        &dropdown(&cov_items, cov(d.lens_coverage), move |i| {
            s2(Box::new(move |d| {
                d.lens_coverage = if i == 0 {
                    Coverage::FullFrame
                } else {
                    Coverage::Super35
                }
            }))
        }),
    ));
    // Squeeze factor: Off, the presets for this lens coverage, then custom.
    let presets = desqueeze::preset_factors(d.lens_coverage);
    let mut items: Vec<String> = vec!["Off (spherical lens)".into()];
    items.extend(presets.iter().map(|f| format!("{f:.2}x")));
    let lenses = app.state.borrow().settings.lenses.clone();
    items.extend(
        lenses
            .iter()
            .map(|l| format!("My lens: {} ({:.2}x)", l.name, l.factor)),
    );
    let sel = if d.factor <= 1.0 {
        0
    } else if let Some(n) = d
        .lens_name
        .as_ref()
        .and_then(|n| lenses.iter().position(|l| &l.name == n))
    {
        1 + presets.len() + n
    } else {
        presets
            .iter()
            .position(|f| (f - d.factor).abs() < 0.001)
            .map(|i| i + 1)
            .unwrap_or(0)
    };
    let refs: Vec<&str> = items.iter().map(|s| s.as_str()).collect();
    let s2 = set.clone();
    let presets_v = presets.to_vec();
    let lenses2 = lenses.clone();
    panel.append(&labelled(
        "Squeeze",
        &dropdown(&refs, sel, move |i| {
            let presets_v = presets_v.clone();
            let lenses2 = lenses2.clone();
            s2(Box::new(move |d| {
                if i == 0 {
                    d.factor = 1.0;
                    d.lens_name = None;
                } else if i <= presets_v.len() {
                    d.factor = presets_v[i - 1];
                    d.lens_name = None;
                } else if let Some(l) = lenses2.get(i - 1 - presets_v.len()) {
                    let area = d.footage_area;
                    *d = l.to_desqueeze(area);
                }
            }))
        }),
    ));
    // Any factor, for odd lenses.
    let spin = gtk::SpinButton::with_range(1.0, desqueeze::MAX_FACTOR, 0.01);
    spin.set_digits(2);
    spin.set_value(d.factor.max(1.0));
    let s2 = set.clone();
    spin.connect_value_changed(move |s| {
        let v = s.value();
        s2(Box::new(move |d| {
            d.factor = if v < desqueeze::MIN_FACTOR { 1.0 } else { v };
            d.lens_name = None;
        }))
    });
    panel.append(&labelled("Exact factor (any lens)", &spin));
    let s2 = set.clone();
    panel.append(&labelled(
        "Make it",
        &dropdown(
            &["Wider (keep every line)", "Shorter (smaller files)"],
            if d.direction == Direction::StretchWidth {
                0
            } else {
                1
            },
            move |i| {
                s2(Box::new(move |d| {
                    d.direction = if i == 0 {
                        Direction::StretchWidth
                    } else {
                        Direction::SquashHeight
                    }
                }))
            },
        ),
    ));
    let mut crop_items: Vec<&str> = vec!["Keep the whole picture"];
    crop_items.extend(desqueeze::DELIVERY_ASPECTS.iter().map(|(n, _)| *n));
    let crop_sel = d
        .crop_to_aspect
        .and_then(|a| {
            desqueeze::DELIVERY_ASPECTS
                .iter()
                .position(|(_, x)| (x - a).abs() < 0.001)
        })
        .map(|i| i + 1)
        .unwrap_or(0);
    let s2 = set.clone();
    panel.append(&labelled(
        "Crop to",
        &dropdown(&crop_items, crop_sel, move |i| {
            s2(Box::new(move |d| {
                d.crop_to_aspect = if i == 0 {
                    None
                } else {
                    Some(desqueeze::DELIVERY_ASPECTS[i - 1].1)
                }
            }))
        }),
    ));
    let a = app.clone();
    panel.append(&slider(
        "Trim dark corners (%)",
        0.0,
        40.0,
        1.0,
        d.vignette_crop * 100.0,
        move |v| {
            a.edit_live(&format!("vig{id}"), true, move |p| {
                if let Some((_, c)) = p.find_mut(id) {
                    c.desqueeze.vignette_crop = v / 100.0;
                }
            });
        },
    ));
    for wmsg in d.warnings() {
        let l = note(&wmsg);
        l.add_css_class("warning");
        panel.append(&l);
    }
    // Workflow helpers (0.1.1).
    let same = {
        let s = app.state.borrow();
        s.project
            .video
            .clips
            .iter()
            .filter(|c| {
                c.id != id
                    && matches!(c.kind, ClipKind::Media { src_w: w2, src_h: h2, has_video: true, .. } if w2 == src_w && h2 == src_h)
            })
            .count()
    };
    if same > 0 && src_w > 0 {
        let b = gtk::Button::with_label(&format!(
            "Use on {same} other clip{} recorded at {src_w}×{src_h}",
            if same == 1 { "" } else { "s" }
        ));
        let a = app.clone();
        b.connect_clicked(move |_| {
            let n = a.edit(|p| crate::anamorphic::apply_to_matching(p, id));
            a.toast(&format!(
                "Lens applied to {n} clip{}",
                if n == 1 { "" } else { "s" }
            ));
        });
        panel.append(&b);
    }
    let is_project_lens = app.state.borrow().project.lens.as_ref() == Some(d);
    let pl = gtk::Button::with_label(if is_project_lens {
        "This is the project lens ✓"
    } else {
        "Use for every new clip (project lens)"
    });
    pl.set_sensitive(!is_project_lens && d.factor > 1.0);
    pl.set_tooltip_text(Some(
        "New video clips you add will arrive already desqueezed with this lens",
    ));
    let a = app.clone();
    let d3 = d.clone();
    pl.connect_clicked(move |_| {
        let d = d3.clone();
        a.edit(move |p| p.lens = Some(d));
        a.toast("Project lens set: new clips arrive desqueezed");
    });
    panel.append(&pl);
    if src_w > 0 && d.is_active() && app.state.borrow().project.canvas_auto {
        panel.append(&note(
            "The film's shape follows your first clip automatically.",
        ));
    }
    if src_w > 0 && d.is_active() {
        let g = d.geometry(src_w, src_h);
        panel.append(&note(&format!(
            "Result: {} × {} ({:.2}:1)",
            g.out_w,
            g.out_h,
            g.aspect()
        )));
        let use_b = gtk::Button::with_label("Make the whole film this shape");
        let a = app.clone();
        use_b.connect_clicked(move |_| {
            a.edit(|p| {
                let (w, h) = desqueeze::fit_within(g.out_w, g.out_h, 8192, 4320);
                p.canvas.width = w;
                p.canvas.height = h;
                p.canvas_auto = false;
            });
        });
        panel.append(&use_b);
    }
    let save_b = gtk::Button::with_label("Save as one of My lenses…");
    let a = app.clone();
    let d2 = d.clone();
    save_b.connect_clicked(move |_| super::dialogs::save_lens(&a, &d2));
    panel.append(&save_b);
}

fn sound_section(
    app: &Rc<App>,
    panel: &gtk::Box,
    id: u64,
    volume: f64,
    muted: bool,
    can_sync: bool,
) {
    panel.append(&heading("Sound"));
    let a = app.clone();
    panel.append(&slider("Volume", 0.0, 2.0, 0.05, volume, move |v| {
        a.edit_live(&format!("vol{id}"), true, move |p| {
            if let Some((_, c)) = p.find_mut(id) {
                c.volume = v;
            }
        });
    }));
    let mute = gtk::Switch::new();
    mute.set_active(muted);
    mute.set_valign(gtk::Align::Center);
    let a = app.clone();
    mute.connect_active_notify(move |s| {
        let m = s.is_active();
        a.edit(|p| {
            if let Some((_, c)) = p.find_mut(id) {
                c.muted = m;
            }
        });
    });
    panel.append(&labelled("Mute this clip", &mute));
    if can_sync {
        let b = gtk::Button::with_label("Sync to camera sound");
        b.add_css_class("suggested-action");
        b.set_tooltip_text(Some(
            "Finds the clap (or any sharp sound) in both recordings and lines them up",
        ));
        let a = app.clone();
        b.connect_clicked(move |_| a.sync_clip(id, true));
        panel.append(&b);
        panel.append(&note(
            "Works best with a clapperboard or a hand clap near the start of both recordings.",
        ));
    }
}

fn title_section(app: &Rc<App>, panel: &gtk::Box, id: u64, spec: &TitleSpec, duration: f64) {
    let update = {
        let a = app.clone();
        Rc::new(
            move |key: &str, rebuild: bool, f: Box<dyn Fn(&mut TitleSpec)>| {
                a.edit_live(&format!("title{id}{key}"), rebuild, move |p| {
                    if let Some((
                        _,
                        crate::project::Clip {
                            kind: ClipKind::Title(t),
                            ..
                        },
                    )) = p.find_mut(id)
                    {
                        f(t);
                    }
                });
            },
        )
    };
    panel.append(&heading(if spec.kind == TitleKind::Credits {
        "Credits"
    } else {
        "Title card"
    }));
    let buf = gtk::TextBuffer::new(None);
    buf.set_text(&spec.text);
    let tv = gtk::TextView::with_buffer(&buf);
    tv.set_wrap_mode(gtk::WrapMode::WordChar);
    tv.set_height_request(if spec.kind == TitleKind::Credits {
        160
    } else {
        70
    });
    tv.add_css_class("card");
    tv.set_left_margin(8);
    tv.set_top_margin(6);
    let u = update.clone();
    buf.connect_changed(move |b| {
        let t = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
        u("text", true, Box::new(move |s| s.text = t.clone()));
    });
    panel.append(&tv);

    let fd = gtk::FontDialog::new();
    fd.set_title("Choose a font");
    let fb = gtk::FontDialogButton::new(Some(fd));
    fb.set_level(gtk::FontLevel::Family);
    fb.set_font_desc(&gtk::pango::FontDescription::from_string(&spec.font_family));
    let u = update.clone();
    fb.connect_font_desc_notify(move |b| {
        if let Some(fam) = b.font_desc().and_then(|d| d.family()) {
            let fam = fam.to_string();
            u("font", true, Box::new(move |s| s.font_family = fam.clone()));
        }
    });
    panel.append(&labelled("Font (every installed font)", &fb));
    let u = update.clone();
    panel.append(&slider(
        "Size",
        2.0,
        30.0,
        0.5,
        spec.size * 100.0,
        move |v| {
            u("size", true, Box::new(move |s| s.size = v / 100.0));
        },
    ));
    let style = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let bold = gtk::ToggleButton::with_label("Bold");
    bold.set_active(spec.bold);
    let u = update.clone();
    bold.connect_toggled(move |b| {
        let v = b.is_active();
        u("bold", true, Box::new(move |s| s.bold = v));
    });
    let italic = gtk::ToggleButton::with_label("Italic");
    italic.set_active(spec.italic);
    let u = update.clone();
    italic.connect_toggled(move |b| {
        let v = b.is_active();
        u("italic", true, Box::new(move |s| s.italic = v));
    });
    style.append(&bold);
    style.append(&italic);
    panel.append(&style);

    let color_btn = |argb: u32, f: Box<dyn Fn(u32)>| {
        let b = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::new()));
        let c = gtk::gdk::RGBA::new(
            ((argb >> 16) & 0xff) as f32 / 255.0,
            ((argb >> 8) & 0xff) as f32 / 255.0,
            (argb & 0xff) as f32 / 255.0,
            ((argb >> 24) & 0xff) as f32 / 255.0,
        );
        b.set_rgba(&c);
        b.connect_rgba_notify(move |b| {
            let c = b.rgba();
            let v = ((c.alpha() * 255.0) as u32) << 24
                | ((c.red() * 255.0) as u32) << 16
                | ((c.green() * 255.0) as u32) << 8
                | (c.blue() * 255.0) as u32;
            f(v);
        });
        b
    };
    let u = update.clone();
    panel.append(&labelled(
        "Text colour",
        &color_btn(
            spec.color,
            Box::new(move |v| u("color", true, Box::new(move |s| s.color = v))),
        ),
    ));
    let u = update.clone();
    panel.append(&labelled(
        "Background",
        &color_btn(
            spec.background,
            Box::new(move |v| u("bg", true, Box::new(move |s| s.background = v))),
        ),
    ));
    let u = update.clone();
    panel.append(&labelled(
        "Across",
        &dropdown(
            &["Left", "Centre", "Right"],
            spec.halign as usize,
            move |i| {
                u(
                    "halign",
                    true,
                    Box::new(move |s| s.halign = [HAlign::Left, HAlign::Center, HAlign::Right][i]),
                )
            },
        ),
    ));
    if spec.kind == TitleKind::Card {
        let u = update.clone();
        panel.append(&labelled(
            "Up/down",
            &dropdown(
                &["Top", "Middle", "Bottom"],
                spec.valign as usize,
                move |i| {
                    u(
                        "valign",
                        true,
                        Box::new(move |s| {
                            s.valign = [VAlign::Top, VAlign::Center, VAlign::Bottom][i]
                        }),
                    )
                },
            ),
        ));
        let labels: Vec<&str> = Animation::ALL.iter().map(|a| a.label()).collect();
        let cur = Animation::ALL
            .iter()
            .position(|a| *a == spec.animation)
            .unwrap_or(0);
        let u = update.clone();
        panel.append(&labelled(
            "Animation",
            &dropdown(&labels, cur, move |i| {
                u(
                    "anim",
                    true,
                    Box::new(move |s| s.animation = Animation::ALL[i]),
                )
            }),
        ));
        panel.append(&note(
            "Phosphor can set this too: \"animate the title so it rises in\".",
        ));
    }
    let a = app.clone();
    panel.append(&slider(
        "How long (seconds)",
        1.0,
        120.0,
        0.5,
        duration,
        move |v| {
            a.edit_live(&format!("tdur{id}"), true, move |p| {
                let _ = crate::edit::set_duration(p, id, v);
            });
        },
    ));
    let _ = (gio::Cancellable::NONE, glib::Propagation::Stop);
}
