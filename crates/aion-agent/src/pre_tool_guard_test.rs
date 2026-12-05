use std::sync::{Arc, Mutex};

use aion_compact::CompactLevel;
use aion_protocol::ToolApprovalManager;
use aion_protocol::events::{ProtocolEvent, ToolStatus};
use aion_protocol::writer::ProtocolEmitter;
use aion_tools::registry::ToolRegistry;
use aion_tools::write::WriteTool;
use aion_types::message::ContentBlock;
use serde_json::{Value, json};
use tempfile::tempdir;

use crate::confirm::ToolConfirmer;
use crate::orchestration::{execute_tool_calls_with_approval_and_output_limit, execute_tool_calls_with_output_limit};
use crate::pre_tool_guard::{PreToolGuard, PreToolGuardDecision};

struct DenyWriteOutsidePrefix {
    allowed_prefix: String,
}

impl PreToolGuard for DenyWriteOutsidePrefix {
    fn check(&self, tool_name: &str, input: &Value) -> PreToolGuardDecision {
        if tool_name != "Write" {
            return PreToolGuardDecision::Allow;
        }
        let path = input.get("file_path").and_then(Value::as_str).unwrap_or("");
        if path.starts_with(&self.allowed_prefix) {
            PreToolGuardDecision::Allow
        } else {
            PreToolGuardDecision::Deny(format!("TEAM_WRITE_OUT_OF_SCOPE: cannot write {path}"))
        }
    }
}

struct RecordingEmitter {
    tool_results: Mutex<Vec<(String, bool, String)>>,
}

impl RecordingEmitter {
    fn new() -> Self {
        Self {
            tool_results: Mutex::new(Vec::new()),
        }
    }

    fn tool_results(&self) -> Vec<(String, bool, String)> {
        self.tool_results.lock().expect("lock emitter").clone()
    }
}

impl ProtocolEmitter for RecordingEmitter {
    fn emit(&self, event: &ProtocolEvent) -> std::io::Result<()> {
        if let ProtocolEvent::ToolResult {
            call_id,
            status,
            output,
            ..
        } = event
        {
            self.tool_results.lock().expect("lock emitter").push((
                call_id.clone(),
                matches!(status, ToolStatus::Error),
                output.clone(),
            ));
        }
        Ok(())
    }
}

#[tokio::test]
async fn pre_tool_guard_blocks_write_in_auto_approve_protocol_mode_before_disk_touch() {
    let dir = tempdir().expect("create tempdir");
    let allowed_dir = dir.path().join("allowed");
    let blocked_file = dir.path().join("blocked.c");
    let allowed_file = allowed_dir.join("ok.c");

    let mut registry = ToolRegistry::new();
    registry.register(Box::new(WriteTool::new(None)));

    let guard = DenyWriteOutsidePrefix {
        allowed_prefix: allowed_dir.to_string_lossy().into_owned(),
    };
    let approval = Arc::new(ToolApprovalManager::new());
    let emitter = Arc::new(RecordingEmitter::new());
    let writer: Arc<dyn ProtocolEmitter> = emitter.clone();

    let calls = vec![
        ContentBlock::ToolUse {
            id: "call_denied".to_string(),
            name: "Write".to_string(),
            input: json!({
                "file_path": blocked_file.to_string_lossy(),
                "content": "int bad = 1;"
            }),
            extra: None,
        },
        ContentBlock::ToolUse {
            id: "call_allowed".to_string(),
            name: "Write".to_string(),
            input: json!({
                "file_path": allowed_file.to_string_lossy(),
                "content": "int ok = 1;"
            }),
            extra: None,
        },
    ];

    let outcome = execute_tool_calls_with_approval_and_output_limit(
        &registry,
        &calls,
        &approval,
        &writer,
        "msg-1",
        true,
        &[],
        None,
        Some(&guard),
        CompactLevel::Off,
        false,
        10_000,
    )
    .await
    .expect("execute calls");

    assert_eq!(outcome.results.len(), 2);
    match &outcome.results[0] {
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => {
            assert_eq!(tool_use_id, "call_denied");
            assert!(*is_error);
            assert!(content.contains("TEAM_WRITE_OUT_OF_SCOPE"));
        }
        other => panic!("expected error ToolResult, got {other:?}"),
    }
    assert!(!blocked_file.exists(), "denied file must never be written");

    match &outcome.results[1] {
        ContentBlock::ToolResult {
            tool_use_id, is_error, ..
        } => {
            assert_eq!(tool_use_id, "call_allowed");
            assert!(!is_error);
        }
        other => panic!("expected ok ToolResult, got {other:?}"),
    }
    assert_eq!(
        std::fs::read_to_string(&allowed_file).expect("read allowed"),
        "int ok = 1;"
    );

    let emitted = emitter.tool_results();
    assert!(
        emitted
            .iter()
            .any(|(call_id, is_error, output)| call_id == "call_denied"
                && *is_error
                && output.contains("TEAM_WRITE_OUT_OF_SCOPE"))
    );
}

#[tokio::test]
async fn pre_tool_guard_blocks_write_in_non_approval_mode() {
    let dir = tempdir().expect("create tempdir");
    let blocked_file = dir.path().join("blocked.c");

    let mut registry = ToolRegistry::new();
    registry.register(Box::new(WriteTool::new(None)));

    let guard = DenyWriteOutsidePrefix {
        allowed_prefix: dir.path().join("only_here").to_string_lossy().into_owned(),
    };
    let confirmer = Arc::new(Mutex::new(ToolConfirmer::new(true, Vec::new())));
    let calls = vec![ContentBlock::ToolUse {
        id: "call_1".to_string(),
        name: "Write".to_string(),
        input: json!({
            "file_path": blocked_file.to_string_lossy(),
            "content": "forbidden"
        }),
        extra: None,
    }];

    let outcome = execute_tool_calls_with_output_limit(
        &registry,
        &calls,
        &confirmer,
        None,
        Some(&guard),
        CompactLevel::Off,
        false,
        10_000,
    )
    .await
    .expect("execute calls");

    assert!(!blocked_file.exists());
    match &outcome.results[0] {
        ContentBlock::ToolResult { is_error, content, .. } => {
            assert!(*is_error);
            assert!(content.contains("TEAM_WRITE_OUT_OF_SCOPE"));
        }
        other => panic!("expected ToolResult, got {other:?}"),
    }
}
