//! The Auto allow-list (section 6, "Auto allow-list"): a command that
//! matches a rule of the user's runs in Auto mode without asking, and every
//! other command asks as before.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ApprovalMode, Bytes32, DecidedCall, EngineError};
use galamay_node::allow::{RuleDraft, RuleScope};
use serde_json::json;

fn run(env: &Env, id: &str, program: &str, args: serde_json::Value) -> serde_json::Value {
    let given: Vec<String> = serde_json::from_value(args).unwrap();
    let (program, args) = native(program, &given);
    json!({"id": id, "tool": "proc.run", "args": {"program": program, "args": args, "cwd": env.dir()}})
}

fn draft(program: &str, scope: RuleScope, args: &[&str]) -> RuleDraft {
    RuleDraft {
        program: program.into(),
        scope,
        args: args.iter().map(|s| (*s).to_string()).collect(),
    }
}

async fn ready_env() -> Env {
    let env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env
}

#[tokio::test]
async fn a_command_that_matches_a_rule_runs_in_auto_mode_without_asking() {
    let mut env = ready_env().await;
    env.engine()
        .add_command_rule(draft("hostname", RuleScope::Exact, &[]))
        .unwrap();
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(1, 1, json!([run(&env, "r", "hostname", json!([]))]))
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "r"), "ok", "{text}");
    let tasks = env.engine().live_tasks().await.unwrap();
    let journal = env.engine().journal(&tasks[0].task).await.unwrap();
    let by = serde_json::to_value(&journal[0].allowed_by).unwrap();
    assert_eq!(by["by"], "rule", "{by}");
    assert_eq!(by["rule"], "r1");
    assert_eq!(by["text"], "hostname with no arguments");
    // Its card names the mode, as for every call the mode let through.
    let cards = env.engine().task_cards(&tasks[0].task).await.unwrap();
    assert_eq!(
        serde_json::to_value(&cards[0]).unwrap()["allowed_by_mode"],
        "auto"
    );
    assert_eq!(journal[0].class.as_deref(), Some("safe"));
    env.stop().await;
}

#[tokio::test]
async fn a_command_that_matches_no_rule_asks_as_before() {
    let mut env = ready_env().await;
    env.engine()
        .add_command_rule(draft("hostname", RuleScope::Exact, &["-x"]))
        .unwrap();
    env.engine()
        .add_command_rule(draft("whoami", RuleScope::Exact, &[]))
        .unwrap();
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    // Other arguments, and another program: both ask.
    c.calls(
        1,
        1,
        json!([
            run(&env, "a", "hostname", json!([])),
            run(&env, "b", "whoami", json!(["/all"])),
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    let ids: Vec<&str> = ap["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["call_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["a", "b"], "{ap}");
    env.stop().await;
}

#[tokio::test]
async fn rules_are_looked_at_only_in_auto_mode() {
    for mode in [ApprovalMode::Manual, ApprovalMode::AcceptEdits] {
        let mut env = ready_env().await;
        env.engine()
            .add_command_rule(draft("hostname", RuleScope::Any, &[]))
            .unwrap();
        env.engine().set_mode(mode).await.unwrap();
        let mut c = env.ready(1).await;
        c.calls(1, 1, json!([run(&env, "r", "hostname", json!([]))]))
            .await;
        let ap = c.approval(1).await;
        assert_eq!(ap["calls"][0]["call_id"], "r", "{mode:?}");
        env.stop().await;
    }
}

#[tokio::test]
async fn a_dangerous_command_asks_in_auto_mode_even_with_a_rule_for_it() {
    let mut env = ready_env().await;
    // The user wrote a rule for this exact dangerous command line.
    let (program, args) = native(
        "cmd",
        &["/c", "dir & rd /s /q nothing-here"].map(str::to_owned),
    );
    env.engine()
        .add_command_rule(RuleDraft {
            program,
            scope: RuleScope::Exact,
            args,
        })
        .unwrap();
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([run(
            &env,
            "r",
            "cmd",
            json!(["/c", "dir & rd /s /q nothing-here"])
        )]),
    )
    .await;
    let ap = c.approval(1).await;
    let call = &ap["calls"][0];
    assert_eq!(call["command"]["class"], "dangerous", "{ap}");
    assert!(
        call["reason"].as_str().unwrap().starts_with("Dangerous: "),
        "{ap}"
    );
    env.stop().await;
}

#[tokio::test]
async fn a_dangerous_command_asks_in_every_mode_but_bypass() {
    for mode in [
        ApprovalMode::Manual,
        ApprovalMode::AcceptEdits,
        ApprovalMode::Auto,
    ] {
        let mut env = ready_env().await;
        env.engine().set_mode(mode).await.unwrap();
        let mut c = env.ready(1).await;
        c.calls(
            1,
            1,
            json!([run(
                &env,
                "r",
                "cmd",
                json!(["/c", "rd /s /q nothing-here"])
            )]),
        )
        .await;
        let ap = c.approval(1).await;
        assert_eq!(ap["calls"][0]["command"]["class"], "dangerous", "{mode:?}");
        env.stop().await;
    }
}

#[tokio::test]
async fn the_approval_offers_to_remember_a_command_and_the_rule_then_matches_it() {
    let mut env = ready_env().await;
    let mut c = env.ready(1).await;
    c.calls(1, 1, json!([run(&env, "r", "hostname", json!([]))]))
        .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    let pending = env.engine().pending_approvals().await.unwrap();
    assert_eq!(pending[0].offers.len(), 1);
    assert!(pending[0].offers[0].exact && pending[0].offers[0].any);
    let call = DecidedCall {
        call_id: "r".into(),
        preview: pending[0].calls[0].preview,
    };
    // A token that is not the one shown makes no rule.
    let wrong = DecidedCall {
        call_id: "r".into(),
        preview: Bytes32::new([7; 32]),
    };
    assert!(
        env.engine()
            .allow_command_always(&task, wrong, false)
            .await
            .is_err()
    );
    assert!(env.engine().command_rules().is_empty());
    let rule = env
        .engine()
        .allow_command_always(&task, call.clone(), false)
        .await
        .unwrap();
    let name = if cfg!(windows) {
        "hostname.exe"
    } else {
        "hostname"
    };
    assert_eq!(rule.program, name);
    assert_eq!(rule.scope, RuleScope::Exact);
    assert_eq!(env.engine().command_rules(), std::slice::from_ref(&rule));
    // The other choice makes another rule, and the same choice again the same one.
    let again = env
        .engine()
        .allow_command_always(&task, call, true)
        .await
        .unwrap();
    assert_eq!(again.scope, RuleScope::Any);
    assert_eq!(env.engine().command_rules().len(), 2);
    let same = env
        .engine()
        .allow_command_always(
            &task,
            DecidedCall {
                call_id: "r".into(),
                preview: pending[0].calls[0].preview,
            },
            true,
        )
        .await
        .unwrap();
    assert_eq!(same, again);
    assert_eq!(env.engine().command_rules().len(), 2);
    // Allowing the waiting call once is the user's own decision; the
    // journal says so, and a rule did not make it.
    c.decide(&task, &["r"], true, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "r"), "ok");
    c.deliver(&st).await;
    let journal = env.engine().journal(&task).await.unwrap();
    assert_eq!(
        serde_json::to_value(&journal[0].allowed_by).unwrap(),
        json!({"by": "user"})
    );
    // In Auto mode the same command now runs without asking.
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let st = c
        .step(1, 2, json!([run(&env, "s", "hostname", json!([]))]))
        .await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "s"), "ok");
    env.stop().await;
}

#[tokio::test]
async fn no_rule_is_offered_or_made_for_a_dangerous_command_or_one_that_runs_code() {
    let mut env = ready_env().await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            run(&env, "d", "cmd", json!(["/c", "rd /s /q nothing-here"])),
            run(&env, "e", "cmd", json!(["/c", "echo hi"])),
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    let pending = env.engine().pending_approvals().await.unwrap();
    assert_eq!(pending[0].offers.len(), 2);
    assert!(!pending[0].offers[0].exact && !pending[0].offers[0].any);
    assert!(!pending[0].offers[1].exact && !pending[0].offers[1].any);
    for (i, any) in [(0, false), (0, true), (1, false), (1, true)] {
        let call = DecidedCall {
            call_id: if i == 0 { "d" } else { "e" }.into(),
            preview: pending[0].calls[i].preview,
        };
        let e = env
            .engine()
            .allow_command_always(&task, call, any)
            .await
            .unwrap_err();
        assert!(matches!(e, EngineError::Refused(_)), "{e:?}");
    }
    assert!(env.engine().command_rules().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn removing_a_rule_takes_back_a_command_it_allowed_before_the_batch_started() {
    let mut env = ready_env().await;
    let rule = env
        .engine()
        .add_command_rule(draft("hostname", RuleScope::Any, &[]))
        .unwrap();
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    // `a` is allowed by the rule; `b` asks, so the batch waits.
    c.calls(
        1,
        1,
        json!([
            run(&env, "a", "hostname", json!([])),
            run(&env, "b", "whoami", json!(["/all"])),
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    let ids: Vec<&str> = ap["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["call_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["b"], "{ap}");
    assert!(env.engine().remove_command_rule(&rule.id).await.unwrap());
    let ap = c.approval(1).await;
    let ids: Vec<&str> = ap["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["call_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["a", "b"], "{ap}");
    assert!(!env.engine().remove_command_rule(&rule.id).await.unwrap());
    env.stop().await;
}

#[tokio::test]
async fn rules_survive_a_restart_of_the_engine() {
    let mut env = ready_env().await;
    env.engine()
        .add_command_rule(draft("hostname", RuleScope::Any, &[]))
        .unwrap();
    env.engine()
        .add_command_rule(draft("whoami", RuleScope::Exact, &["/upn"]))
        .unwrap();
    env.engine().remove_command_rule("r1").await.unwrap();
    env.restart().await;
    let rules = env.engine().command_rules();
    assert_eq!(rules.len(), 1);
    assert_eq!(
        (rules[0].id.as_str(), rules[0].program.as_str()),
        ("r2", "whoami")
    );
    env.stop().await;
}
