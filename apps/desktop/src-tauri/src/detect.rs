//! Which of the programs behind the ready-made connections are on this
//! computer: only whether files and folders exist. It is a hint to sort the
//! page by, never a promise: a portable copy, one from a store or one in
//! another library is not seen.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The system whose places are looked in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Os {
    Windows,
    Mac,
    Linux,
}

impl Os {
    /// The system Galamay runs on.
    pub(crate) fn this() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

/// What the look-up is made with.
pub(crate) struct Look<'a> {
    pub os: Os,
    /// A variable of Galamay's own.
    pub var: &'a dyn Fn(&str) -> Option<OsString>,
    /// Where the folders of the whole computer start.
    pub root: &'a Path,
    /// Whether a program of this name is in the folders of PATH.
    pub on_path: &'a dyn Fn(&str) -> bool,
}

/// The names the look-up asks the folders of PATH for.
pub(crate) const PROGRAMS: [&str; 5] = [
    "uvx",
    "npx",
    "blender",
    "google-chrome",
    "google-chrome-stable",
];

impl Look<'_> {
    fn folder(&self, name: &str) -> Option<PathBuf> {
        (self.var)(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    }

    /// Whether `rest` exists under the folder one of `names` holds.
    fn under(&self, names: &[&str], rest: &str) -> bool {
        names
            .iter()
            .filter_map(|n| self.folder(n))
            .any(|dir| dir.join(rest).exists())
    }

    /// Whether `path` exists below the computer's root.
    fn at(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }

    fn blender(&self) -> bool {
        match self.os {
            Os::Windows => {
                let programs = ["ProgramFiles", "ProgramW6432"];
                self.under(
                    &["ProgramFiles", "ProgramFiles(x86)"],
                    "Steam/steamapps/common/Blender/blender.exe",
                ) || programs
                    .iter()
                    .filter_map(|n| self.folder(n))
                    .filter_map(|dir| std::fs::read_dir(dir.join("Blender Foundation")).ok())
                    .flat_map(|list| list.filter_map(Result::ok))
                    .any(|version| version.path().join("blender.exe").is_file())
            }
            Os::Mac => {
                self.at("Applications/Blender.app")
                    || self.under(&["HOME"], "Applications/Blender.app")
                    || self.under(
                        &["HOME"],
                        "Library/Application Support/Steam/steamapps/common/Blender",
                    )
            }
            Os::Linux => {
                (self.on_path)("blender")
                    || self.under(&["HOME"], ".steam/steam/steamapps/common/Blender/blender")
                    || self.under(
                        &["HOME"],
                        ".local/share/Steam/steamapps/common/Blender/blender",
                    )
                    || self.at("var/lib/flatpak/app/org.blender.Blender")
                    || self.at("snap/bin/blender")
            }
        }
    }

    fn chrome(&self) -> bool {
        match self.os {
            Os::Windows => self.under(
                &["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"],
                "Google/Chrome/Application/chrome.exe",
            ),
            Os::Mac => {
                self.at("Applications/Google Chrome.app")
                    || self.under(&["HOME"], "Applications/Google Chrome.app")
            }
            Os::Linux => (self.on_path)("google-chrome") || (self.on_path)("google-chrome-stable"),
        }
    }

    /// Figma has no desktop app for Linux.
    fn figma(&self) -> bool {
        match self.os {
            Os::Windows => self.under(&["LOCALAPPDATA"], "Figma/Figma.exe"),
            Os::Mac => {
                self.at("Applications/Figma.app") || self.under(&["HOME"], "Applications/Figma.app")
            }
            Os::Linux => false,
        }
    }

    /// The script Roblox Studio puts there; Windows only.
    fn roblox(&self) -> bool {
        self.os == Os::Windows && self.under(&["LOCALAPPDATA"], "Roblox/mcp.bat")
    }

    /// By the id of each ready-made connection that needs a program on this
    /// computer. The others are not named.
    pub(crate) fn programs(&self) -> HashMap<String, bool> {
        [
            ("blender", self.blender()),
            ("roblox", self.roblox()),
            ("browser", (self.on_path)("npx")),
            ("chrome", self.chrome()),
            ("documents", (self.on_path)("uvx")),
            ("figma", self.figma()),
        ]
        .into_iter()
        .map(|(id, there)| (id.to_owned(), there))
        .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn put(root: &Path, file: &str) {
        let at = root.join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, b"").unwrap();
    }

    /// What is found when these files are there and these names are on PATH.
    fn found(os: Os, files: &[&str], names: &[&str]) -> Vec<String> {
        let d = tempfile::tempdir().unwrap();
        for f in files {
            put(d.path(), f);
        }
        let var = |name: &str| match name {
            "ProgramFiles" | "ProgramFiles(x86)" | "LOCALAPPDATA" | "HOME" => {
                Some(d.path().join(name).into_os_string())
            }
            // A variable that holds no full path names no folder.
            "ProgramW6432" => Some("relative".into()),
            _ => None,
        };
        let look = Look {
            os,
            var: &var,
            root: d.path(),
            on_path: &|name| names.contains(&name),
        };
        let mut yes: Vec<String> = look
            .programs()
            .into_iter()
            .filter_map(|(id, there)| there.then_some(id))
            .collect();
        yes.sort();
        yes
    }

    #[test]
    fn nothing_is_found_on_an_empty_computer() {
        for os in [Os::Windows, Os::Mac, Os::Linux] {
            assert!(found(os, &[], &[]).is_empty(), "{os:?}");
        }
    }

    #[test]
    fn windows_places_are_looked_in() {
        assert_eq!(
            found(
                Os::Windows,
                &[
                    "ProgramFiles/Blender Foundation/Blender 4.5/blender.exe",
                    "LOCALAPPDATA/Roblox/mcp.bat",
                    "ProgramFiles(x86)/Google/Chrome/Application/chrome.exe",
                    "LOCALAPPDATA/Figma/Figma.exe",
                ],
                &["uvx", "npx"],
            ),
            [
                "blender",
                "browser",
                "chrome",
                "documents",
                "figma",
                "roblox"
            ]
        );
        // Blender from Steam, and a folder left by one that was removed.
        let steam = "ProgramFiles/Steam/steamapps/common/Blender/blender.exe";
        assert_eq!(found(Os::Windows, &[steam], &[]), ["blender"]);
        let left = "ProgramFiles/Blender Foundation/Blender 4.5/readme.txt";
        assert!(found(Os::Windows, &[left], &[]).is_empty());
    }

    #[test]
    fn mac_places_are_looked_in() {
        for blender in [
            "Applications/Blender.app/x",
            "HOME/Applications/Blender.app/x",
            "HOME/Library/Application Support/Steam/steamapps/common/Blender/x",
        ] {
            assert_eq!(found(Os::Mac, &[blender], &[]), ["blender"], "{blender}");
        }
        for at in ["Applications", "HOME/Applications"] {
            let files = [
                format!("{at}/Google Chrome.app/x"),
                format!("{at}/Figma.app/x"),
            ];
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            assert_eq!(found(Os::Mac, &files, &[]), ["chrome", "figma"], "{at}");
        }
    }

    #[test]
    fn linux_places_are_looked_in() {
        for blender in [
            "HOME/.steam/steam/steamapps/common/Blender/blender",
            "HOME/.local/share/Steam/steamapps/common/Blender/blender",
            "var/lib/flatpak/app/org.blender.Blender/x",
            "snap/bin/blender",
        ] {
            assert_eq!(found(Os::Linux, &[blender], &[]), ["blender"], "{blender}");
        }
        assert_eq!(
            found(Os::Linux, &[], &["blender", "google-chrome"]),
            ["blender", "chrome"]
        );
        assert_eq!(found(Os::Linux, &[], &["google-chrome-stable"]), ["chrome"]);
    }

    #[test]
    fn this_system_is_one_of_the_three() {
        let os = Os::this();
        assert_eq!(os == Os::Windows, cfg!(windows));
        assert_eq!(os == Os::Mac, cfg!(target_os = "macos"));
    }
}
