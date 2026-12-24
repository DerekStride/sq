use sift_queue::queue::{parse_priority_value, Item, Queue, Source, UpdateAttrs};
use std::collections::HashSet;

use tempfile::TempDir;

fn test_queue(dir: &TempDir) -> Queue {
    let path = dir.path().join("queue.jsonl");
    Queue::new(path)
}

// ── JSONL Parsing + Serialization Tests ─────────────────────────────────────

#[test]
fn test_parse_minimal_item() {
    let json = r#"{"id":"abc","status":"pending","sources":[{"type":"text","content":"Hello world"}],"metadata":{},"created_at":"2025-01-01T12:00:00.000Z","updated_at":"2025-01-01T12:00:00.000Z"}"#;
    let item: Item = serde_json::from_str(json).unwrap();
    assert_eq!(item.id, "abc");
    assert_eq!(item.status, "pending");
    assert!(item.title.is_none());
    assert!(item.description.is_none());
    assert_eq!(item.sources.len(), 1);
    assert_eq!(item.sources[0].type_, "text");
    assert_eq!(item.sources[0].content.as_deref(), Some("Hello world"));
    assert!(item.blocked_by.is_empty());
    assert!(item.errors.is_empty());

    let serialized = item.to_json_value();
    assert_eq!(serialized["id"], "abc");
    assert_eq!(serialized["status"], "pending");
    assert!(serialized.get("created_at").is_some());
    assert!(serialized.get("updated_at").is_some());
}

#[test]
fn test_parse_full_item() {
    let json = r#"{"id":"x1y","title":"Fix login bug","status":"in_progress","priority":1,"sources":[{"type":"diff","path":"/changes.patch"},{"type":"text","content":"Summary"}],"metadata":{"workflow":"analyze"},"created_at":"2025-01-01T12:00:00.000Z","updated_at":"2025-01-01T12:05:00.000Z","blocked_by":["abc","def"],"errors":[{"message":"timeout","timestamp":"2025-01-01T12:01:00.000Z"}]}"#;
    let item: Item = serde_json::from_str(json).unwrap();
    assert_eq!(item.id, "x1y");
    assert_eq!(item.title.as_deref(), Some("Fix login bug"));
    assert!(item.description.is_none());
    assert_eq!(item.status, "in_progress");
    assert_eq!(item.priority, Some(1));
    assert_eq!(item.sources.len(), 2);
    assert_eq!(item.blocked_by, vec!["abc", "def"]);
    assert_eq!(item.errors.len(), 1);

    let serialized = item.to_json_value();
    assert_eq!(serialized["priority"], 1);
    assert_eq!(serialized["blocked_by"], serde_json::json!(["abc", "def"]));
    assert_eq!(serialized["errors"].as_array().unwrap().len(), 1);
}

#[test]
fn test_parse_priority_value_accepts_numeric_only() {
    assert_eq!(parse_priority_value("0").unwrap(), 0);
    assert_eq!(parse_priority_value("4").unwrap(), 4);
    assert!(parse_priority_value("P4").is_err());
    assert!(parse_priority_value("p2").is_err());
    assert!(parse_priority_value("5").is_err());
}

#[test]
fn test_source_serialization() {
    let json = r#"{"type":"directory","path":"/some/dir"}"#;
    let source: Source = serde_json::from_str(json).unwrap();
    assert_eq!(source.type_, "directory");
    assert_eq!(source.path.as_deref(), Some("/some/dir"));
    assert!(source.content.is_none());
    let serialized = source.to_json_value();
    assert_eq!(serialized["type"], "directory");
    assert_eq!(serialized["path"], "/some/dir");
}

#[test]
fn test_unknown_source_type_serialization() {
    let json = r#"{"type":"unknown","path":"/tmp/source"}"#;
    let source: Source = serde_json::from_str(json).unwrap();
    assert_eq!(source.type_, "unknown");
    let serialized = source.to_json_value();
    assert_eq!(serialized["type"], "unknown");
    assert_eq!(serialized["path"], "/tmp/source");
}

#[test]
fn test_optional_fields_omitted_when_empty() {
    let item = Item {
        id: "abc".to_string(),
        title: None,
        description: None,
        status: "pending".to_string(),
        priority: None,
        sources: vec![Source {
            type_: "text".to_string(),
            path: None,
            content: Some("test".to_string()),
        }],
        metadata: serde_json::json!({}),
        blocked_by: Vec::new(),
        errors: Vec::new(),
        created_at: "2025-01-01T12:00:00.000Z".to_string(),
        updated_at: "2025-01-01T12:00:00.000Z".to_string(),
    };
    let json = item.to_json_string();
    assert!(
        !json.contains("\"title\""),
        "title should be omitted when None"
    );
    assert!(
        !json.contains("\"description\""),
        "description should be omitted when None"
    );
    assert!(
        !json.contains("\"blocked_by\""),
        "blocked_by should be omitted when empty"
    );
    assert!(
        !json.contains("\"errors\""),
        "errors should be omitted when empty"
    );
}

#[test]
fn test_filter_by_status() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let item = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("test".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    queue
        .update(
            &item.id,
            UpdateAttrs {
                status: Some("closed".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

    queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("test2".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    let pending = queue.filter(Some("pending"));
    assert_eq!(pending.len(), 1);

    let closed = queue.filter(Some("closed"));
    assert_eq!(closed.len(), 1);

    let all = queue.filter(None);
    assert_eq!(all.len(), 2);
}

#[test]
fn test_computed_status_reports_blocked_when_blocker_is_open() {
    let blocker_id = "abc".to_string();
    let item = Item {
        id: "def".to_string(),
        title: None,
        description: None,
        status: "pending".to_string(),
        priority: None,
        sources: vec![Source {
            type_: "text".to_string(),
            path: None,
            content: Some("blocked".to_string()),
        }],
        metadata: serde_json::json!({}),
        blocked_by: vec![blocker_id.clone()],
        errors: Vec::new(),
        created_at: "2025-01-01T12:00:00.000Z".to_string(),
        updated_at: "2025-01-01T12:00:00.000Z".to_string(),
    };

    let open_ids = HashSet::from([blocker_id]);
    assert_eq!(item.computed_status(Some(&open_ids)), "blocked");
}

#[test]
fn test_computed_status_reports_pending_when_blockers_are_closed() {
    let item = Item {
        id: "def".to_string(),
        title: None,
        description: None,
        status: "pending".to_string(),
        priority: None,
        sources: vec![Source {
            type_: "text".to_string(),
            path: None,
            content: Some("blocked".to_string()),
        }],
        metadata: serde_json::json!({}),
        blocked_by: vec!["abc".to_string()],
        errors: Vec::new(),
        created_at: "2025-01-01T12:00:00.000Z".to_string(),
        updated_at: "2025-01-01T12:00:00.000Z".to_string(),
    };

    let open_ids = HashSet::new();
    assert_eq!(item.computed_status(Some(&open_ids)), "pending");
}

#[test]
fn test_update_nonexistent() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let result = queue
        .update(
            "zzz",
            UpdateAttrs {
                status: Some("closed".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(result.is_none());
}

#[test]
fn test_corrupt_line_skipped() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("queue.jsonl");
    std::fs::write(
        &path,
        r#"{"id":"abc","status":"pending","sources":[{"type":"text","content":"good"}],"metadata":{},"created_at":"2025-01-01T12:00:00.000Z","updated_at":"2025-01-01T12:00:00.000Z"}
this is not valid json
{"id":"def","status":"pending","sources":[{"type":"text","content":"also good"}],"metadata":{},"created_at":"2025-01-01T12:00:00.000Z","updated_at":"2025-01-01T12:00:00.000Z"}
"#,
    )
    .unwrap();

    let queue = Queue::new(path);
    let items = queue.all();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id, "abc");
    assert_eq!(items[1].id, "def");
}

#[test]
fn test_empty_lines_skipped() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("queue.jsonl");
    std::fs::write(
        &path,
        r#"
{"id":"abc","status":"pending","sources":[{"type":"text","content":"test"}],"metadata":{},"created_at":"2025-01-01T12:00:00.000Z","updated_at":"2025-01-01T12:00:00.000Z"}

"#,
    )
    .unwrap();

    let queue = Queue::new(path);
    let items = queue.all();
    assert_eq!(items.len(), 1);
}

// ── Fixture-based Parsing Test ──────────────────────────────────────────────

#[test]
fn test_fixture_items_parse() {
    let fixture = include_str!("fixtures/queue_samples.jsonl");
    let items: Vec<Item> = fixture
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();

    assert_eq!(items.len(), 3);
    assert_eq!(items[0].id, "abc");
    assert_eq!(items[1].id, "x1y");
    assert_eq!(items[2].id, "z99");

    let full_item = &items[1];
    assert_eq!(full_item.priority, Some(1));
    assert_eq!(
        full_item.metadata,
        serde_json::json!({"workflow":"analyze"})
    );
}
