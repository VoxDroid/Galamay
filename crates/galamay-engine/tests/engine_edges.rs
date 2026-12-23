//! Skills and instructions that are damaged or lead outside their folder.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, SKILL_FILE, SKILL_FILE_MAX_BYTES, USER_FILE_MAX_CHARS, WorkStyleSettings,
};
use serde_json::{Value, json};

/// A folder that only points elsewhere: a junction on Windows, which needs
/// no special right, and a symbolic link elsewhere.
fn link_folder(link: &Path, target: &Path) {
    #[cfg(windows)]
    {
        let done = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(done.success());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

fn good(name: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: How to {name}.\n---\n{body}\n")
}

fn put_skill(dir: &Path, name: &str, text: &[u8]) {
    std::fs::create_dir_all(dir.join(name)).unwrap();
    std::fs::write(dir.join(name).join(SKILL_FILE), text).unwrap();
}

async fn step(c: &mut Client, turn: u64, call: Value) -> String {
    let st = c.step(1, turn, json!([call])).await;
    let text = st["text"].as_str().unwrap().to_owned();
    c.deliver(&st).await;
    text
}

#[tokio::test]
async fn a_skill_that_is_damaged_or_leads_outside_is_named_broken_and_never_read() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let own = env.engine().skills_folder().await.unwrap();
    assert!(own.ends_with("skills"), "{own:?}");

    // What lies outside every folder that was granted.
    let outside = tempfile::tempdir().unwrap();
    put_skill(
        outside.path(),
        "stolen",
        good("stolen", "SECRET-OUTSIDE").as_bytes(),
    );
    link_folder(&own.join("stolen"), &outside.path().join("stolen"));
    put_skill(&own, "fine", good("fine", "Do it well.").as_bytes());
    std::fs::write(own.join("fine").join("more.txt"), "x").unwrap();
    // A link below a skill is not named as one of its files.
    link_folder(&own.join("fine").join("away"), outside.path());
    std::fs::create_dir_all(own.join("fine/a/b/c/d")).unwrap();
    std::fs::write(own.join("fine/a/b/deep.txt"), "x").unwrap();
    std::fs::write(own.join("fine/a/b/c/d/too-deep.txt"), "x").unwrap();
    std::fs::create_dir_all(own.join("empty")).unwrap();
    std::fs::create_dir_all(own.join("folder").join(SKILL_FILE)).unwrap();
    put_skill(&own, "binary", &[0xff, 0xfe, 0x00]);
    put_skill(&own, "huge", &vec![b'x'; SKILL_FILE_MAX_BYTES as usize + 1]);
    put_skill(&own, "bad name", good("bad name", "x").as_bytes());
    let renamed = "---\nname: another\u{1b}[31m\ndescription: x\n---\nx\n";
    put_skill(&own, "other", renamed.as_bytes());
    std::fs::write(own.join("a-file"), "not a folder").unwrap();
    // The skills of a project that are a link out of the granted folder.
    std::fs::create_dir_all(env.path(".galamay")).unwrap();
    link_folder(&env.path(".galamay").join("skills"), outside.path());

    let skills = env.engine().skills().await.unwrap();
    let named = |n: &str| skills.iter().find(|s| s.name == n);
    for (name, why) in [
        ("stolen", "leads outside"),
        ("empty", "is missing"),
        ("folder", "is not a file"),
        ("binary", "not valid UTF-8"),
        ("huge", "may hold at most"),
        ("bad name", "not a safe skill name"),
        ("other", "They must be the same"),
    ] {
        let s = named(name).unwrap_or_else(|| panic!("{name}: {skills:?}"));
        let problem = s.problem.as_deref().unwrap();
        assert!(s.broken && problem.contains(why), "{name}: {problem}");
        assert!(!problem.contains('\u{1b}'), "{problem:?}");
    }
    assert!(named("fine").unwrap().problem.is_none());
    assert!(named("a-file").is_none());
    assert_eq!(
        skills.iter().filter(|s| s.name == "stolen").count(),
        1,
        "the project's link out is not followed: {skills:?}"
    );

    let mut c = env.ready(1).await;
    let text = step(&mut c, 1, json!({"id": "l", "tool": "skills.list"})).await;
    let list = result_of(&text, "l");
    assert!(list.contains("Skills (1):"), "{list}");
    assert!(
        list.contains("7 more skills are switched off or not valid"),
        "{list}"
    );
    let text = step(
        &mut c,
        2,
        json!({"id": "r", "tool": "skills.read", "args": {"name": "stolen"}}),
    )
    .await;
    assert_ne!(status_of(&text, "r"), "ok", "{text}");
    assert!(!text.contains("SECRET-OUTSIDE"), "{text}");
    assert!(
        result_of(&text, "r").contains("The skills are: fine."),
        "{text}"
    );
    let text = step(
        &mut c,
        3,
        json!({"id": "r", "tool": "skills.read", "args": {"name": "fine"}}),
    )
    .await;
    let body = result_of(&text, "r");
    assert!(body.contains("Do it well."), "{body}");
    assert!(
        body.contains("- more.txt") && body.contains("a/b/deep.txt"),
        "{body}"
    );
    assert!(
        !body.contains("away/") && !body.contains("too-deep"),
        "{body}"
    );

    // Only a folder that is listed is opened for the user.
    let listed = named("fine").unwrap().folder.clone();
    env.engine().skill_folder(&listed).await.unwrap();
    let elsewhere = outside.path().to_string_lossy().replace('\\', "/");
    assert!(env.engine().skill_folder(&elsewhere).await.is_err());

    // Switched off, it is neither listed to the AI nor read.
    let settings = env
        .engine()
        .set_workstyle_settings(WorkStyleSettings {
            disabled_skills: vec!["fine".into(), "../x".into(), "fine".into()],
            ..env.engine().workstyle_settings()
        })
        .await
        .unwrap();
    assert_eq!(settings.disabled_skills, ["fine"]);
    let text = step(&mut c, 4, json!({"id": "l", "tool": "skills.list"})).await;
    let list = result_of(&text, "l");
    assert!(
        list.contains("No skills are available. 8 skills are installed"),
        "{list}"
    );
    let text = step(
        &mut c,
        5,
        json!({"id": "r", "tool": "skills.read", "args": {"name": "fine"}}),
    )
    .await;
    assert!(
        result_of(&text, "r").contains("No skills are on."),
        "{text}"
    );
    env.stop().await;
}

#[tokio::test]
async fn the_users_own_instructions_are_bounded_removed_when_empty_and_made_for_an_editor() {
    let env = Env::new().await;
    let engine = env.engine();
    assert_eq!(engine.user_instructions().await.unwrap(), "");
    // Removing what was never written is no error.
    engine.set_user_instructions("  \n").await.unwrap();
    let e = engine
        .set_user_instructions(&"x".repeat(USER_FILE_MAX_CHARS + 1))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("at most"), "{e}");
    engine.set_user_instructions("Be brief.").await.unwrap();
    assert_eq!(engine.user_instructions().await.unwrap(), "Be brief.");
    let file = engine.user_instructions_file().await.unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Be brief.");
    engine.set_user_instructions("").await.unwrap();
    assert!(!file.exists());
    assert_eq!(engine.user_instructions_file().await.unwrap(), file);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
    env.stop().await;
}
