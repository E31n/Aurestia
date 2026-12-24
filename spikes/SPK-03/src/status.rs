//! Small integers cross the wasm boundary without string allocation.
pub const INVALID: u32 = 0;
pub const RETURNED: u32 = 1;
pub const EXCEPTION: u32 = 2;
pub const LIMIT: u32 = 3;
pub const INTERRUPTED: u32 = 4;
pub const DENIED: u32 = 5;
pub const CUT: u32 = 6;
pub const REJECTED: u32 = 7;
pub const RENDERED: u32 = 8;
pub const TRAP: u32 = 9;
pub const FUEL: u32 = 10;
pub const TERMINATED: u32 = 11;
pub const LOOP_CAP: u32 = 12;
pub const DEPTH_CAP: u32 = 13;
pub const STACK_CAP: u32 = 14;
pub const EXPOSED: u32 = 15;
pub const MODULE_ERROR: u32 = 16;
pub const EPOCH: u32 = 17;

pub fn label(code: u32) -> &'static str {
    match code {
        RETURNED => "returned",
        EXCEPTION => "exception",
        LIMIT => "limit",
        INTERRUPTED => "interrupted",
        DENIED => "denied",
        CUT => "cut",
        REJECTED => "rejected",
        RENDERED => "rendered",
        TRAP => "trap",
        FUEL => "fuel",
        TERMINATED => "terminated",
        LOOP_CAP => "loop-cap",
        DEPTH_CAP => "depth-cap",
        STACK_CAP => "stack-cap",
        EXPOSED => "exposed",
        MODULE_ERROR => "module-error",
        EPOCH => "epoch",
        _ => "invalid",
    }
}
