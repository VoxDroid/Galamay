//! Failures on demand, so that a test can see what Galamay does when a disk is
//! full, a file vanishes between two steps or the system refuses something.
//!
//! The program asks [`at`] right before a step that can fail. In a program that
//! is built for use, the answer is always that nothing is wrong, and the
//! compiler leaves nothing of the question. Only with the feature `faults`,
//! which nothing but the tests' own dependencies switch on, can a test arm a
//! point with [`arm`].
//!
//! A point is armed for one folder: tests run side by side, and each has its
//! own.

/// Whether the step called `point` on `path` is to fail now.
#[cfg(not(feature = "faults"))]
#[inline(always)]
pub fn at(_point: &'static str, _path: &std::path::Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(feature = "faults")]
pub use on::{Armed, arm, arm_os, at};

#[cfg(feature = "faults")]
mod on {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard, PoisonError};

    struct Trap {
        id: u64,
        point: &'static str,
        under: PathBuf,
        /// How many more times the point passes before it fails.
        passes: usize,
        kind: io::ErrorKind,
        /// The system's own error number, when the failure is to carry one.
        os: Option<i32>,
        fired: usize,
    }

    struct Traps {
        next: u64,
        set: Vec<Trap>,
    }

    static TRAPS: Mutex<Traps> = Mutex::new(Traps {
        next: 0,
        set: Vec::new(),
    });

    fn traps() -> MutexGuard<'static, Traps> {
        TRAPS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A point that is armed until this is dropped.
    #[must_use = "the point is armed only while this lives"]
    pub struct Armed(u64);

    impl Armed {
        /// How many times the point failed so far.
        pub fn fired(&self) -> usize {
            traps()
                .set
                .iter()
                .find(|t| t.id == self.0)
                .map_or(0, |t| t.fired)
        }
    }

    impl Drop for Armed {
        fn drop(&mut self) {
            traps().set.retain(|t| t.id != self.0);
        }
    }

    /// Makes the step `point` fail with `kind` for every path in `under`, after
    /// it has passed `passes` times there. It goes on failing until the answer
    /// is dropped.
    pub fn arm(point: &'static str, under: &Path, passes: usize, kind: io::ErrorKind) -> Armed {
        set(point, under, passes, kind, None)
    }

    /// Like [`arm`], but the step fails with the system's error number `code`,
    /// for a place that asks which error it was.
    pub fn arm_os(point: &'static str, under: &Path, passes: usize, code: i32) -> Armed {
        set(point, under, passes, io::ErrorKind::Other, Some(code))
    }

    fn set(
        point: &'static str,
        under: &Path,
        passes: usize,
        kind: io::ErrorKind,
        os: Option<i32>,
    ) -> Armed {
        let mut all = traps();
        all.next += 1;
        let id = all.next;
        all.set.push(Trap {
            id,
            point,
            under: under.to_path_buf(),
            passes,
            kind,
            os,
            fired: 0,
        });
        Armed(id)
    }

    /// Whether the step called `point` on `path` is to fail now.
    pub fn at(point: &'static str, path: &Path) -> io::Result<()> {
        let mut all = traps();
        for t in &mut all.set {
            if t.point != point || !path.starts_with(&t.under) {
                continue;
            }
            if t.passes > 0 {
                t.passes -= 1;
                continue;
            }
            t.fired += 1;
            return Err(match t.os {
                Some(code) => io::Error::from_raw_os_error(code),
                None => io::Error::new(t.kind, format!("{point} failed (test)")),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::path::Path;

    #[test]
    fn an_armed_point_fails_in_its_folder_only_and_only_while_it_is_armed() {
        let mine = Path::new("a").join("mine");
        let file = mine.join("f.txt");
        let armed = arm("fault.test", &mine, 1, io::ErrorKind::StorageFull);
        at("fault.test", &file).unwrap();
        let e = at("fault.test", &file).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::StorageFull);
        assert_eq!(e.to_string(), "fault.test failed (test)");
        at("fault.test", &Path::new("a").join("other")).unwrap();
        at("fault.other", &file).unwrap();
        assert!(at("fault.test", &file).is_err());
        assert_eq!(armed.fired(), 2);
        drop(armed);
        at("fault.test", &file).unwrap();
        let _armed = arm_os("fault.test", &mine, 0, 32);
        assert_eq!(
            at("fault.test", &file).unwrap_err().raw_os_error(),
            Some(32)
        );
    }
}
