//! Every program the engine starts runs without a console window on
//! Windows, so nothing flashes when Galamay runs from the desktop app (a
//! process with no console of its own).

use std::path::Path;

fn files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn every_spawn_in_the_engine_hides_its_window() {
    let mut all = Vec::new();
    files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
    let mut starters = 0;
    for f in all {
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        let builds = text.matches("Command::new(").count()
            + text.matches("TokioCommandWrap::with_new(").count();
        if builds == 0 {
            continue;
        }
        starters += builds;
        // Each Windows build of a command sets the flag once, by itself or
        // through `procs::together`, which this file checks below.
        let flagged = text.matches(".creation_flags(CREATE_NO_WINDOW)").count()
            + text.matches("together(&mut cmd);").count();
        // process-wrap 8 hides `CreationFlags` from `JobObject` while it
        // spawns, so the flags must be set after the job object's.
        if let (Some(job), Some(flags)) = (
            text.find("cmd.wrap(JobObject)"),
            text.find("cmd.wrap(CreationFlags("),
        ) {
            assert!(
                job < flags,
                "{}: CreationFlags before JobObject",
                f.display()
            );
        }
        assert!(
            flagged >= builds,
            "{} starts {builds} program(s) on Windows but sets CREATE_NO_WINDOW {flagged} time(s)",
            f.display()
        );
    }
    let procs = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/procs.rs"))
        .unwrap_or_default();
    assert!(procs.contains("CreationFlags(CREATE_NO_WINDOW | CREATE_SUSPENDED)"));
    assert!(starters >= 4, "the scan found the engine's spawns");
}
