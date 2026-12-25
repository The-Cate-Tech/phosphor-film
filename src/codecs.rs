// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Codec check, legal notices, and GPU decoder preference.
//!
//! Phosphor Film ships NO patented or proprietary codecs. It finds the
//! GStreamer elements already on the system and, for anything missing, shows
//! the user the command for their distribution, behind a plain-language
//! notice they have to open on purpose. Film never runs those commands or
//! downloads codecs itself. docs/CODECS.md has the full legal reasoning.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Licence {
    /// Free software, no known patent issue.
    Free,
    /// Free software implementing a patented format (H.264, HEVC, AAC).
    PatentedFormat,
    /// Free software reading a proprietary format by reverse engineering (ProRes).
    ReverseEngineered,
    /// Needs a proprietary driver or SDK (NVIDIA NVDEC/NVENC).
    ProprietaryDriver,
}

impl Licence {
    pub fn notice(self) -> &'static str {
        match self {
            Licence::Free => "Free software. No patent or licence questions.",
            Licence::PatentedFormat => {
                "Free software for a patented format. Patent rules depend on where \
                 you live and what you use it for (personal vs commercial). Phosphor \
                 Film doesn't include it: your distribution or RPM Fusion supplies it, \
                 and installing it is your decision."
            }
            Licence::ReverseEngineered => {
                "Apple ProRes is Apple's format and trademark. This reads it through \
                 FFmpeg's independent decoder, not Apple software, and is not \
                 endorsed by Apple. Phosphor Film doesn't include it."
            }
            Licence::ProprietaryDriver => {
                "Uses NVIDIA's proprietary driver for hardware decode/encode \
                 (NVDEC/NVENC). The driver is NVIDIA's; the GStreamer plugin that \
                 talks to it is free software. Off if you have no NVIDIA card."
            }
        }
    }
}

/// One capability Film wants, with the elements that can provide it.
#[derive(Clone, Debug, Serialize)]
pub struct Need {
    pub id: &'static str,
    pub title: &'static str,
    /// What it's for, in camera terms.
    pub why: &'static str,
    pub elements: &'static [&'static str],
    pub licence: Licence,
    /// Missing this stops core features (not just a faster path).
    pub essential: bool,
}

pub const NEEDS: &[Need] = &[
    Need {
        id: "core",
        title: "Editing core",
        why: "Timeline, MOV/MP4 reading, mixing, pictures (PNG/JPEG), WAV.",
        elements: &["nlecomposition", "qtdemux", "compositor", "audiomixer", "pngdec", "jpegdec", "wavparse"],
        licence: Licence::Free,
        essential: true,
    },
    Need {
        id: "h264",
        title: "H.264 decode (S5II 4:2:0 8-bit, 4:2:2 10-bit ALL-I / LongGOP)",
        why: "Most S5II/S5IIX video modes. The 4:2:2 10-bit modes need FFmpeg (avdec_h264); NVIDIA cards before RTX 50 can't decode 4:2:2 in hardware.",
        elements: &["avdec_h264"],
        licence: Licence::PatentedFormat,
        essential: true,
    },
    Need {
        id: "h265",
        title: "H.265/HEVC decode (S5II 6K, 5.9K, 4K 4:2:0 10-bit)",
        why: "The camera's HEVC modes.",
        elements: &["avdec_h265"],
        licence: Licence::PatentedFormat,
        essential: true,
    },
    Need {
        id: "prores",
        title: "Apple ProRes decode (S5IIX ProRes 422 / 422 HQ to SSD)",
        why: "S5IIX ProRes recordings.",
        elements: &["avdec_prores"],
        licence: Licence::ReverseEngineered,
        essential: false,
    },
    Need {
        id: "aac",
        title: "AAC audio decode (MP4 files)",
        why: "The camera's MP4 mode records AAC sound. MOV files use LPCM, which is always supported.",
        elements: &["avdec_aac", "fdkaacdec", "faad"],
        licence: Licence::PatentedFormat,
        essential: false,
    },
    Need {
        id: "parsers",
        title: "H.264/HEVC stream parsers",
        why: "Needed by every H.264/HEVC decoder.",
        elements: &["h264parse", "h265parse"],
        licence: Licence::Free,
        essential: true,
    },
    Need {
        id: "nvdec",
        title: "NVIDIA GPU decode (NVDEC)",
        why: "Plays HEVC 10-bit and 8-bit H.264 on the GPU so scrubbing is smooth.",
        elements: &["nvh265dec", "nvh264dec"],
        licence: Licence::ProprietaryDriver,
        essential: false,
    },
    Need {
        id: "nvenc",
        title: "NVIDIA GPU encode (NVENC)",
        why: "Fast exports for Blu-ray and Jellyfin.",
        elements: &["nvh264enc", "nvh265enc"],
        licence: Licence::ProprietaryDriver,
        essential: false,
    },
    Need {
        id: "vadec",
        title: "AMD and Intel graphics decode (VA-API)",
        why: "The same for AMD and Intel graphics. Rocky and RHEL 10 don't ship AMD's part.",
        elements: &["vah265dec", "vah264dec"],
        licence: Licence::PatentedFormat,
        essential: false,
    },
    Need {
        id: "vaenc",
        title: "AMD and Intel graphics encode (VA-API)",
        why: "Fast exports on AMD and Intel graphics. Without it the processor makes them.",
        elements: &["vah264enc", "vah265enc"],
        licence: Licence::PatentedFormat,
        essential: false,
    },
    Need {
        id: "swenc",
        title: "Software video encoders (x264 / x265)",
        why: "Exports without a graphics card encoder.",
        elements: &["x264enc", "x265enc"],
        licence: Licence::PatentedFormat,
        essential: false,
    },
    Need {
        id: "audioenc",
        title: "Audio encoders (AC-3 for Blu-ray, AAC/Opus for Jellyfin)",
        why: "Blu-ray players need AC-3 (its patents have expired); Opus is free.",
        elements: &["avenc_ac3", "avenc_aac", "opusenc"],
        licence: Licence::PatentedFormat,
        essential: false,
    },
    Need {
        id: "speed",
        title: "Speed changes with sound",
        why: "Slow motion and fast forward keep voices at their normal pitch.",
        elements: &["pitch"],
        licence: Licence::Free,
        essential: false,
    },
    Need {
        id: "soundfiles",
        title: "Sound-only exports (FLAC, MP3, Opus)",
        why: "WAV always works. MP3's patents have expired.",
        elements: &["flacenc", "lamemp3enc", "opusenc"],
        licence: Licence::Free,
        essential: false,
    },
    Need {
        id: "record",
        title: "Microphone recording (PipeWire)",
        why: "The narration recorder.",
        elements: &["pipewiresrc", "level", "wavenc"],
        licence: Licence::Free,
        essential: false,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Distro {
    /// Red Hat's own: extra repositories are switched on through the subscription.
    Rhel,
    /// Rocky, AlmaLinux, CentOS Stream.
    RhelLike,
    Fedora,
    Debian,
    Arch,
    Flatpak,
    Unknown,
}

pub fn detect_distro() -> Distro {
    if std::path::Path::new("/.flatpak-info").exists() {
        return Distro::Flatpak;
    }
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    distro_from_os_release(&text)
}

pub fn distro_from_os_release(text: &str) -> Distro {
    let mut id = String::new();
    let mut like = String::new();
    for l in text.lines() {
        if let Some(v) = l.strip_prefix("ID=") {
            id = v.trim_matches('"').to_lowercase();
        } else if let Some(v) = l.strip_prefix("ID_LIKE=") {
            like = v.trim_matches('"').to_lowercase();
        }
    }
    let all = format!("{id} {like}");
    if id == "fedora" {
        Distro::Fedora
    } else if id == "rhel" {
        Distro::Rhel
    } else if all.contains("rhel") || all.contains("centos") || id == "rocky" || id == "almalinux" {
        Distro::RhelLike
    } else if all.contains("debian") || all.contains("ubuntu") {
        Distro::Debian
    } else if all.contains("arch") {
        Distro::Arch
    } else {
        Distro::Unknown
    }
}

/// Commands to show (never run) for the patent-encumbered codec set.
pub fn install_commands(d: Distro) -> Vec<String> {
    match d {
        Distro::Rhel => vec![
            "sudo subscription-manager repos --enable codeready-builder-for-rhel-$(rpm -E %rhel)-$(arch)-rpms".into(),
            "sudo dnf install -y https://dl.fedoraproject.org/pub/epel/epel-release-latest-$(rpm -E %rhel).noarch.rpm".into(),
            "sudo dnf install -y https://mirrors.rpmfusion.org/free/el/rpmfusion-free-release-$(rpm -E %rhel).noarch.rpm".into(),
            "sudo dnf install -y --allowerasing ffmpeg-libs".into(),
            "sudo dnf install -y gstreamer1-plugin-libav gstreamer1-plugins-bad-freeworld gstreamer1-plugins-ugly".into(),
        ],
        Distro::RhelLike => vec![
            "sudo dnf install -y epel-release".into(),
            "sudo dnf config-manager --set-enabled crb".into(),
            "sudo dnf install -y https://mirrors.rpmfusion.org/free/el/rpmfusion-free-release-$(rpm -E %rhel).noarch.rpm".into(),
            "sudo dnf install -y --allowerasing ffmpeg-libs".into(),
            "sudo dnf install -y gstreamer1-plugin-libav gstreamer1-plugins-bad-freeworld gstreamer1-plugins-ugly".into(),
        ],
        Distro::Fedora => vec![
            "sudo dnf install -y https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm".into(),
            "sudo dnf swap -y ffmpeg-free ffmpeg --allowerasing".into(),
            "sudo dnf install -y gstreamer1-plugin-libav gstreamer1-plugins-bad-freeworld gstreamer1-plugins-ugly".into(),
        ],
        Distro::Debian => vec![
            "sudo apt install gstreamer1.0-libav gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly".into(),
        ],
        Distro::Arch => vec!["sudo pacman -S --needed gst-libav gst-plugins-bad gst-plugins-ugly".into()],
        Distro::Flatpak => vec![
            "flatpak install flathub org.freedesktop.Platform.codecs-extra//25.08".into(),
        ],
        Distro::Unknown => vec![
            "Install your distribution's GStreamer \"libav\", \"plugins-bad\" and \"plugins-ugly\" packages.".into(),
        ],
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct NeedStatus {
    pub need: &'static Need,
    pub present: Vec<&'static str>,
    pub missing: Vec<&'static str>,
}

impl NeedStatus {
    pub fn satisfied(&self) -> bool {
        // Core and parsers need every element; the rest need any one.
        if self.need.id == "core" || self.need.id == "parsers" {
            self.missing.is_empty()
        } else {
            !self.present.is_empty()
        }
    }
}

pub fn element_exists(name: &str) -> bool {
    gst::ElementFactory::find(name).is_some()
}

pub fn check() -> Vec<NeedStatus> {
    NEEDS
        .iter()
        .map(|n| {
            let (present, missing): (Vec<&str>, Vec<&str>) =
                n.elements.iter().partition(|e| element_exists(e));
            NeedStatus {
                need: n,
                present,
                missing,
            }
        })
        .collect()
}

/// Every element factory name, for the export planner. A graphics card
/// encoder is only in it once it has made a real picture here: a driver can
/// offer one that then refuses to work, and the processor should take over.
pub fn available_factories() -> Vec<String> {
    let broken: Vec<&str> = gpu_encoders()
        .iter()
        .filter(|(_, r)| r.is_err())
        .map(|(n, _)| *n)
        .collect();
    every_factory()
        .into_iter()
        .filter(|f| !broken.contains(&f.as_str()))
        .collect()
}

/// The graphics card encoders this computer offers, and whether each really
/// works. Tried once per run; takes a moment the first time.
pub fn gpu_encoders() -> &'static [(&'static str, Result<(), String>)] {
    static TRIED: std::sync::OnceLock<Vec<(&'static str, Result<(), String>)>> =
        std::sync::OnceLock::new();
    TRIED.get_or_init(|| {
        let all = every_factory();
        crate::export::H264_FACTORIES
            .iter()
            .chain(crate::export::HEVC_FACTORIES)
            .filter(|f| crate::export::is_gpu_encoder(f) && all.iter().any(|a| a == *f))
            .map(|f| {
                let r = crate::timeline::try_encoder(f, &all);
                if let Err(e) = &r {
                    eprintln!("phosphor-film: {f} doesn't work here, not using it: {e}");
                }
                (*f, r)
            })
            .collect()
    })
}

fn every_factory() -> Vec<String> {
    gst::Registry::get()
        .features(gst::ElementFactory::static_type())
        .into_iter()
        .map(|f| f.name().to_string())
        .collect()
}

use gst::prelude::*;

/// Set an encoder's option if it has it and knows the value. What an AMD or
/// Intel encoder offers depends on the driver, and GStreamer's own setter
/// ends the program over a value it doesn't know.
pub fn set_option(el: &gst::Element, name: &str, value: &str) {
    let Some(spec) = el.find_property(name) else {
        return;
    };
    match gst::glib::Value::deserialize_with_pspec(value, &spec) {
        Ok(v) => el.set_property_from_value(name, &v),
        Err(_) => eprintln!("phosphor-film: no {name}={value} here, left as it is"),
    }
}

/// Whose graphics card decodes this ("h264" or "h265"), if any does.
pub fn gpu_decoder(codec: &str) -> Option<&'static str> {
    if element_exists(&format!("nv{codec}dec")) {
        Some("NVIDIA")
    } else if element_exists(&format!("va{codec}dec")) {
        Some("AMD or Intel")
    } else {
        None
    }
}

/// Prefer graphics card decoders when present and allowed, NVIDIA's first.
/// decodebin only picks them for streams they accept (caps), so 4:2:2 H.264
/// still goes to FFmpeg.
pub fn set_gpu_decode(enabled: bool) -> Vec<String> {
    let mut changed = Vec::new();
    for (maker, above) in [("nv", 10), ("va", 9)] {
        for codec in ["h265", "h264", "av1", "vp9"] {
            let name = format!("{maker}{codec}dec");
            if let Some(f) = gst::ElementFactory::find(&name) {
                f.set_rank(if enabled {
                    gst::Rank::PRIMARY + above
                } else {
                    gst::Rank::NONE
                });
                changed.push(name);
            }
        }
    }
    changed
}

/// Human report for `--check-codecs`.
pub fn report() -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "Phosphor Film codec check ({})\n",
        gst::version_string()
    ));
    for st in check() {
        let mark = if st.satisfied() {
            "OK     "
        } else if st.need.essential {
            "MISSING"
        } else {
            "absent "
        };
        s.push_str(&format!("[{mark}] {}\n", st.need.title));
        if !st.present.is_empty() {
            s.push_str(&format!("          have: {}\n", st.present.join(", ")));
        }
        if !st.satisfied() && !st.missing.is_empty() {
            s.push_str(&format!(
                "          need one of: {}\n",
                st.missing.join(", ")
            ));
        }
    }
    let d = detect_distro();
    s.push_str(&format!(
        "\nDistribution: {d:?}\nPatented-format codecs, if you choose to install them:\n"
    ));
    for c in install_commands(d) {
        s.push_str(&format!("  {c}\n"));
    }
    s.push_str("\nRead docs/CODECS.md first: those packages carry patent questions Phosphor Film can't answer for you.\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distro_detection() {
        assert_eq!(
            distro_from_os_release("ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n"),
            Distro::RhelLike
        );
        assert_eq!(distro_from_os_release("ID=fedora\n"), Distro::Fedora);
        assert_eq!(
            distro_from_os_release("ID=\"rhel\"\nID_LIKE=\"centos fedora\"\n"),
            Distro::Rhel
        );
        assert_eq!(distro_from_os_release("ID=debian\n"), Distro::Debian);
        assert_eq!(
            distro_from_os_release("ID=ubuntu\nID_LIKE=debian\n"),
            Distro::Debian
        );
        assert_eq!(distro_from_os_release("ID=arch\n"), Distro::Arch);
        assert_eq!(
            distro_from_os_release("ID=endeavouros\nID_LIKE=arch\n"),
            Distro::Arch
        );
    }

    #[test]
    fn every_need_has_a_notice() {
        for n in NEEDS {
            assert!(!n.licence.notice().is_empty());
            assert!(!n.elements.is_empty());
        }
    }
}
