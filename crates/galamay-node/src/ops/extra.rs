//! Running the extra tools the node runs itself (`sqlite.*`) and journaling
//! the ones the engine runs (`sys.info`, the clipboard, the screen).

use super::{Fail, OpResult};
use crate::db::OpRecord;
use crate::extras::SqliteAction;
use crate::node::Inner;
use crate::sqlite::{self, QueryLimits};
use crate::types::Request;

impl Inner {
    /// `sqlite.query` and `sqlite.schema`.
    pub(super) fn op_sqlite(&self, task: &str, a: &SqliteAction) -> Result<String, Fail> {
        let limits = QueryLimits::default();
        let out = match a {
            SqliteAction::Query {
                path,
                sql,
                offset,
                rows,
            } => sqlite::query(&self.data_dir, path, sql, *offset, *rows, limits),
            SqliteAction::Schema { path, table } => {
                sqlite::schema(&self.data_dir, path, table.as_deref(), limits)
            }
        }
        .map_err(Fail::new)?;
        self.taint_for(task, &crate::paths::display(a.path()))?;
        Ok(out)
    }

    /// An extra tool the engine runs: the journal row is written (and stays
    /// pending until [`crate::Node::external_ended`]) and the engine is
    /// handed what it needs. The row names the tool and `note`, never the
    /// content (the text put on the clipboard, for one).
    pub(super) fn op_extra(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        tool: String,
        arguments: serde_json::Value,
        note: String,
    ) -> OpResult {
        let rec = OpRecord::External {
            server: "Galamay".to_owned(),
            tool: tool.clone(),
            arguments: note,
            end: None,
        };
        // First, so that a failure leaves no row of a call that never ran.
        if crate::tools::taints(&tool) {
            self.db.set_tainted(task).map_err(|e| {
                Fail::new(format!(
                    "Galamay could not record this call in its journal, so it did not run it. {e}"
                ))
            })?;
        }
        let (_, step) = self.begin(task, r, summary, &rec, None)?;
        self.external_starts.push(crate::types::ExternalStart {
            task: task.to_string(),
            call_id: r.id.clone(),
            step,
            server: "Galamay".to_owned(),
            tool,
            arguments,
        });
        Ok((String::new(), Some(step)))
    }
}
