// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Which graphics card this is, whether Film can use it for video, and what
//! to do if not. Film only advises: it never installs anything, asks for a
//! password or changes a driver (docs/DECISIONS.md D50).

use crate::codecs::Distro;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Nvidia,
    Amd,
    Intel,
    /// None, or something else.
    Other,
}

/// In the order the window lists them.
pub const MAKERS: [Maker; 4] = [Maker::Nvidia, Maker::Amd, Maker::Intel, Maker::Other];

impl Maker {
    pub fn label(self) -> &'static str {
        match self {
            Maker::Nvidia => "NVIDIA (GeForce, RTX)",
            Maker::Amd => "AMD (Radeon, Ryzen)",
            Maker::Intel => "Intel (Arc, Iris, UHD)",
            Maker::Other => "None of these, or not sure",
        }
    }
}

/// The cards in this computer, the one to use first.
pub fn detect() -> Vec<Maker> {
    detect_in(Path::new("/sys/class/drm"))
}

pub fn detect_in(drm: &Path) -> Vec<Maker> {
    let mut found: Vec<Maker> = std::fs::read_dir(drm)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("device/vendor")).ok())
        .filter_map(|v| match v.trim() {
            "0x10de" => Some(Maker::Nvidia),
            "0x1002" => Some(Maker::Amd),
            "0x8086" => Some(Maker::Intel),
            _ => None,
        })
        .collect();
    found.sort_by_key(|m| MAKERS.iter().position(|x| x == m));
    found.dedup();
    found
}

/// What works here for one maker's cards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Reads camera files on the card.
    pub decodes: bool,
    /// Has made a real test video on the card.
    pub encodes: bool,
    /// NVIDIA's own driver is running.
    pub nvidia_driver: bool,
}

/// Takes a moment the first time: encoders are tried for real.
pub fn state(maker: Maker) -> State {
    let prefix = match maker {
        Maker::Nvidia => "nv",
        Maker::Amd | Maker::Intel => "va",
        Maker::Other => return State::default(),
    };
    State {
        decodes: ["h264", "h265"]
            .iter()
            .any(|c| crate::codecs::element_exists(&format!("{prefix}{c}dec"))),
        encodes: crate::codecs::gpu_encoders()
            .iter()
            .any(|(n, r)| n.starts_with(prefix) && r.is_ok()),
        nvidia_driver: Path::new("/proc/driver/nvidia/version").exists(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advice {
    pub title: &'static str,
    pub text: String,
    /// To copy into a terminal. Empty: nothing to install.
    pub commands: Vec<&'static str>,
    /// The distribution's or the maker's own instructions.
    pub guide: Option<&'static str>,
}

impl Advice {
    /// Whether there's something for the person to do.
    pub fn wants_action(&self) -> bool {
        !self.commands.is_empty() || self.guide.is_some()
    }
}

const RPMFUSION_EL: &str = "sudo dnf install epel-release https://mirrors.rpmfusion.org/free/el/rpmfusion-free-release-$(rpm -E %rhel).noarch.rpm https://mirrors.rpmfusion.org/nonfree/el/rpmfusion-nonfree-release-$(rpm -E %rhel).noarch.rpm";
const RPMFUSION_RHEL: &str = "sudo dnf install https://dl.fedoraproject.org/pub/epel/epel-release-latest-$(rpm -E %rhel).noarch.rpm https://mirrors.rpmfusion.org/free/el/rpmfusion-free-release-$(rpm -E %rhel).noarch.rpm https://mirrors.rpmfusion.org/nonfree/el/rpmfusion-nonfree-release-$(rpm -E %rhel).noarch.rpm";
const RPMFUSION_FEDORA: &str = "sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm https://mirrors.rpmfusion.org/nonfree/fedora/rpmfusion-nonfree-release-$(rpm -E %fedora).noarch.rpm";
const CPU: &str = "Without it everything still works; the processor does the video, only slower.";

pub fn advise(maker: Maker, distro: Distro, s: State) -> Advice {
    let a = |title, text: String, commands: &[&'static str], guide| Advice {
        title,
        text,
        commands: commands.to_vec(),
        guide,
    };
    if maker == Maker::Other {
        return a(
            "Nothing to install",
            "Film works without one of these: the processor does the video, only slower.".into(),
            &[],
            None,
        );
    }
    if s.decodes && s.encodes {
        return a(
            "Ready: nothing to install",
            "Film plays camera files and makes exports on this card.".into(),
            &[],
            None,
        );
    }
    if distro == Distro::Flatpak {
        return a(
            "Update the Flatpak drivers",
            format!("Inside Flatpak the card's drivers come from Flathub. {CPU}"),
            &["flatpak update"],
            None,
        );
    }
    match maker {
        Maker::Nvidia => {
            let guide = Some(match distro {
                Distro::RhelLike => {
                    "https://docs.rockylinux.org/10/desktop/display/installing_nvidia_gpu_drivers/"
                }
                Distro::Fedora => "https://rpmfusion.org/Howto/NVIDIA",
                Distro::Debian => "https://wiki.debian.org/NvidiaGraphicsDrivers",
                Distro::Arch => "https://wiki.archlinux.org/title/NVIDIA",
                _ => "https://docs.nvidia.com/datacenter/tesla/driver-installation-guide/latest/",
            });
            if s.nvidia_driver {
                a(
                    "NVIDIA's driver runs, but not its video part",
                    format!("The driver's encode and decode libraries are missing or don't match it. The guide lists the full set; restart afterwards. {CPU}"),
                    &[],
                    guide,
                )
            } else {
                a(
                    "Install NVIDIA's own driver",
                    format!("This changes how the whole computer starts, so follow the guide for your system rather than a one-line command. If Secure Boot is on, read its Secure Boot part first. Never use a driver download from any other site. {CPU}"),
                    &[],
                    guide,
                )
            }
        }
        Maker::Amd => match distro {
            Distro::Rhel | Distro::RhelLike => a(
                "Nothing to install",
                "AMD's normal driver is already part of your system, and Film uses it for the preview and colour. Rocky and RHEL 10 leave out its video part, and Film knows no trusted repository that has it, so the processor does the video. That works, only slower.".into(),
                &[],
                None,
            ),
            Distro::Fedora => a(
                "Add AMD's video driver",
                format!("Fedora leaves H.264 and HEVC out of it; RPM Fusion has the full one. {CPU}"),
                &[RPMFUSION_FEDORA, "sudo dnf install mesa-va-drivers-freeworld"],
                None,
            ),
            Distro::Debian => a(
                "Add AMD's video driver",
                CPU.into(),
                &["sudo apt install mesa-va-drivers"],
                None,
            ),
            Distro::Arch => a(
                "Add AMD's video driver",
                CPU.into(),
                &["sudo pacman -S --needed mesa gst-plugin-va"],
                None,
            ),
            _ => generic(),
        },
        Maker::Intel => match distro {
            Distro::RhelLike => a(
                "Add Intel's video driver",
                format!("From RPM Fusion. {CPU}"),
                &[RPMFUSION_EL, "sudo dnf install intel-media-driver"],
                None,
            ),
            Distro::Rhel => a(
                "Add Intel's video driver",
                format!("From RPM Fusion. {CPU}"),
                &[RPMFUSION_RHEL, "sudo dnf install intel-media-driver"],
                None,
            ),
            Distro::Fedora => a(
                "Add Intel's video driver",
                format!("From RPM Fusion. {CPU}"),
                &[RPMFUSION_FEDORA, "sudo dnf install intel-media-driver"],
                None,
            ),
            Distro::Debian => a(
                "Add Intel's video driver",
                CPU.into(),
                &["sudo apt install intel-media-va-driver"],
                None,
            ),
            Distro::Arch => a(
                "Add Intel's video driver",
                CPU.into(),
                &["sudo pacman -S --needed intel-media-driver gst-plugin-va"],
                None,
            ),
            _ => generic(),
        },
        Maker::Other => unreachable!("answered above"),
    }
}

fn generic() -> Advice {
    Advice {
        title: "Look for your card's VA-API driver",
        text: format!("Install it from your distribution's own repositories. {CPU}"),
        commands: Vec::new(),
        guide: None,
    }
}

/// What's wrong on this computer that the person can fix, in a few words
/// each. Run at every start, off the window's thread: it tries the card.
pub fn problems() -> Vec<String> {
    let mut found = Vec::new();
    if let Some(m) = detect().first().copied() {
        let a = advise(m, crate::codecs::detect_distro(), state(m));
        if a.wants_action() {
            found.push(format!("Graphics card: {}", a.title));
        }
    }
    if crate::codecs::check()
        .iter()
        .any(|s| s.need.essential && !s.satisfied())
    {
        found.push("Some camera files need a codec".into());
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISTROS: [Distro; 7] = [
        Distro::Rhel,
        Distro::RhelLike,
        Distro::Fedora,
        Distro::Debian,
        Distro::Arch,
        Distro::Flatpak,
        Distro::Unknown,
    ];

    #[test]
    fn finds_every_card_and_puts_nvidia_first() {
        let d = tempfile::tempdir().unwrap();
        for (card, vendor) in [
            ("card0", "0x8086\n"),
            ("card1", "0x10de\n"),
            ("renderD128", "0x8086\n"),
            ("card2", "0x1af4\n"),
        ] {
            let p = d.path().join(card).join("device");
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("vendor"), vendor).unwrap();
        }
        std::fs::create_dir(d.path().join("card1-HDMI-A-1")).unwrap();
        assert_eq!(detect_in(d.path()), [Maker::Nvidia, Maker::Intel]);
        assert!(detect_in(Path::new("/no/such/place")).is_empty());
    }

    #[test]
    fn a_working_card_is_left_alone() {
        let s = State {
            decodes: true,
            encodes: true,
            nvidia_driver: true,
        };
        for m in MAKERS {
            for d in DISTROS {
                assert!(!advise(m, d, s).wants_action(), "{m:?} {d:?}");
            }
        }
    }

    #[test]
    fn advice_is_safe_to_follow() {
        for m in MAKERS {
            for d in DISTROS {
                let a = advise(m, d, State::default());
                for c in &a.commands {
                    // The person sees what will change and says yes.
                    assert!(!c.contains(" -y"), "{c}");
                    // Only package managers, nothing piped into a shell.
                    assert!(!c.contains('|') && !c.contains("curl"), "{c}");
                    assert!(!c.contains("http://"), "{c}");
                }
                assert!(a.guide.is_none_or(|g| g.starts_with("https://")));
            }
        }
        // A kernel driver is never a one-line command.
        for d in DISTROS.into_iter().filter(|d| *d != Distro::Flatpak) {
            let a = advise(Maker::Nvidia, d, State::default());
            assert!(a.commands.is_empty() && a.guide.is_some(), "{d:?}");
        }
        // Rocky has nothing for AMD, so it doesn't send anyone looking.
        assert!(!advise(Maker::Amd, Distro::RhelLike, State::default()).wants_action());
    }
}
