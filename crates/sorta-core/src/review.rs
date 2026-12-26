use serde_json::json;

use crate::Plan;
use crate::hash::sha256;

/// Names what a plan would do, so a later command can prove it means the same changes.
///
/// Two plans for an unchanged folder have different ids and times but the same token.
pub fn review_token(plan: &Plan) -> String {
    let mut operations = plan.operations.clone();
    for op in &mut operations {
        op.id.clear();
    }
    let root = [plan.root_fingerprint.device, plan.root_fingerprint.inode];
    let reviewed = json!([
        2,
        plan.root,
        plan.mode,
        plan.undo_of,
        root,
        operations,
        plan.into,
        plan.dropped,
        plan.duplicate_groups,
        plan.folder_copies
    ]);
    sha256(reviewed.to_string())[..16].to_owned()
}
