//! Running the tools that the model asked for.

use super::ChatError;
use super::turn::unsaved;
use super::types::{Done, MessageMeta, ToolUse, Turn, TurnEvent};
use crate::models::ToolCall;
use crate::store::Store;
use crate::tools::{ToolError, ToolResult, ToolSet};
use futures::future::join_all;

pub(super) const STOPPED: &str = "stopped by the user";

/// Every call gets an answer, in the order of the model: some providers refuse a chat with a
/// call that has none. What was run and shown goes into `meta`. Back comes what the tools
/// say they saved or the user declined.
pub(super) async fn run_calls(
    turn: &Turn,
    store: &Store,
    tools: &ToolSet,
    calls: &[ToolCall],
    meta: &mut MessageMeta,
) -> Result<Vec<(String, Done)>, ChatError> {
    let mut done = Vec::new();
    let offered = tools.offered(&turn.flags);
    let read_only = |c: &ToolCall| offered.iter().any(|d| d.name == c.fn_name && d.read_only);
    // Reading tools next to each other run together, the others one by one.
    for batch in calls.chunk_by(|a, b| read_only(a) && read_only(b)) {
        let results: Vec<ToolResult> = if turn.cancel.stopped() {
            batch.iter().map(|_| Err(ToolError::new(STOPPED))).collect()
        } else {
            for call in batch {
                turn.send(TurnEvent::Tool {
                    id: call.call_id.clone(),
                    name: call.fn_name.clone(),
                    args: call.fn_arguments.clone(),
                });
            }
            let run = |c: &ToolCall| {
                let (name, args) = (c.fn_name.clone(), c.fn_arguments.clone());
                async move { tools.run(turn, &name, args).await }
            };
            let all = join_all(batch.iter().map(run));
            // A tool that reads can be dropped; one that changes data is finished, and asks
            // `Cancel::stopped` itself before it saves.
            let results = if read_only(&batch[0]) || batch[0].fn_name == "fetch_url" {
                tokio::select! {
                    biased;
                    () = turn.cancel.wait() => {
                        batch.iter().map(|_| Err(ToolError::new(STOPPED))).collect()
                    }
                    results = all => results,
                }
            } else {
                all.await
            };
            // Before anyone gets to see what the tools found.
            store
                .save_flags(&turn.chat_id, &turn.flags)
                .map_err(unsaved)?;
            results
        };
        for (call, result) in batch.iter().zip(results) {
            let ok = result.is_ok();
            let text = result.unwrap_or_else(|e| e.text);
            turn.send(TurnEvent::ToolDone {
                id: call.call_id.clone(),
                ok,
                text: text.clone(),
            });
            meta.tools.push(ToolUse {
                id: call.call_id.clone(),
                name: call.fn_name.clone(),
                args: call.fn_arguments.clone(),
                ok,
                text,
            });
        }
        // A tool that changes data runs alone, so this is of that call.
        let name = &batch[0].fn_name;
        done.extend(turn.take_done().into_iter().map(|d| (name.clone(), d)));
        meta.blocks.extend(turn.take_shown());
        meta.answers.extend(turn.take_unsaved());
    }
    Ok(done)
}
