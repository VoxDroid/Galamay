//! Model-based property tests: random valid operations on a random tree, run
//! as one task, then undone. The tree must come back byte for byte; files the
//! "user" edits in between must keep the user's version and be reported.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;

use common::*;
use galamay_node::{NodeOptions, Status};
use proptest::prelude::*;
use serde_json::json;

/// Distinct even without regard to case, so the model holds on every disk.
const NAMES: &[&str] = &["a", "b", "cc", "é", "日本", "\u{1F600}", "x y", "d.txt"];

type Tree = BTreeMap<String, Option<Vec<u8>>>;

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn dirs(t: &Tree) -> Vec<String> {
    let mut v = vec![String::new()];
    v.extend(
        t.iter()
            .filter(|(_, c)| c.is_none())
            .map(|(k, _)| k.clone()),
    );
    v
}

fn files(t: &Tree) -> Vec<String> {
    t.iter()
        .filter(|(_, c)| c.is_some())
        .map(|(k, _)| k.clone())
        .collect()
}

fn under(k: &str, p: &str) -> bool {
    k == p || k.starts_with(&format!("{p}/"))
}

type Seed = (u8, u32, u32, u32, Vec<u8>);
type Node0 = (u32, usize, bool, Vec<u8>);

fn build_tree(env: &Env, spec: &[Node0]) -> Tree {
    let mut t = Tree::new();
    for (parent, name, is_dir, data) in spec {
        let ds = dirs(&t);
        let dir = &ds[*parent as usize % ds.len()];
        let p = join(dir, NAMES[*name]);
        if t.contains_key(&p) {
            continue;
        }
        if *is_dir {
            fs::create_dir(env.sp(&p)).unwrap();
            t.insert(p, None);
        } else {
            fs::write(env.sp(&p), data).unwrap();
            t.insert(p, Some(data.clone()));
        }
    }
    t
}

/// Turns a seed into a concrete, valid call for the current model and
/// applies it to the model. `None` when the seed does not fit the tree.
fn step(env: &Env, t: &mut Tree, seed: &Seed) -> Option<(String, serde_json::Value)> {
    let (kind, a, b, c, data) = seed;
    let ds = dirs(t);
    let fs_ = files(t);
    let all: Vec<String> = t.keys().cloned().collect();
    let pick = |v: &[String], n: u32| -> Option<String> {
        if v.is_empty() {
            None
        } else {
            Some(v[n as usize % v.len()].clone())
        }
    };
    let name = NAMES[*c as usize % NAMES.len()];
    match kind % 6 {
        0 => {
            let p = join(&pick(&ds, *a)?, name);
            if t.contains_key(&p) {
                return None;
            }
            let content = String::from_utf8_lossy(data).into_owned();
            t.insert(p.clone(), Some(content.clone().into_bytes()));
            Some((
                "fs.write".into(),
                json!({"path": env.p(&p), "content": content}),
            ))
        }
        1 => {
            let p = pick(&fs_, *a)?;
            let content = String::from_utf8_lossy(data).into_owned();
            t.insert(p.clone(), Some(content.clone().into_bytes()));
            Some((
                "fs.write".into(),
                json!({"path": env.p(&p), "content": content, "overwrite": true}),
            ))
        }
        2 => {
            let from = pick(&fs_, *a)?;
            let to = join(&pick(&ds, *b)?, name);
            if t.contains_key(&to) {
                return None;
            }
            let content = t[&from].clone();
            t.insert(to.clone(), content);
            Some((
                "fs.copy".into(),
                json!({"from": env.p(&from), "to": env.p(&to)}),
            ))
        }
        3 => {
            let from = pick(&all, *a)?;
            let dir = pick(&ds, *b)?;
            if under(&dir, &from) {
                return None;
            }
            let to = join(&dir, name);
            if t.contains_key(&to) {
                return None;
            }
            let moved: Vec<(String, Option<Vec<u8>>)> = t
                .iter()
                .filter(|(k, _)| under(k, &from))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            for (k, v) in moved {
                t.remove(&k);
                t.insert(format!("{to}{}", &k[from.len()..]), v);
            }
            Some((
                "fs.move".into(),
                json!({"from": env.p(&from), "to": env.p(&to)}),
            ))
        }
        4 => {
            let p = pick(&all, *a)?;
            t.retain(|k, _| !under(k, &p));
            Some(("fs.delete".into(), json!({"path": env.p(&p)})))
        }
        _ => {
            let base = join(&pick(&ds, *a)?, name);
            let p = if b % 2 == 0 {
                base.clone()
            } else {
                join(&base, NAMES[*b as usize % NAMES.len()])
            };
            if t.contains_key(&p) || (p != base && t.get(&base).is_some_and(|v| v.is_some())) {
                return None;
            }
            if p != base && !t.contains_key(&base) {
                t.insert(base, None);
            }
            t.insert(p.clone(), None);
            Some(("fs.mkdir".into(), json!({"path": env.p(&p)})))
        }
    }
}

/// Runs every seed as one task and checks the disk against the model after
/// each call. Returns the initial and the final tree.
fn run_model(env: &Env, spec: &[Node0], seeds: &[Seed]) -> (Tree, Tree, usize) {
    let mut t = build_tree(env, spec);
    let initial = snapshot(&env.scope);
    assert_eq!(initial, t);
    let mut ran = 0;
    for (i, seed) in seeds.iter().enumerate() {
        let Some((tool, args)) = step(env, &mut t, seed) else {
            continue;
        };
        let o = env.run("t", &[req(&format!("c{i}"), &tool, args.clone())]);
        assert_eq!(o[0].status, Status::Ok, "{tool} {args}: {}", o[0].body);
        assert_eq!(snapshot(&env.scope), t, "after {tool} {args}");
        ran += 1;
    }
    (initial, t, ran)
}

fn seeds() -> impl Strategy<Value = Vec<Seed>> {
    prop::collection::vec(
        (
            0u8..6,
            any::<u32>(),
            any::<u32>(),
            any::<u32>(),
            prop::collection::vec(any::<u8>(), 0..48),
        ),
        1..24,
    )
}

fn tree_spec() -> impl Strategy<Value = Vec<Node0>> {
    prop::collection::vec(
        (
            any::<u32>(),
            0..NAMES.len(),
            any::<bool>(),
            prop::collection::vec(any::<u8>(), 0..48),
        ),
        0..12,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn undo_restores_the_tree_byte_for_byte(spec in tree_spec(), seeds in seeds()) {
        let env = Env::new();
        let (initial, _, ran) = run_model(&env, &spec, &seeds);
        prop_assume!(ran > 0);
        let r = env.node.undo("t", None).unwrap();
        prop_assert!(r.failed.is_empty(), "{:?}", r.failed);
        prop_assert_eq!(snapshot(&env.scope), initial);
        assert_no_temps(&env.scope);
    }

    #[test]
    fn undo_keeps_files_the_user_edited_and_reports_them(
        spec in tree_spec(),
        seeds in seeds(),
        picks in prop::collection::vec(any::<u32>(), 1..4),
    ) {
        let env = Env::new();
        let (initial, after, _) = run_model(&env, &spec, &seeds);
        // Files the task created or changed.
        let touched: Vec<String> = after
            .iter()
            .filter(|(k, v)| v.is_some() && initial.get(*k) != Some(*v))
            .map(|(k, _)| k.clone())
            .collect();
        prop_assume!(!touched.is_empty());
        let mut edited: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for p in picks {
            let k = touched[p as usize % touched.len()].clone();
            let mut content = fs::read(env.sp(&k)).unwrap();
            content.extend_from_slice(b" + the user's edit");
            fs::write(env.sp(&k), &content).unwrap();
            edited.insert(k, content);
        }
        let r = env.node.undo("t", None).unwrap();
        for (k, content) in &edited {
            prop_assert_eq!(&fs::read(env.sp(k)).unwrap(), content, "{} lost the user's edit", k);
            let shown = env.p(k);
            prop_assert!(
                r.failed.iter().any(|f| shown == f.path || shown.starts_with(&format!("{}/", f.path))),
                "{} not reported: {:?}", k, r.failed
            );
        }
        assert_no_temps(&env.scope);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn undo_restores_the_tree_when_every_move_crosses_volumes(spec in tree_spec(), seeds in seeds()) {
        let env = Env::with(NodeOptions { force_copy_moves: true, ..NodeOptions::default() });
        let (initial, _, ran) = run_model(&env, &spec, &seeds);
        prop_assume!(ran > 0);
        let r = env.node.undo("t", None).unwrap();
        prop_assert!(r.failed.is_empty(), "{:?}", r.failed);
        prop_assert_eq!(snapshot(&env.scope), initial);
        assert_no_temps(&env.scope);
    }
}
