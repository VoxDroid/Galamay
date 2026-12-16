//! `fs.patch` and `notebook.edit` (section 6): changes to several files that
//! take effect together or not at all.

use super::{Fail, OpResult};
use crate::node::Inner;
use crate::paths::display;
use crate::policy::FileOp;
use crate::types::Request;

impl Inner {
    /// Makes the changes in turn, one journal row each; the rows after the
    /// first carry the first one's step, so one undo of that step reverses
    /// them all. If one fails, those already made are put back at once.
    pub(super) fn op_changes(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        intro: &str,
        ops: &[FileOp],
    ) -> OpResult {
        let mut first: Option<u32> = None;
        let mut lines: Vec<String> = Vec::new();
        for (i, op) in ops.iter().enumerate() {
            let part = if ops.len() > 1 {
                format!(
                    "{summary} (file {} of {}: {})",
                    i + 1,
                    ops.len(),
                    display(op.path())
                )
            } else {
                summary.to_string()
            };
            let done = match op {
                FileOp::Modify { path, content, .. } => {
                    self.op_overwrite(task, r, &part, path, content, first)
                }
                FileOp::Create { path, content, .. } => {
                    self.op_write_new(task, r, &part, path, content, first)
                }
                FileOp::Remove { path, .. } => self.op_delete(task, r, &part, path, first),
            };
            match done {
                Ok((_, step)) => {
                    if first.is_none() {
                        first = step;
                    }
                    lines.push(format!("- {}: {}", display(op.path()), op.stat()));
                }
                Err(e) => {
                    let Some(n) = first.filter(|_| i > 0) else {
                        return Err(e);
                    };
                    let back = match self.undo(task, Some(n)) {
                        Ok(rep) if rep.restored as usize == i => format!(
                            " The {i} files changed before it were put back as they were, so nothing was changed."
                        ),
                        Ok(_) | Err(_) => format!(
                            " The {i} files changed before it could not all be put back; they may stay changed. Undo step {n} to try again."
                        ),
                    };
                    return Err(Fail {
                        body: format!("{}{back}", e.body),
                        step: Some(n),
                    });
                }
            }
        }
        Ok((
            format!(
                "{intro}\n{}\nThe old content is saved; one undo of this step puts everything back.",
                lines.join("\n")
            ),
            first,
        ))
    }
}
