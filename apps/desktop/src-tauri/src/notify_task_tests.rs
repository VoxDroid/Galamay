//! The news of tasks, the words added for the tray and the notifications, and
//! what they are where the window gave none.

use std::time::{Duration, Instant};

use galamay_engine::TaskState;

use super::tests::words;
use super::*;

#[test]
fn a_long_task_that_ended_is_news_and_a_short_one_or_a_stop_is_not() {
    let start = Instant::now();
    let after = |secs| start + Duration::from_secs(secs);
    let mut t = TaskTimes::default();
    for (end, secs, want) in [
        (TaskState::Done, 31, Some(TaskNews::Finished)),
        (TaskState::Done, 30, None),
        (TaskState::Failed, 31, Some(TaskNews::StoppedEarly)),
        (TaskState::Failed, 2, None),
        (TaskState::Stopped, 90, None),
    ] {
        assert_eq!(t.news("t", TaskState::Running, start), None);
        // Waiting in between does not start the count again.
        assert_eq!(t.news("t", TaskState::WaitingApproval, after(1)), None);
        assert_eq!(t.news("t", end, after(secs)), want, "{end:?} {secs}");
        // It is forgotten with its end.
        assert_eq!(t.news("t", TaskState::Done, after(999)), None);
    }
}

#[test]
fn a_task_is_told_as_paused_each_time_it_turns_so() {
    let now = Instant::now();
    let mut t = TaskTimes::default();
    let paused = Some(TaskNews::Paused);
    assert_eq!(t.news("t", TaskState::Running, now), None);
    assert_eq!(t.news("t", TaskState::Paused, now), paused);
    assert_eq!(t.news("t", TaskState::Paused, now), None, "once");
    assert_eq!(t.news("t", TaskState::Running, now), None);
    assert_eq!(t.news("t", TaskState::Paused, now), paused);
    // One first seen paused is told too, and two are told apart.
    assert_eq!(t.news("u", TaskState::Paused, now), paused);
}

#[test]
fn the_added_words_are_the_windows_and_english_where_it_gave_none() {
    let w = words();
    let mut none = words();
    for word in [
        &mut none.stop_all,
        &mut none.still_here,
        &mut none.working,
        &mut none.finished,
        &mut none.stopped_early,
        &mut none.paused,
    ] {
        word.clear();
    }
    for given in [None, Some(&none)] {
        assert_eq!(stop_all_text(given), "Stop everything");
        assert_eq!(
            still_here_text(given),
            "Galamay is still running here. Quit it from this icon."
        );
        assert_eq!(
            task_text(TaskNews::Finished, given),
            "The AI finished a task."
        );
        assert_eq!(
            task_text(TaskNews::StoppedEarly, given),
            "A task of the AI stopped early."
        );
        assert_eq!(
            task_text(TaskNews::Paused, given),
            "A task of the AI is paused. Open Galamay to see why."
        );
    }
    assert_eq!(stop_all_text(Some(&w)), "Alles anhalten");
    assert_eq!(still_here_text(Some(&w)), "Noch da");
    assert_eq!(task_text(TaskNews::Finished, Some(&w)), "Fertig");
    assert_eq!(task_text(TaskNews::StoppedEarly, Some(&w)), "Abgebrochen");
    assert_eq!(task_text(TaskNews::Paused, Some(&w)), "Angehalten");
    assert_eq!(with_working("Galamay", None), "Galamay. The AI is working");
    assert_eq!(with_working("Galamay", Some(&w)), "Galamay\nArbeitet");
    assert_eq!(
        with_working("Galamay", Some(&none)),
        "Galamay\nThe AI is working"
    );
}

#[test]
fn words_from_a_window_that_knows_fewer_are_read_and_bad_new_ones_refused() {
    let older = serde_json::json!({
        "open": "a", "quit": "b", "waiting": vec!["c"; 100], "tip": vec!["d"; 100],
        "running": vec!["e"; 100], "modes": {}, "process": "f", "schedule": "g",
    });
    let read: NativeWords = serde_json::from_value(older).unwrap();
    assert!(read.check().is_ok());
    assert_eq!(read.stop_all, "");
    for spoil in [
        (|w| w.stop_all = "a\nb".into()) as fn(&mut NativeWords),
        |w| w.paused = "x".repeat(MAX_WORDS + 1),
    ] {
        let mut w = words();
        spoil(&mut w);
        assert!(w.check().is_err());
    }
}
