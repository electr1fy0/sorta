use serde_json::json;

use crate::Plan;
use crate::hash::sha256;

/// Names what a plan would do, so a later command can prove it means the same changes.
///
/// Two plans for an unchanged folder have different ids and times but the same token.
pub fn review_token(plan: &Plan) -> String {
    let operations: Vec<_> =
        plan.operations.iter().map(|op| json!([op.kind, op.source, op.destination, op.fingerprint])).collect();
    let root = [plan.root_fingerprint.device, plan.root_fingerprint.inode];
    let reviewed = json!([1, plan.root, plan.mode, plan.undo_of, root, operations]);
    sha256(reviewed.to_string())[..16].to_owned()
}
