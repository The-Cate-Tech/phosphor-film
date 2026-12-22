// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Film's own symbolic icons. Icon themes keep dropping names, and some
//! systems have no SVG loader, so a toolbar could open full of "missing
//! image". These are drawn for Film (data/icons/symbolic/*.svg), rendered
//! by scripts/render-icons.py and built in. GTK recolours them.

macro_rules! icon {
    ($n:literal) => {
        (
            $n,
            include_bytes!(concat!("../data/icons/symbolic/", $n, "-16.png")) as &[u8],
            include_bytes!(concat!("../data/icons/symbolic/", $n, "-32.png")) as &[u8],
        )
    };
}

const ICONS: &[(&str, &[u8], &[u8])] = &[
    icon!("open"),
    icon!("save"),
    icon!("codecs"),
    icon!("text"),
    icon!("captions"),
    icon!("effects"),
    icon!("transitions"),
    icon!("sounds"),
    icon!("shape"),
    icon!("assistant"),
    icon!("play"),
    icon!("pause"),
    icon!("record"),
    icon!("cut"),
    icon!("copy"),
    icon!("paste"),
    icon!("delete"),
    icon!("split"),
    icon!("undo"),
    icon!("redo"),
    icon!("zoom-in"),
    icon!("zoom-out"),
    icon!("menu"),
    icon!("clear"),
    icon!("ok"),
    icon!("warning"),
    icon!("remove"),
];

/// Put the icons where GTK can find them. Call once the display is open.
pub fn install() {
    let base = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("phosphor-film/icons");
    for (name, small, large) in ICONS {
        for (dir, png) in [("16x16", small), ("16x16@2", large)] {
            let d = base.join("hicolor").join(dir).join("actions");
            // The .symbolic.png ending tells GTK to recolour it.
            let f = d.join(format!("pf-{name}-symbolic.symbolic.png"));
            if std::fs::read(&f).map(|t| t != *png).unwrap_or(true) {
                let _ = std::fs::create_dir_all(&d);
                let _ = std::fs::write(f, png);
            }
        }
    }
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::IconTheme::for_display(&display).add_search_path(&base);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_icon_used_in_the_window_is_drawn_here() {
        let mut n = 0;
        for src in [
            include_str!("ui/mod.rs"),
            include_str!("ui/tools.rs"),
            include_str!("ui/inspector.rs"),
            include_str!("ui/dialogs.rs"),
            include_str!("ui/capture_window.rs"),
        ] {
            for part in src.split('"').filter(|p| p.ends_with("-symbolic")) {
                let name = part
                    .strip_prefix("pf-")
                    .unwrap_or_else(|| panic!("{part} depends on the icon theme"))
                    .trim_end_matches("-symbolic");
                assert!(
                    super::ICONS.iter().any(|i| i.0 == name),
                    "{part} isn't drawn"
                );
                n += 1;
            }
        }
        assert!(n > 20);
    }
}
