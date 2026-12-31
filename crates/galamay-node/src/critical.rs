//! The very short list of commands that ask in every approval mode, Bypass
//! included (section 6, "Commands"): erasing a disk or a partition,
//! destroying restore points or boot data, and deleting a whole drive, the
//! home folder or a system folder.
//!
//! It reads the words of a command and nothing else, so it is a brake and
//! not a fence: a script, a variable or a program of its own can do the same
//! unseen. It stays short on purpose, and an ordinary folder inside one of
//! these places is not on it.

/// Why erasing a disk asks.
pub(crate) const WIPES: &str = "it erases a disk or a partition";
/// Why destroying backups or boot data asks.
pub(crate) const BOOT: &str = "it destroys restore points or what the computer starts from";
/// Why deleting one of the places below asks.
pub(crate) const PLACE: &str = "it deletes a whole drive, your home folder or a system folder";

/// What a path written in a command names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// A drive, the root, a home folder or a system folder, or all that is
    /// in one.
    Critical,
    /// The folder the command runs in, or all that is in it (`.`, `*`).
    Here,
    /// Anything else.
    Other,
}

/// The ways the home folder and the system's folders are written with a
/// variable, and what each stands for. Longer spellings come first.
const SPELLED: &[(&str, &str)] = &[
    ("${env:programfiles(x86)}", "c:/program files (x86)"),
    ("$env:programfiles(x86)", "c:/program files (x86)"),
    ("%programfiles(x86)%", "c:/program files (x86)"),
    ("${env:homedrive}${env:homepath}", "~"),
    ("$env:homedrive$env:homepath", "~"),
    ("%homedrive%%homepath%", "~"),
    ("${env:userprofile}", "~"),
    ("$env:userprofile", "~"),
    ("%userprofile%", "~"),
    ("${env:homepath}", "~"),
    ("$env:homepath", "~"),
    ("%homepath%", "~"),
    ("${env:home}", "~"),
    ("$env:home", "~"),
    ("${home}", "~"),
    ("$home", "~"),
    ("${env:systemdrive}", "c:"),
    ("$env:systemdrive", "c:"),
    ("%systemdrive%", "c:"),
    ("${env:systemroot}", "c:/windows"),
    ("$env:systemroot", "c:/windows"),
    ("%systemroot%", "c:/windows"),
    ("${env:windir}", "c:/windows"),
    ("$env:windir", "c:/windows"),
    ("%windir%", "c:/windows"),
    ("${env:programfiles}", "c:/program files"),
    ("$env:programfiles", "c:/program files"),
    ("%programfiles%", "c:/program files"),
    ("${env:programdata}", "c:/programdata"),
    ("$env:programdata", "c:/programdata"),
    ("%programdata%", "c:/programdata"),
    ("%allusersprofile%", "c:/programdata"),
];

/// Windows' own folders, below a drive.
const WINDOWS_FOLDERS: &[&str] = &[
    "windows",
    "windows/system32",
    "windows/syswow64",
    "program files",
    "program files (x86)",
    "programdata",
    "users",
    "boot",
    "recovery",
    "system volume information",
];

/// The system's folders on Linux and macOS, below the root.
const ROOT_FOLDERS: &[&str] = &[
    "bin",
    "boot",
    "dev",
    "etc",
    "home",
    "lib",
    "lib64",
    "opt",
    "proc",
    "root",
    "sbin",
    "sys",
    "usr",
    "usr/bin",
    "usr/lib",
    "usr/lib64",
    "usr/local",
    "usr/sbin",
    "usr/share",
    "var",
    "users",
    "applications",
    "library",
    "system",
];

/// Whether a part of a path stands for everything in its folder.
fn all_of_it(part: &str) -> bool {
    part.contains('*') && part.chars().all(|c| "*?.[]!{},".contains(c))
}

/// `${HOME:?}`, `${HOME:-x}`, `${HOME%/}` and the like, which a shell reads
/// as the home folder, written as `~`. Any other text as it is.
fn guarded_home(path: String) -> String {
    let Some(rest) = ["${home", "${userprofile"]
        .iter()
        .find_map(|name| path.strip_prefix(name))
        .filter(|rest| {
            [":?", ":-", ":=", "?", "-", "=", "%"]
                .iter()
                .any(|sign| rest.starts_with(sign))
        })
    else {
        return path;
    };
    let mut open = 1;
    let closes = rest.char_indices().find(|(_, c)| {
        open += i32::from(*c == '{') - i32::from(*c == '}');
        open == 0
    });
    match closes {
        Some((at, _)) => format!("~{}", &rest[at + 1..]),
        None => path,
    }
}

/// What the path `word` names, as a command line writes it.
pub(crate) fn place(word: &str) -> Place {
    let mut path = word
        .replace(['"', '\''], "")
        .replace('\\', "/")
        .to_lowercase();
    for long in ["//?/", "//./"] {
        if let Some(rest) = path.strip_prefix(long) {
            path = rest.to_owned();
        }
    }
    let meant = SPELLED.iter().find_map(|(spelled, meant)| {
        path.strip_prefix(spelled)
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
            .map(|rest| format!("{meant}{rest}"))
    });
    if let Some(meant) = meant {
        path = meant;
    }
    let path = guarded_home(path);
    if path.is_empty() {
        return Place::Other;
    }
    let mut rooted = path.starts_with('/');
    let mut parts: Vec<String> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => match parts.last().map(String::as_str) {
                // The folder that holds the home folder.
                Some(last) if last.starts_with('~') => return Place::Critical,
                Some(last) if last.ends_with(':') => {}
                Some("..") => parts.push("..".into()),
                Some(_) => {
                    parts.pop();
                }
                None if rooted => {}
                None => parts.push("..".into()),
            },
            _ => {
                // Windows drops dots and spaces at the end of a name.
                let plain = part.trim_end_matches(['.', ' ']);
                parts.push(if plain.is_empty() { part } else { plain }.to_owned());
            }
        }
    }
    while parts.last().is_some_and(|p| all_of_it(p)) {
        parts.pop();
    }
    // `/c` and `/mnt/c` are drives as Git Bash and WSL write them.
    let mounted =
        matches!(parts.first().map(String::as_str), Some("mnt" | "cygdrive")) && parts.len() > 1;
    let letter = usize::from(mounted);
    if rooted
        && parts
            .get(letter)
            .is_some_and(|p| p.len() == 1 && p.chars().all(|c| c.is_ascii_alphabetic()))
    {
        parts.drain(..letter);
        parts[0].push(':');
        rooted = false;
    }
    let Some(first) = parts.first() else {
        return if rooted { Place::Critical } else { Place::Here };
    };
    let below = parts[1..].join("/");
    let critical = if first.starts_with('~') {
        parts.len() == 1
    } else if first.len() == 2 && first.ends_with(':') {
        below.is_empty()
            || WINDOWS_FOLDERS.contains(&below.as_str())
            || parts.len() == 3 && parts[1] == "users"
    } else {
        let whole = parts.join("/");
        rooted
            && (ROOT_FOLDERS.contains(&whole.as_str())
                || WINDOWS_FOLDERS.contains(&whole.as_str())
                || parts.len() == 2 && (parts[0] == "home" || parts[0] == "users"))
    };
    if critical {
        Place::Critical
    } else {
        Place::Other
    }
}

/// Whether `word` names a whole disk or partition: a device, and not one of
/// those that take in or give out nothing.
fn device(word: &str) -> bool {
    let w = word.replace('\\', "/").to_lowercase();
    if let Some(name) = w.strip_prefix("/dev/") {
        return !matches!(
            name,
            "null" | "zero" | "stdin" | "stdout" | "stderr" | "tty" | "random" | "urandom" | "full"
        ) && !name.starts_with("fd/")
            && !name.starts_with("shm/");
    }
    w.strip_prefix("//./")
        .is_some_and(|rest| rest.starts_with("physicaldrive") || rest.ends_with(':'))
}

/// Whether `word` names a volume that `format` would erase.
fn volume(word: &str) -> bool {
    let w = word.replace('\\', "/").to_lowercase();
    let drive = w.trim_end_matches('/');
    drive.len() == 2 && drive.ends_with(':') || w.starts_with("//?/volume") || device(word)
}

/// The words of a delete that name what to delete. `switches`: the command
/// takes cmd's `/s /q`. `lists`: PowerShell reads `a,b` as two.
pub(crate) fn targets(args: &[String], switches: bool, lists: bool) -> Vec<&str> {
    let mut out = Vec::new();
    let mut options = true;
    for word in args {
        let mut word = word.as_str();
        if options && word == "--" {
            options = false;
            continue;
        }
        if options && word.len() > 1 && word.starts_with('-') {
            // `-Path:C:\x`, and no other option holds a path.
            match word.split_once(':') {
                Some((option, path)) if "-literalpath".starts_with(&option.to_lowercase()) => {
                    word = path;
                }
                Some((option, path)) if "-path".starts_with(&option.to_lowercase()) => word = path,
                _ => continue,
            }
        }
        if switches && is_switch(word) {
            continue;
        }
        if lists {
            out.extend(word.split(',').filter(|p| !p.is_empty()));
        } else {
            out.push(word);
        }
    }
    out
}

/// `/s`, `/q`, `/s/q` or `/a:h`.
fn is_switch(word: &str) -> bool {
    word.strip_prefix('/').is_some_and(|rest| {
        rest.split('/').all(|one| {
            one.len() == 1 && one.chars().all(|c| c.is_ascii_alphabetic() || c == '?')
                || one.as_bytes().get(1) == Some(&b':')
        })
    })
}

/// Whether `find` with these arguments deletes all of what it finds in a
/// critical place, or in the folder it starts in when `here` is such a
/// place. A test that picks names, ages or sizes makes it an ordinary clean
/// up.
pub(crate) fn find_deletes(args: &[String], here: bool) -> bool {
    let lc: Vec<String> = args.iter().map(|a| a.to_lowercase()).collect();
    let deletes = lc.iter().any(|a| a == "-delete")
        || lc.windows(2).any(|w| {
            matches!(w[0].as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")
                && matches!(w[1].rsplit('/').next(), Some("rm" | "rmdir" | "shred"))
        });
    deletes && find_starts(args, here)
}

/// Whether `find` with these arguments goes through everything in a critical
/// place.
pub(crate) fn find_starts(args: &[String], here: bool) -> bool {
    const PICKS: &[&str] = &[
        "-name",
        "-iname",
        "-path",
        "-ipath",
        "-wholename",
        "-iwholename",
        "-regex",
        "-iregex",
        "-newer",
        "-mtime",
        "-mmin",
        "-atime",
        "-amin",
        "-ctime",
        "-cmin",
        "-size",
        "-empty",
        "-user",
        "-group",
        "-perm",
        "-maxdepth",
        "-lname",
        "-ilname",
    ];
    if args
        .iter()
        .any(|a| PICKS.contains(&a.to_lowercase().as_str()))
    {
        return false;
    }
    let mut starts = args
        .iter()
        .skip_while(|a| matches!(a.as_str(), "-H" | "-L" | "-P"))
        .take_while(|a| !a.starts_with(['-', '(', '!']))
        .peekable();
    if starts.peek().is_none() {
        return here;
    }
    starts.any(|a| match place(a) {
        Place::Critical => true,
        Place::Here => here,
        Place::Other => false,
    })
}

/// Why this command is on the list for what it does to a disk, a backup or
/// the boot data. `lc` holds the arguments in lower case, cmd's switches
/// apart.
pub(crate) fn disk(name: &str, args: &[String], lc: &[String]) -> Option<&'static str> {
    let has = |word: &str| lc.iter().any(|a| a == word);
    let any = |words: &[&str]| words.iter().any(|w| has(w));
    let on_a_device = args.iter().any(|a| device(a));
    // macOS: `diskutil [quiet] verb`, and a group such as `apfs` before it.
    let verbs: Vec<&str> = lc
        .iter()
        .map(String::as_str)
        .skip_while(|a| *a == "quiet")
        .collect();
    let (group, verb) = match verbs.as_slice() {
        [group @ ("apfs" | "cs" | "corestorage"), verb, ..] => (*group, *verb),
        [verb, ..] => ("", *verb),
        [] => ("", ""),
    };
    if name == "tmutil" && (verb.starts_with("delete") || verb == "thinlocalsnapshots")
        || name == "diskutil" && verb == "deletesnapshot"
    {
        return Some(BOOT);
    }
    let wipes = match name {
        "diskutil" => {
            matches!(
                verb,
                "zerodisk" | "randomdisk" | "secureerase" | "partitiondisk" | "reformat"
            ) || verb.starts_with("erase")
                || !group.is_empty() && verb.starts_with("delete")
        }
        "diskpart" | "mke2fs" | "mkntfs" | "mkdosfs" | "mkswap" | "clear-disk"
        | "format-volume" | "remove-partition" => true,
        _ if name == "mkfs" || name.starts_with("mkfs.") || name.starts_with("newfs") => true,
        "format" => args.iter().any(|a| volume(a)),
        "dd" => args
            .iter()
            .any(|a| a.strip_prefix("of=").is_some_and(device)),
        "shred" | "wipe" | "srm" | "blkdiscard" => on_a_device,
        "wipefs" => on_a_device && any(&["-a", "--all"]),
        "sdelete" | "sdelete64" => on_a_device || any(&["-z", "-c", "/z", "/c"]),
        "sgdisk" => any(&["-z", "-o", "--zap", "--zap-all", "--clear"]),
        "parted" => any(&["mklabel", "mktable", "rm"]),
        "cipher" => lc.iter().any(|a| a.starts_with("/w")),
        _ => false,
    };
    if wipes {
        return Some(WIPES);
    }
    let boot = match name {
        "diskshadow" | "bootsect" => true,
        "bootrec" => !has("/scanos"),
        "vssadmin" => any(&["delete", "resize"]),
        "wbadmin" => has("delete"),
        "wmic" => lc.iter().any(|a| a.contains("shadowcopy")) && has("delete"),
        "bcdedit" => {
            any(&["/delete", "/deletevalue", "/import", "/createstore"])
                || has("/set") && any(&["recoveryenabled", "bootstatuspolicy"])
        }
        _ => false,
    };
    boot.then_some(BOOT)
}

/// Whether `robocopy` or `rsync` would empty a critical place. `here`: the
/// command runs in one.
pub(crate) fn mirrors_onto(name: &str, args: &[String], lc: &[String], here: bool) -> bool {
    let target = match name {
        "robocopy" if lc.iter().any(|a| a == "/mir" || a == "/purge") => {
            args.iter().filter(|a| !is_switch(a)).nth(1)
        }
        "rsync" if lc.iter().any(|a| a.starts_with("--del")) => {
            args.iter().rev().find(|a| !a.starts_with('-'))
        }
        _ => None,
    };
    target.is_some_and(|t| match place(t) {
        Place::Critical => true,
        Place::Here => here,
        Place::Other => false,
    })
}

#[cfg(test)]
mod tests;
