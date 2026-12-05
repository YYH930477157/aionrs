use serde_json::Value;

/// Decision returned by a host-supplied [`PreToolGuard`] immediately before a
/// tool is approved or executed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreToolGuardDecision {
    /// Permit the tool call to proceed through normal approval and execution.
    Allow,
    /// Block the tool call before approval or execution and return the given
    /// diagnostic message to the model as an error `ToolResult`.
    Deny(String),
}

/// Host-registered synchronous gate evaluated before every tool call,
/// including in auto-approve / YOLO sessions.
///
/// Hosts use this seam to enforce runtime boundaries (such as workspace or
/// file-ownership write scopes) without coupling `aion-agent` to host-specific
/// domain concepts.
pub trait PreToolGuard: Send + Sync {
    fn check(&self, tool_name: &str, input: &Value) -> PreToolGuardDecision;
}

#[cfg(test)]
#[path = "pre_tool_guard_test.rs"]
mod pre_tool_guard_test;
