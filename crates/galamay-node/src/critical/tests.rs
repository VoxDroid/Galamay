//! The list, from the text of commands alone. Nothing here is run.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::wire::CommandClass::Dangerous;

use super::*;
use crate::risk::{Risk, classify, classify_input, from_place};

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

fn of(program: &str, args: &[&str]) -> Risk {
    classify(program, &words(args))
}

fn sh(line: &str) -> Risk {
    of("bash", &["-c", line])
}

fn ps(line: &str) -> Risk {
    of("powershell", &["-NoProfile", "-Command", line])
}

fn cmd(line: &str) -> Risk {
    of("cmd", &["/c", line])
}

#[track_caller]
fn asks(risk: &Risk, why: &str, what: &str) {
    assert!(risk.critical, "{what}: {risk:?}");
    assert_eq!(risk.class, Dangerous, "{what}");
    assert_eq!(risk.why, why, "{what}");
}

#[test]
fn a_disk_or_a_partition_is_not_erased_unasked() {
    for (program, args) in [
        ("format", vec!["D:", "/q"]),
        ("format.com", vec!["e:\\"]),
        (
            "format",
            vec![r"\\?\Volume{1b3b1146-4076-11e1-84aa-806e6f6e6963}\"],
        ),
        ("diskpart", vec![]),
        ("diskpart", vec!["/s", "wipe.txt"]),
        ("mkfs", vec!["/dev/sda1"]),
        ("mkfs.ext4", vec!["-F", "/dev/nvme0n1p2"]),
        ("newfs_apfs", vec!["disk2"]),
        ("mke2fs", vec!["/dev/sdb"]),
        ("mkntfs", vec!["/dev/sdb1"]),
        ("mkdosfs", vec!["/dev/sdb1"]),
        ("mkswap", vec!["/dev/sdb2"]),
        ("dd", vec!["if=/dev/zero", "of=/dev/sda", "bs=1M"]),
        ("dd", vec!["if=a.img", r"of=\\.\PhysicalDrive1"]),
        ("dd", vec!["if=a.img", r"of=\\.\E:"]),
        ("shred", vec!["-n", "3", "/dev/sdc"]),
        ("wipe", vec!["/dev/sdc"]),
        ("srm", vec!["/dev/sdc"]),
        ("blkdiscard", vec!["/dev/sdc"]),
        ("wipefs", vec!["-a", "/dev/sdc"]),
        ("wipefs", vec!["--all", "/dev/sdc"]),
        ("sdelete", vec!["-z", "C:"]),
        ("sdelete64", vec!["/dev/sdc"]),
        ("sgdisk", vec!["--zap-all", "/dev/sdc"]),
        ("sgdisk", vec!["-Z", "/dev/sdc"]),
        ("parted", vec!["/dev/sdc", "mklabel", "gpt"]),
        ("parted", vec!["/dev/sdc", "rm", "1"]),
        ("cipher", vec!["/w:C:\\"]),
        ("Clear-Disk", vec!["-Number", "1"]),
    ] {
        asks(&of(program, &args), WIPES, &format!("{program} {args:?}"));
    }
    for line in [
        "Get-Disk 1 | Clear-Disk -RemoveData",
        "Format-Volume -DriveLetter D",
        "Remove-Partition -DriveLetter D",
    ] {
        asks(&ps(line), WIPES, line);
    }
    asks(&cmd("format d: /y"), WIPES, "cmd");
    asks(&sh("sudo mkfs.ext4 /dev/sda1"), WIPES, "sudo");
}

#[test]
fn restore_points_and_boot_data_are_not_destroyed_unasked() {
    for (program, args) in [
        ("vssadmin", vec!["delete", "shadows", "/all", "/quiet"]),
        ("vssadmin", vec!["resize", "shadowstorage", "/maxsize=1MB"]),
        ("wmic", vec!["shadowcopy", "delete"]),
        ("wbadmin", vec!["delete", "catalog", "-quiet"]),
        ("diskshadow", vec!["/s", "x.txt"]),
        ("bootsect", vec!["/nt60", "c:"]),
        ("bootrec", vec!["/fixmbr"]),
        ("bcdedit", vec!["/delete", "{current}"]),
        ("bcdedit", vec!["/deletevalue", "{default}", "safeboot"]),
        ("bcdedit", vec!["/import", "x.bcd"]),
        ("bcdedit", vec!["/createstore", "x.bcd"]),
        (
            "bcdedit",
            vec!["/set", "{default}", "recoveryenabled", "no"],
        ),
        (
            "bcdedit",
            vec!["/set", "{default}", "bootstatuspolicy", "ignoreallfailures"],
        ),
    ] {
        asks(&of(program, &args), BOOT, &format!("{program} {args:?}"));
    }
    for line in [
        "Get-WmiObject Win32_ShadowCopy | ForEach-Object { $_.Delete() }",
        "Get-CimInstance Win32_ShadowCopy | Remove-CimInstance",
        "gwmi win32_shadowcopy | Remove-WmiObject",
    ] {
        asks(&ps(line), BOOT, line);
    }
}

#[test]
fn what_only_reads_or_writes_a_file_is_not_on_the_list() {
    for (program, args) in [
        ("format", vec!["/?"]),
        ("format", vec!["src"]),
        ("./scripts/format", vec!["--check"]),
        ("diskpart", vec!["/?"]),
        (
            "dd",
            vec!["if=/dev/urandom", "of=key.bin", "bs=32", "count=1"],
        ),
        ("dd", vec!["if=a", "of=/dev/null"]),
        ("dd", vec!["if=a", "of=/dev/shm/x"]),
        ("dd", vec!["if=a", "of=/dev/fd/3"]),
        ("dd", vec!["if=/dev/sda", "of=disk.img"]),
        ("shred", vec!["-u", "secret.txt"]),
        ("wipefs", vec!["/dev/sdc"]),
        ("wipefs", vec!["-a", "disk.img"]),
        ("sdelete", vec!["notes.txt"]),
        ("sgdisk", vec!["-p", "/dev/sdc"]),
        ("parted", vec!["-l"]),
        ("cipher", vec!["/e", "x"]),
        ("vssadmin", vec!["list", "shadows"]),
        ("wmic", vec!["shadowcopy", "list"]),
        ("wbadmin", vec!["get", "versions"]),
        ("bootrec", vec!["/scanos"]),
        ("bcdedit", vec!["/enum"]),
        ("bcdedit", vec!["/set", "{default}", "safeboot", "minimal"]),
    ] {
        let risk = of(program, &args);
        assert!(!risk.critical, "{program} {args:?}: {risk:?}");
    }
    assert!(!ps("Get-CimInstance Win32_ShadowCopy").critical);
}

#[test]
fn a_drive_the_home_folder_and_system_folders_are_not_deleted_unasked() {
    for target in [
        "/",
        "/*",
        "//",
        "/.",
        "/./",
        "\\",
        "~",
        "~/",
        "~/*",
        "~\\*",
        "~/.*",
        "~/{*,.*}",
        "~alice",
        "$HOME",
        "$HOME/",
        "${HOME}",
        "\"$HOME\"/*",
        "'~'",
        "$env:USERPROFILE",
        "${env:userprofile}\\*",
        "$env:HOME",
        "${env:HOME}",
        "%USERPROFILE%",
        "%USERPROFILE%\\*",
        "%HOMEDRIVE%%HOMEPATH%",
        "%HOMEPATH%",
        "C:",
        "C:\\",
        "c:/",
        "C:\\*",
        "C:\\*.*",
        "D:\\",
        "/c",
        "/c/*",
        "/mnt/c",
        "/cygdrive/d/",
        "%SystemDrive%\\",
        "$env:SystemDrive\\",
        "${env:SystemDrive}",
        "C:\\Windows",
        "C:\\Windows\\",
        "c:\\windows\\*",
        "C:\\Windows.",
        "C:\\WINDOWS\\System32",
        "C:\\Windows\\SysWOW64",
        "\\\\?\\C:\\Windows",
        "%SystemRoot%",
        "%WINDIR%\\*",
        "$env:windir",
        "$env:SystemRoot",
        "${env:windir}",
        "${env:SystemRoot}",
        "\\Windows",
        "C:\\Program Files",
        "C:\\Program Files (x86)",
        "%ProgramFiles%",
        "%ProgramFiles(x86)%",
        "$env:ProgramFiles",
        "$env:ProgramFiles(x86)",
        "${env:ProgramFiles}",
        "${env:ProgramFiles(x86)}",
        "C:\\ProgramData",
        "%ProgramData%",
        "$env:ProgramData",
        "${env:ProgramData}",
        "%ALLUSERSPROFILE%",
        "C:\\Users",
        "C:\\Users\\alice",
        "C:\\Users\\alice\\*",
        "/c/Users/alice",
        "/etc",
        "/etc/",
        "/etc/*",
        "/usr",
        "/usr/lib",
        "/var/*",
        "/home",
        "/home/alice",
        "/Users/alice",
        "/root",
        "/boot",
        "/System",
        "/Library",
        "~/..",
        "$HOME/../",
        "C:\\Windows\\Temp\\..",
        "/tmp/../etc",
        "/../..",
        "C:/..",
    ] {
        asks(&of("rm", &["-rf", target]), PLACE, target);
    }
}

#[test]
fn ordinary_paths_inside_them_are_deleted_as_any_folder_is() {
    for target in [
        "build",
        "./build",
        "./*",
        "*",
        ".",
        "..",
        "../x",
        "a/../b",
        "../../etc",
        "~/project/build",
        "$HOME/project/target",
        "$HOMEDIR",
        "~/.cache/thing",
        "~/projects/*",
        "/tmp/*",
        "/tmp/x",
        "/var/tmp/x",
        "/home/alice/project",
        "/Users/alice/work/node_modules",
        "C:\\Users\\alice\\AppData\\Local\\Temp\\x",
        "C:\\work\\out",
        "C:\\Windows\\Temp\\old",
        "%USERPROFILE%\\project",
        "%TEMP%",
        "$env:TEMP\\x",
        "/opt/app/cache",
        "/usr/local/lib/x",
        "/c/work",
        "/mnt/data/x",
        "windows",
        "users/x",
        "C:\\*.tmp",
        "/*.log",
        "",
        "~x/y",
    ] {
        let risk = of("rm", &["-rf", target]);
        assert!(!risk.critical, "{target}: {risk:?}");
        assert_eq!(risk.class, Dangerous, "{target}");
    }
    // Not through the folders: only files at the top, or one file.
    for (program, args) in [
        ("rm", vec!["-f", "/etc/hosts"]),
        ("rm", vec!["/etc"]),
        ("del", vec!["/q", "C:\\*"]),
    ] {
        let risk = of(program, &args);
        assert!(!risk.critical, "{program} {args:?}: {risk:?}");
    }
}

#[test]
fn every_way_of_saying_delete_is_read() {
    for line in [
        "rm -rf ${HOME}",
        "rm -rf \"${HOME}\"/*",
        "rm -rf ${HOME}/",
        "rm -r -f /",
        "rm -fr ~",
        "rm --recursive --force /",
        "rm --no-preserve-root /",
        "rm -rf -- /",
        "rimraf ~",
        "sudo rm -rf /",
        "sudo -u root rm -rf /*",
        "doas rm -rf /etc",
        "su -c 'rm -rf /'",
        "env X=1 rm -rf /",
        "nohup rm -rf ~ &",
        "timeout 60 rm -rf /usr",
        "true && rm -rf /",
        "echo hi; rm -rf $HOME",
        "if true; then rm -rf /; fi",
        "bash -c \"rm -rf ~\"",
        "echo $(rm -rf /)",
        "rm -rf ./build /",
        "find / -delete",
        "find ~ -type f -delete",
        "find -L /etc -exec rm -rf {} +",
        "find ~ -print0 | xargs -0 rm -rf",
        "find / -print0 | xargs -0 -I{} rm -rf {}",
        "ls / | xargs rm -rf",
        "cd / && rm -rf *",
        "cd ~; rm -rf .",
        "cd && rm -rf ./*",
        "cd /etc && cd . && rm -rf *",
        "pushd /usr ; rm -rf *",
        "rsync -a --delete empty/ ~/",
        "cd ~ && rsync -a --delete empty/ .",
    ] {
        asks(&sh(line), PLACE, line);
    }
    for line in [
        "Remove-Item -Recurse ${env:USERPROFILE}",
        "Remove-Item -Recurse ${env:SystemRoot}\\*",
        "Remove-Item -Recurse -Force C:\\",
        "Remove-Item C:\\Windows -Recurse",
        "ri -r -fo $env:USERPROFILE",
        "rm -Recurse ~",
        "rmdir -Recurse $HOME",
        "Remove-Item -Path C:\\ -Recurse",
        "Remove-Item -LiteralPath:$HOME -Recurse",
        "Remove-Item -Path:C:\\Windows -Recurse",
        "Remove-Item -Recurse build, C:\\Windows",
        "Get-ChildItem C:\\ -Recurse | Remove-Item -Force -Recurse",
        "gci $HOME | Sort-Object Name | ri -Recurse",
        "dir ~ | del -Recurse",
        "Set-Location C:\\; Remove-Item * -Recurse -Force",
        "sl ~; ri -r .",
        "Start-Process cmd -ArgumentList '/c rd /s /q C:\\'",
    ] {
        asks(&ps(line), PLACE, line);
    }
    for line in [
        "rd /s /q C:\\",
        "rmdir /s/q C:\\Windows",
        "del /f /s /q %USERPROFILE%\\*",
        "erase /s C:\\*.*",
        "del /a:h /s /q c:\\",
        "cd /d C:\\ && rd /s /q .",
        "robocopy C:\\empty C:\\ /mir",
        "robocopy empty %USERPROFILE% /purge /e",
        "cd /d C:\\ && robocopy empty . /mir",
    ] {
        asks(&cmd(line), PLACE, line);
    }
    asks(&of("wsl", &["rm", "-rf", "/"]), PLACE, "wsl");
    asks(&of("gsudo", &["format", "d:"]), WIPES, "gsudo");
    asks(&classify_input("bash", "rm -rf /"), PLACE, "typed");
}

#[test]
fn an_ordinary_clean_up_is_not_on_the_list() {
    for line in [
        "find ~ -name '*.pyc' -delete",
        "find / -newer x -delete",
        "find ~/project -delete",
        "find . -delete",
        "find / -type d",
        "find ~ -name node_modules | xargs rm -rf",
        "find . -print0 | xargs -0 rm -rf",
        "ls build | xargs rm -rf",
        "ls ~ | grep x",
        "ls ~ && xargs rm -rf",
        "cd ~/project && rm -rf *",
        "cd build; rm -rf *",
        "cd / && ls && cd tmp && rm -rf *",
        "rm -rf *",
        "rm -rf node_modules && npm ci",
        "rsync -a --delete dist/ server/",
        "rsync -a --delete dist/ .",
        "rsync -a src/ ~/",
        "sudo rm -rf /tmp/x",
    ] {
        let risk = sh(line);
        assert!(!risk.critical, "{line}: {risk:?}");
    }
    for line in [
        "Get-ChildItem .\\build -Recurse | Remove-Item -Force",
        // What a filter picks is not everything.
        "gci $HOME | Where-Object { $_.Name } | ri -Recurse",
        "Get-ChildItem C:\\ -Recurse | Measure-Object",
        "Set-Location .\\out; Remove-Item * -Recurse",
        "cd; Remove-Item * -Recurse",
        "Remove-Item -Recurse -Exclude:x build",
    ] {
        let risk = ps(line);
        assert!(!risk.critical, "{line}: {risk:?}");
    }
    for line in [
        "rd /s /q build",
        "del /s /q *.obj",
        "cd && rd /s /q .",
        "robocopy a C:\\ /e",
    ] {
        let risk = cmd(line);
        assert!(!risk.critical, "{line}: {risk:?}");
    }
}

/// A variable that is not one of the home or system folders stands for a
/// folder of its own, not for nothing.
#[test]
fn a_folder_named_by_a_variable_is_not_taken_for_the_root() {
    for line in [
        "rm -rf \"$DIR\"/*",
        "rm -rf ${DIR}/*",
        "rm -rf $BUILD/",
        "rm -rf \"${OUT}\"",
        "rm -rf $(pwd)/*",
        "rm -rf `pwd`/*",
        "rm -rf \"$(mktemp -d)\"/*",
        "rm -rf ${DIR:?}/*",
        "rm -rf \"${DIR}\"/*",
        "rm -rf \"`pwd`\"/*",
    ] {
        let risk = sh(line);
        assert!(!risk.critical, "{line}: {risk:?}");
    }
    for line in [
        "Remove-Item -Recurse \"$dir\\*\"",
        "Remove-Item -Recurse $env:TEMP\\* # clean up",
        "Remove-Item -Recurse (Join-Path $dir out)",
    ] {
        let risk = ps(line);
        assert!(!risk.critical, "{line}: {risk:?}");
    }
    for line in ["rd /s /q %BUILD%\\", "del /s /q \"%OUT%\\*\""] {
        let risk = cmd(line);
        assert!(!risk.critical, "{line}: {risk:?}");
    }
}

#[test]
fn a_command_run_in_the_home_folder_deletes_it_with_a_dot() {
    for (program, args) in [
        ("rm", vec!["-rf", "."]),
        ("rm", vec!["-rf", "*"]),
        ("bash", vec!["-c", "find -delete"]),
        ("bash", vec!["-c", "find . -delete"]),
        (
            "powershell",
            vec!["-Command", "Get-ChildItem . | Remove-Item -Recurse"],
        ),
    ] {
        asks(
            &from_place("", true, || of(program, &args)),
            PLACE,
            &format!("{program} {args:?}"),
        );
        assert!(!of(program, &args).critical, "{program} {args:?}");
    }
    // A folder inside is not the home folder.
    for line in ["cd build && rm -rf *", "rm -rf build", "rm -rf ./dist/*"] {
        assert!(!from_place("", true, || sh(line)).critical, "{line}");
    }
    // A path that leads out of the folder is read from there.
    let home = if cfg!(windows) {
        "C:/Users/me"
    } else {
        "/home/me"
    };
    let inside = format!("{home}/Galamay");
    for line in [
        "rm -rf ..",
        "rm -rf '../*'",
        "cd .. && rm -rf *",
        "cd sub && rm -rf ../..",
        "cd sub && cd ../.. && rm -rf .",
        &format!("cd {home}/other && rm -rf .."),
    ] {
        asks(&from_place(&inside, false, || sh(line)), PLACE, line);
    }
    for line in [
        "rm -rf ../other",
        "cd sub && rm -rf ..",
        "cd \"$DIR\" && rm -rf ..",
        "cd /tmp/x/y && rm -rf ..",
        "cd .. ; true",
    ] {
        let risk = from_place(&inside, false, || sh(line));
        assert!(!risk.critical, "{line}: {risk:?}");
    }
    assert!(!sh("rm -rf ..").critical, "a folder that is not known");
    // What the line did stays with it.
    assert!(!sh("cd / ; true").critical);
    assert!(!of("rm", &["-rf", "*"]).critical);
}

#[test]
fn targets_leave_out_options_and_keep_paths() {
    let args = words(&["-r", "--", "-x", "/s"]);
    assert_eq!(targets(&args, false, false), ["-x", "/s"]);
    let args = words(&["/s", "/q", "/s/q", "/a:h", "/", "x,y", "-"]);
    assert_eq!(targets(&args, true, true), ["/", "x", "y", "-"]);
}

#[test]
fn the_careful_spellings_of_the_home_folder_are_the_home_folder() {
    for line in [
        "rm -rf ${HOME:?}/*",
        "rm -rf \"${HOME:?}/\"",
        "rm -rf \"${HOME:?HOME is not set}\"",
        "rm -rf ${HOME:-/tmp}",
        "rm -rf ${HOME-/tmp}/*",
        "rm -rf \"${HOME:=/root}\"",
        "rm -rf ${HOME%/}/",
        "rm -rf ${USERPROFILE:?}",
        "rm -rf ${HOME:-${USERPROFILE}}/*",
    ] {
        asks(&sh(line), PLACE, line);
    }
    for line in [
        "Remove-Item -Recurse -Force $env:HOMEPATH",
        "Remove-Item -Recurse -Force ${env:HOMEPATH}\\*",
        "Remove-Item -Recurse -Force \"$env:HOMEDRIVE$env:HOMEPATH\"",
        "rm -r -fo ${env:HOMEDRIVE}${env:HOMEPATH}",
    ] {
        asks(&ps(line), PLACE, line);
    }
    for line in [
        "rm -rf ${HOME:?}/project/build",
        "rm -rf \"${HOME:?}/.cache/x\"",
        "rm -rf ${HOME:+/tmp/x}",
        "rm -rf ${HOMEDIR:?}",
    ] {
        assert!(!sh(line).critical, "{line}");
    }
}

#[test]
fn a_mac_s_disks_and_backups_are_on_the_list() {
    for args in [
        vec!["eraseDisk", "JHFS+", "X", "disk2"],
        vec!["eraseVolume", "APFS", "X", "disk2s1"],
        vec!["quiet", "zeroDisk", "disk2"],
        vec!["randomDisk", "1", "disk2"],
        vec!["secureErase", "0", "disk2"],
        vec!["partitionDisk", "disk2", "GPT", "APFS", "X", "100%"],
        vec!["reformat", "disk2s1"],
        vec!["apfs", "deleteContainer", "disk2"],
        vec!["apfs", "deleteVolume", "disk2s1"],
        vec!["apfs", "eraseVolume", "disk2s1"],
        vec!["cs", "delete", "x"],
    ] {
        asks(&of("diskutil", &args), WIPES, &format!("{args:?}"));
    }
    for args in [
        vec!["delete", "/Volumes/x/Backups.backupdb/mac"],
        vec!["deletelocalsnapshots", "/"],
        vec!["thinlocalsnapshots", "/", "99999999999", "4"],
    ] {
        asks(&of("tmutil", &args), BOOT, &format!("{args:?}"));
    }
    asks(
        &of(
            "diskutil",
            &["apfs", "deleteSnapshot", "disk1s1", "-uuid", "x"],
        ),
        BOOT,
        "snapshot",
    );
    asks(&sh("sudo diskutil eraseDisk free x disk2"), WIPES, "sudo");
    for line in [
        "diskutil list",
        "diskutil info disk2",
        "diskutil apfs list",
        "diskutil unmount disk2",
        "tmutil listbackups",
        "tmutil startbackup",
    ] {
        assert!(!sh(line).critical, "{line}");
    }
}

#[test]
fn what_is_started_as_an_administrator_is_still_read_for_this_list() {
    for (line, why) in [
        (
            "Start-Process powershell -Verb RunAs -ArgumentList 'Format-Volume -DriveLetter D'",
            WIPES,
        ),
        (
            "Start-Process cmd -ArgumentList '/c rd /s /q C:\\' -Verb RunAs",
            PLACE,
        ),
        (
            "Start-Process cmd -Verb RunAs -ArgumentList '/c','format d: /q /y'",
            WIPES,
        ),
        (
            "Start-Process cmd -ArgumentList '/c','rd /s /q C:\\' -Verb RunAs",
            PLACE,
        ),
        ("saps diskpart -Verb RunAs", WIPES),
        (
            "Start-Process vssadmin -ArgumentList 'delete shadows /all' -Verb RunAs",
            BOOT,
        ),
    ] {
        asks(&ps(line), why, line);
    }
    let plain = ps("Start-Process cmd -ArgumentList '/c dir' -Verb RunAs");
    assert!(!plain.critical);
    assert_eq!(plain.why, "it asks for administrator rights");
}

#[test]
fn a_loop_over_one_of_these_places_deletes_it() {
    for line in [
        "Get-ChildItem $HOME | ForEach-Object { Remove-Item $_ -Recurse -Force }",
        "gci ~ | % { rm $_.FullName -r -fo }",
        "gci C:\\ -Force | foreach { del $PSItem -Recurse }",
        "foreach ($d in Get-ChildItem $HOME) { Remove-Item $d -Recurse -Force }",
        "foreach ($d in (Get-ChildItem C:\\)) { rm -r $d.FullName }",
    ] {
        asks(&ps(line), PLACE, line);
    }
    for line in [
        "for /d %i in (C:\\*) do rd /s /q %i",
        "for /d %i in (C:\\*) do (rd /s /q %i)",
        "for /d %%i in (\"%USERPROFILE%\\*\") do @rd /s /q \"%%i\"",
        "for /r C:\\ %i in (*) do del /q %i",
        "for /d %i in (build C:\\Windows) do rmdir /s /q %i",
    ] {
        asks(&cmd(line), PLACE, line);
    }
    for line in [
        "for f in ~/*; do rm -rf \"$f\"; done",
        "for f in /*; do sudo rm -rf ${f}; done",
        "for f in /*; do X=1 env rm -rf \"${f}\"; done",
        "for f in build \"$HOME\"; do rm -r \"$f\"/*; done",
        "cd ~ && for f in *; do rm -rf $f; done",
    ] {
        asks(&sh(line), PLACE, line);
    }
    for line in [
        "Get-ChildItem build | ForEach-Object { Remove-Item $_ -Recurse -Force }",
        "Get-ChildItem $HOME | ForEach-Object { $_.Name }",
        "Get-ChildItem $HOME | ForEach-Object { Remove-Item build -Recurse }",
        "gci ~ | % { $_.Name }; gci build | % { rm $_ -r }",
        "foreach ($d in Get-ChildItem build) { Remove-Item $d -Recurse }",
        "foreach ($d in Get-ChildItem $HOME) { Write-Output $d }",
    ] {
        assert!(!ps(line).critical, "{line}");
    }
    for line in [
        "for /d %i in (build\\*) do rd /s /q %i",
        "for /d %i in (C:\\*) do echo %i",
        "for /d %i in (C:\\*) do rd /s /q build",
        "for %i in (C:\\*) do del /q %i",
        "for /d %i in (C:\\*) do rd /s /q %i\\node_modules",
    ] {
        assert!(!cmd(line).critical, "{line}");
    }
    for line in [
        "for f in build/*; do rm -rf \"$f\"; done",
        "for f in ~/*; do echo \"$f\"; done",
        "for f in ~/*; do rm -f \"$f\"; done",
        "for f in ~/*; do rm -rf \"$f/node_modules\"; done",
        "for f in ~/*; do rm -rf build; done",
    ] {
        assert!(!sh(line).critical, "{line}");
    }
}

#[test]
fn what_only_looks_like_one_of_these_places_is_not_one() {
    // A brace left open, and names of dots or spaces only, which are folders.
    for path in ["${HOME:-x", "/...", "/   "] {
        assert_eq!(place(path), Place::Other, "{path}");
    }
    let args = words(&["/?", "/1", "/ab", "x"]);
    assert_eq!(targets(&args, true, false), ["/1", "/ab", "x"]);
    for line in [
        "rm -rf ${}",
        "in x; rm -rf build",
        "for f in ~/*; do X=1; done",
    ] {
        assert!(!sh(line).critical, "{line}");
    }
    for line in [
        "foreach ($d in (Get-ChildItem build)) { rm -r $d }",
        "Write-Output x in C:\\; Remove-Item x -Recurse",
    ] {
        assert!(!ps(line).critical, "{line}");
    }
    assert!(!cmd("for /d %i in (C:\\*) do").critical);
}

#[test]
fn an_option_before_the_folder_a_shell_goes_to_is_passed_over() {
    asks(
        &ps("Set-Location -Path C:\\; Remove-Item -Recurse -Force *"),
        PLACE,
        "-Path",
    );
    asks(&sh("cd -P / && rm -rf *"), PLACE, "-P");
}
