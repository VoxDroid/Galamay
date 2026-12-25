//! The TCP ports that processes listen on (section 6, `proc.ports`), and
//! which of them belong to a process Galamay started.
//!
//! Two maintained crates do the reading, so this file has no system calls of
//! its own: `listeners` (MIT) gives each listening TCP socket with the id
//! and name of the process that owns it, and `sysinfo` (MIT) gives the
//! parent of each process, to tell what a process Galamay started has
//! started in turn.

use std::collections::HashMap;

/// A TCP socket in the listening state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listening {
    pub port: u16,
    /// The address it listens on, such as `127.0.0.1` or `::`.
    pub address: String,
    /// The process id that owns the socket.
    pub pid: u32,
    /// The program's file name.
    pub name: String,
}

/// Every TCP socket that listens, oldest port first. A socket whose owner
/// cannot be read is not listed.
pub(crate) fn listening() -> Vec<Listening> {
    let all = listeners::get_all().unwrap_or_default();
    let mut out: Vec<Listening> = all
        .into_iter()
        .filter(|l| {
            l.protocol == listeners::Protocol::TCP && l.state == listeners::SocketState::Listen
        })
        .map(|l| Listening {
            port: l.socket.port(),
            address: l.socket.ip().to_string(),
            pid: l.process.pid,
            name: l.process.name,
        })
        .collect();
    out.sort_by(|a, b| (a.port, &a.address, a.pid).cmp(&(b.port, &b.address, b.pid)));
    out.dedup();
    out
}

/// Who started whom, as the system knows it now.
#[derive(Debug, Default)]
pub(crate) struct Tree {
    /// Process id to its parent's id and its own start time (seconds).
    nodes: HashMap<u32, (Option<u32>, u64)>,
}

impl Tree {
    /// Reads every process.
    pub(crate) fn read() -> Tree {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        // sysinfo 0.40 can fail to start; with no tree no process is taken
        // for a child of another, so nothing extra is ever stopped.
        System::new()
            .map(|mut sys| {
                sys.refresh_processes_specifics(
                    ProcessesToUpdate::All,
                    true,
                    ProcessRefreshKind::nothing(),
                );
                let nodes = sys
                    .processes()
                    .iter()
                    .map(|(pid, p)| {
                        (
                            pid.as_u32(),
                            (p.parent().map(sysinfo::Pid::as_u32), p.start_time()),
                        )
                    })
                    .collect();
                Tree { nodes }
            })
            .unwrap_or_default()
    }

    /// A tree from given parents, for tests: `(pid, parent, start)`.
    #[cfg(test)]
    pub(crate) fn of(list: &[(u32, Option<u32>, u64)]) -> Tree {
        Tree {
            nodes: list.iter().map(|&(p, par, s)| (p, (par, s))).collect(),
        }
    }

    /// Whether `pid` is `root` or was started, directly or not, by it. A
    /// parent counts only if it started before its child, so a process id
    /// the system gave to another program after the real parent ended is
    /// not taken for it.
    pub(crate) fn within(&self, pid: u32, root: u32) -> bool {
        let mut at = pid;
        // The chain is short; the limit only stops a loop in odd data.
        for _ in 0..64 {
            if at == root {
                return true;
            }
            let Some(&(Some(parent), start)) = self.nodes.get(&at) else {
                return false;
            };
            let Some(&(_, parent_start)) = self.nodes.get(&parent) else {
                return false;
            };
            if parent_start > start || parent == at {
                return false;
            }
            at = parent;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_within_its_root_and_what_the_root_started() {
        let t = Tree::of(&[
            (10, Some(1), 100),
            (11, Some(10), 110),
            (12, Some(11), 120),
            (20, Some(1), 105),
            (1, None, 0),
        ]);
        assert!(t.within(10, 10));
        assert!(t.within(11, 10));
        assert!(t.within(12, 10));
        assert!(!t.within(20, 10));
        assert!(!t.within(10, 12));
        assert!(!t.within(99, 10));
    }

    #[test]
    fn a_reused_process_id_is_not_taken_for_the_parent() {
        // 11 says its parent is 10, but 10 started after 11: the id was
        // given again to a newer program.
        let t = Tree::of(&[(10, Some(1), 500), (11, Some(10), 110), (1, None, 0)]);
        assert!(!t.within(11, 10));
        // A loop in the data ends.
        let t = Tree::of(&[(1, Some(2), 5), (2, Some(1), 5)]);
        assert!(!t.within(1, 9));
    }

    #[test]
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    fn this_program_is_in_the_tree_and_a_listening_socket_is_found() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let found = listening();
        let mine = found.iter().find(|x| x.port == port).expect("the socket");
        assert_eq!(mine.pid, std::process::id());
        assert!(Tree::read().within(std::process::id(), std::process::id()));
    }

    #[test]
    fn a_process_whose_parent_has_ended_belongs_to_nothing_else() {
        // 11 says its parent is 10, and 10 is not in the list any more.
        let t = Tree::of(&[(11, Some(10), 110), (9, None, 0)]);
        assert!(!t.within(11, 9));
        assert!(!t.within(11, 10));
        assert!(t.within(11, 11));
    }

    #[test]
    fn a_process_that_is_listed_as_its_own_parent_ends_the_search() {
        let t = Tree::of(&[(5, Some(5), 10)]);
        assert!(!t.within(5, 9));
        assert!(t.within(5, 5));
    }
}
