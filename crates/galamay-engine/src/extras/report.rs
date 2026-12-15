//! The text of `sys.info`.
//!
//! It holds the operating system, the processor, the memory, the disks and
//! the versions of a fixed list of developer tools, and nothing that names
//! the user or the computer's place on a network: no user name, host name,
//! home folder, environment, address, serial number or running program.

use crate::attach::size_words;

/// The developer tools whose versions `sys.info` looks for, in this order.
pub(crate) const TOOLS: &[&str] = &[
    "git", "node", "python", "cargo", "rustc", "go", "java", "docker",
];

/// One disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiskFact {
    /// Where it is mounted (a drive letter on Windows).
    pub mount: String,
    /// Its size in bytes.
    pub total: u64,
    /// What is free, in bytes.
    pub free: u64,
}

/// What the machine is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemFacts {
    /// The operating system's name, such as `Windows`.
    pub os_name: Option<String>,
    /// Its version.
    pub os_version: Option<String>,
    /// The processor architecture, such as `x86_64`.
    pub arch: String,
    /// The processor model.
    pub cpu_model: Option<String>,
    /// Physical cores, when known.
    pub physical_cores: Option<usize>,
    /// Logical cores.
    pub logical_cores: usize,
    /// Memory in bytes.
    pub memory_total: u64,
    /// Memory in bytes that is free for programs.
    pub memory_free: u64,
    /// The disks.
    pub disks: Vec<DiskFact>,
}

/// Text from the system made safe to show: one line, no control or direction
/// characters, cut.
pub(crate) fn plain(s: &str, max: usize) -> String {
    let line = s.lines().next().unwrap_or("");
    let mut out = String::new();
    for c in line.chars().take(max) {
        if c.is_control()
            || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
        {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out.trim().to_owned()
}

/// A size in plain words, up to gigabytes.
fn size(n: u64) -> String {
    if n >= 1 << 30 {
        format!("{:.1} GB", n as f64 / (1u64 << 30) as f64)
    } else {
        size_words(n)
    }
}

/// A disk's mount point as shown: a drive letter or a short top-level
/// folder, never a folder named after a person (a mount below `/home` or
/// `/media` and the like is shown as `disk N`).
fn disk_name(mount: &str, n: usize) -> String {
    let m = mount.trim_end_matches(['\\', '/']);
    let drive = m.len() == 2 && m.as_bytes()[1] == b':' && m.as_bytes()[0].is_ascii_alphabetic();
    let top = mount == "/" || (m.starts_with('/') && !m[1..].contains('/') && m.len() <= 12);
    if drive {
        m.to_ascii_uppercase()
    } else if top && !matches!(m, "/home" | "/Users" | "/media" | "/mnt" | "/run") {
        mount.to_owned()
    } else {
        format!("disk {n}")
    }
}

/// The answer of `sys.info`.
pub(crate) fn render(f: &SystemFacts, versions: &[(String, Option<String>)]) -> String {
    let mut out = String::from("System information\n");
    let os = [f.os_name.as_deref(), f.os_version.as_deref()]
        .into_iter()
        .flatten()
        .map(|s| plain(s, 80))
        .collect::<Vec<_>>()
        .join(" ");
    out.push_str(&format!(
        "Operating system: {}\n",
        if os.is_empty() { "unknown" } else { &os }
    ));
    out.push_str(&format!(
        "Architecture: {}\n",
        if f.arch.is_empty() {
            "unknown"
        } else {
            &f.arch
        }
    ));
    let cores = match f.physical_cores {
        Some(p) => format!("{p} cores, {} threads", f.logical_cores),
        None => format!("{} threads", f.logical_cores),
    };
    out.push_str(&format!(
        "CPU: {} ({cores})\n",
        f.cpu_model
            .as_deref()
            .map_or_else(|| "unknown".to_owned(), |m| plain(m, 100))
    ));
    out.push_str(&format!(
        "Memory: {} in all, {} free\n",
        size(f.memory_total),
        size(f.memory_free)
    ));
    if f.disks.is_empty() {
        out.push_str("Disks: none reported\n");
    } else {
        out.push_str("Disks:\n");
        for (i, d) in f.disks.iter().enumerate() {
            out.push_str(&format!(
                "  {} has {} in all, {} free\n",
                disk_name(&d.mount, i + 1),
                size(d.total),
                size(d.free)
            ));
        }
    }
    out.push_str("Developer tools:\n");
    let mut missing: Vec<&str> = Vec::new();
    for (tool, v) in versions {
        match v {
            Some(v) => out.push_str(&format!("  {tool}: {}\n", plain(v, 100))),
            None => missing.push(tool),
        }
    }
    if !missing.is_empty() {
        out.push_str(&format!("  not found: {}\n", missing.join(", ")));
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_names_never_carry_a_persons_folder() {
        assert_eq!(disk_name("C:\\", 1), "C:");
        assert_eq!(disk_name("d:", 2), "D:");
        assert_eq!(disk_name("/", 1), "/");
        assert_eq!(disk_name("/boot", 2), "/boot");
        assert_eq!(disk_name("/home", 3), "disk 3");
        assert_eq!(disk_name("/media/someone/Backup", 4), "disk 4");
        assert_eq!(disk_name("/Volumes/Some Disk", 5), "disk 5");
    }

    #[test]
    fn text_from_the_system_is_one_clean_line() {
        assert_eq!(plain("git version 2\nsecond line", 100), "git version 2");
        assert_eq!(plain("a\u{202E}b\u{7}c", 100), "a b c");
        assert_eq!(plain(&"x".repeat(500), 10).len(), 10);
    }

    #[test]
    fn the_report_names_what_it_found_and_what_it_did_not() {
        let facts = SystemFacts {
            os_name: Some("Windows".into()),
            os_version: Some("11".into()),
            arch: "x86_64".into(),
            cpu_model: Some("A CPU".into()),
            physical_cores: Some(4),
            logical_cores: 8,
            memory_total: 8 * 1024 * 1024 * 1024,
            memory_free: 1024 * 1024 * 1024,
            disks: vec![DiskFact {
                mount: "C:\\".into(),
                total: 1 << 40,
                free: 1 << 39,
            }],
        };
        let out = render(
            &facts,
            &[
                ("git".into(), Some("git version 2.40".into())),
                ("go".into(), None),
            ],
        );
        for want in [
            "Operating system: Windows 11",
            "Architecture: x86_64",
            "CPU: A CPU (4 cores, 8 threads)",
            "Memory: 8.0 GB in all, 1.0 GB free",
            "C: has 1024.0 GB in all",
            "git: git version 2.40",
            "not found: go",
        ] {
            assert!(out.contains(want), "{want}\n{out}");
        }
    }
}
