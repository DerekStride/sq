use sift_queue::queue::{Item, NewItem, Queue, Source, Store, UpdateAttrs};
use std::collections::HashSet;
use tempfile::TempDir;

struct QueueFixture {
    store: Store,
}

fn test_queue(dir: &TempDir) -> QueueFixture {
    let path = dir.path().join("queue.jsonl");
    let store = match crate::BACKEND {
        "http" => Store::Http(sift_queue::queue::http::Client::new(&super::remote::url()).unwrap()),
        "sqlite" => Store::sqlite(path.with_extension("jsonl.sqlite3")),
        "filesystem" => Store::Filesystem(Queue::new(path)),
        name => panic!("Unknown spec backend {name}"),
    };
    QueueFixture { store }
}

impl QueueFixture {
    fn push(
        &self,
        sources: Vec<Source>,
        title: Option<String>,
        description: Option<String>,
        priority: Option<u8>,
        metadata: serde_json::Value,
        blocked_by: Vec<String>,
    ) -> anyhow::Result<Item> {
        let item = NewItem {
            sources,
            title,
            description,
            priority,
            metadata,
            blocked_by,
        };
        Ok(self.store.push_many_with_description(vec![item])?.remove(0))
    }

    fn seed(&self, count: usize) {
        let items = (0..count)
            .map(|_| NewItem {
                sources: vec![],
                title: Some("seed".into()),
                description: None,
                priority: None,
                metadata: serde_json::json!({}),
                blocked_by: vec![],
            })
            .collect();
        assert_eq!(
            self.store.push_many_with_description(items).unwrap().len(),
            count
        );
    }
}

// ── Queue Operation Tests ───────────────────────────────────────────────────

#[test]
fn test_push_and_find() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let item = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("Hello".to_string()),
            }],
            Some("Test".to_string()),
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    assert_eq!(item.id.len(), 3);
    assert_eq!(item.status, "pending");
    assert_eq!(item.title.as_deref(), Some("Test"));

    super::assert_storage(&dir.path().join("queue.jsonl"), true);
    let found = queue.store.find(&item.id).unwrap();
    assert!(found.is_some());
    assert_eq!(found.unwrap().id, item.id);
}

#[test]
fn test_push_requires_some_content_when_sources_empty() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);
    let result = queue.push(vec![], None, None, None, serde_json::json!({}), vec![]);
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Item requires at least one source, title, or description"));
}

#[test]
fn test_push_with_title_allows_empty_sources() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let item = queue
        .push(
            vec![],
            Some("Title".to_string()),
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    assert_eq!(item.title.as_deref(), Some("Title"));
    assert!(item.sources.is_empty());
}

#[test]
fn test_push_allows_description_with_empty_sources() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let item = queue
        .push(
            vec![],
            Some("Title".to_string()),
            Some("Description".to_string()),
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    assert_eq!(item.title.as_deref(), Some("Title"));
    assert_eq!(item.description.as_deref(), Some("Description"));
    assert!(item.sources.is_empty());
}

#[test]
fn test_push_with_title_and_no_description_allows_empty_sources() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let item = queue
        .push(
            vec![],
            Some("Title".to_string()),
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    assert_eq!(item.title.as_deref(), Some("Title"));
    assert!(item.description.is_none());
    assert!(item.sources.is_empty());
}

#[test]
fn test_push_with_metadata_only_requires_task_content() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let result = queue.push(
        vec![],
        None,
        None,
        None,
        serde_json::json!({"kind":"task"}),
        vec![],
    );

    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Item requires at least one source, title, or description"));
}

#[test]
fn test_push_requires_some_content_when_description_and_sources_are_empty() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let result = queue.push(vec![], None, None, None, serde_json::json!({}), vec![]);
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Item requires at least one source, title, or description"));
}

#[test]
fn test_push_with_priority_only_requires_task_content() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let result = queue.push(vec![], None, None, Some(1), serde_json::json!({}), vec![]);

    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Item requires at least one source, title, or description"));
}

#[test]
fn test_push_validates_source_type() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);
    let result = queue.push(
        vec![Source {
            type_: "invalid".to_string(),
            path: None,
            content: Some("test".to_string()),
        }],
        None,
        None,
        None,
        serde_json::json!({}),
        vec![],
    );
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Invalid source type"));
}

#[test]
fn test_push_unique_ids() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);
    let mut ids = HashSet::new();

    for _ in 0..20 {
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
        assert!(
            ids.insert(item.id.clone()),
            "Duplicate ID generated: {}",
            item.id
        );
    }
}

#[test]
fn test_all_items() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("first".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();
    queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("second".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    let items = queue.store.all_with_computed_status().unwrap();
    assert_eq!(items.len(), 2);
}

#[test]
fn test_all_nonexistent_file() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);
    let items = queue.store.all_with_computed_status().unwrap();
    assert!(items.is_empty());
}

#[test]
fn test_ready_items() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let blocker = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocker".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    let _blocked = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocked".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![blocker.id.clone()],
        )
        .unwrap();

    let ready = queue.store.ready().unwrap();
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].id, blocker.id);
}

#[test]
fn test_ready_in_progress_blocker_blocks_readiness() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let blocker = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocker".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    let _blocked = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocked".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![blocker.id.clone()],
        )
        .unwrap();

    queue
        .store
        .update(
            &blocker,
            UpdateAttrs {
                status: Some("in_progress".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

    let ready = queue.store.ready().unwrap();
    assert!(ready.is_empty());
}

#[test]
fn test_find_with_computed_status_surfaces_blocked_item() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let blocker = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocker".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    let blocked = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocked".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![blocker.id.clone()],
        )
        .unwrap();

    let found = queue
        .store
        .find_with_computed_status(&blocked.id)
        .unwrap()
        .unwrap();
    assert_eq!(found.status, "blocked");
}

#[test]
fn test_all_with_computed_status_surfaces_blocked_items() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let blocker = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocker".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    let blocked = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocked".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![blocker.id.clone()],
        )
        .unwrap();

    let items = queue.store.all_with_computed_status().unwrap();
    let blocked = items.iter().find(|item| item.id == blocked.id).unwrap();
    assert_eq!(blocked.status, "blocked");
}

#[test]
fn test_ready_unblocks_after_close() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let blocker = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocker".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    let blocked = queue
        .push(
            vec![Source {
                type_: "text".to_string(),
                path: None,
                content: Some("blocked".to_string()),
            }],
            None,
            None,
            None,
            serde_json::json!({}),
            vec![blocker.id.clone()],
        )
        .unwrap();

    // Close blocker
    queue
        .store
        .update(
            &blocker,
            UpdateAttrs {
                status: Some("closed".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

    let ready = queue.store.ready().unwrap();
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].id, blocked.id);
}

#[test]
fn test_update_item() {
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

    let updated = queue
        .store
        .update(
            &item,
            UpdateAttrs {
                status: Some("in_progress".to_string()),
                title: Some("New title".to_string()),
                description: Some("New description".to_string()),
                priority: Some(Some(1)),
                metadata: Some(serde_json::json!({"key": "value"})),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();

    assert_eq!(updated.status, "in_progress");
    assert_eq!(updated.title.as_deref(), Some("New title"));
    assert_eq!(updated.description.as_deref(), Some("New description"));
    assert_eq!(updated.priority, Some(1));
    assert_eq!(updated.metadata["key"], "value");
    assert!(updated.updated_at >= item.updated_at);
}

#[test]
fn test_update_can_clear_priority() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let item = queue
        .push(
            vec![],
            Some("Test".to_string()),
            None,
            Some(1),
            serde_json::json!({}),
            vec![],
        )
        .unwrap();

    let updated = queue
        .store
        .update(
            &item,
            UpdateAttrs {
                priority: Some(None),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();

    assert_eq!(updated.priority, None);
}

#[test]
fn test_update_noop_preserves_updated_at() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let item = queue
        .push(
            vec![],
            Some("Test".to_string()),
            Some("Description".to_string()),
            Some(1),
            serde_json::json!({"kind":"task"}),
            vec!["abc".to_string()],
        )
        .unwrap();

    std::thread::sleep(std::time::Duration::from_millis(5));

    let updated = queue
        .store
        .update(
            &item,
            UpdateAttrs {
                status: Some(item.status.clone()),
                title: item.title.clone(),
                description: item.description.clone(),
                priority: Some(item.priority),
                metadata: Some(item.metadata.clone()),
                blocked_by: Some(item.blocked_by.clone()),
                sources: Some(item.sources.clone()),
            },
        )
        .unwrap()
        .unwrap();

    assert_eq!(updated.updated_at, item.updated_at);
}

#[test]
fn test_update_invalid_status() {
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

    let result = queue.store.update(
        &item,
        UpdateAttrs {
            status: Some("invalid".to_string()),
            ..Default::default()
        },
    );
    assert!(result.is_err());
}

#[test]
fn test_update_invalid_source_type() {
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

    let result = queue.store.update(
        &item,
        UpdateAttrs {
            sources: Some(vec![Source {
                type_: "bogus".to_string(),
                path: None,
                content: Some("updated".to_string()),
            }]),
            ..Default::default()
        },
    );

    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Invalid source type"));
}

#[test]
fn test_update_rejects_self_blocked_item() {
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

    let result = queue.store.update(
        &item,
        UpdateAttrs {
            blocked_by: Some(vec![item.id.clone()]),
            ..Default::default()
        },
    );

    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("cannot block itself"));
}

#[test]
fn test_remove_item() {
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

    let removed = queue.store.remove(&item.id).unwrap();
    assert!(removed.is_some());
    assert_eq!(removed.unwrap().id, item.id);

    let items = queue.store.all_with_computed_status().unwrap();
    assert!(items.is_empty());
}

#[test]
fn test_remove_nonexistent() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);

    let result = queue.store.remove("zzz").unwrap();
    assert!(result.is_none());
}

#[test]
fn test_timestamp_format() {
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

    // Format: YYYY-MM-DDTHH:MM:SS.mmmZ
    let re = regex_lite(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$");
    assert!(
        re.is_match(&item.created_at),
        "Bad timestamp format: {}",
        item.created_at
    );
    assert!(
        re.is_match(&item.updated_at),
        "Bad timestamp format: {}",
        item.updated_at
    );
}

// Simple regex matcher without importing regex crate
fn regex_lite(pattern: &str) -> RegexLite {
    RegexLite(pattern.to_string())
}

struct RegexLite(String);

impl RegexLite {
    fn is_match(&self, s: &str) -> bool {
        // Simple check for the timestamp format pattern
        if self.0 == r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$" {
            if s.len() != 24 {
                return false;
            }
            // Check positions: YYYY-MM-DDTHH:MM:SS.mmmZ
            let chars: Vec<char> = s.chars().collect();
            chars[4] == '-'
                && chars[7] == '-'
                && chars[10] == 'T'
                && chars[13] == ':'
                && chars[16] == ':'
                && chars[19] == '.'
                && chars[23] == 'Z'
                && chars.iter().enumerate().all(|(i, c)| {
                    if [4, 7, 10, 13, 16, 19, 23].contains(&i) {
                        true
                    } else {
                        c.is_ascii_digit()
                    }
                })
        } else {
            false
        }
    }
}

#[test]
fn test_id_format() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);
    let alphabet = "0123456789abcdefghjkmnpqrstvwxyz";

    for _ in 0..100 {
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
        assert_eq!(item.id.len(), 3);
        assert!(
            item.id.chars().all(|c| alphabet.contains(c)),
            "ID contains invalid chars: {}",
            item.id
        );
    }
}

#[test]
fn test_id_length_stays_at_three_below_threshold() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);
    queue.seed(3_275);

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

    assert_eq!(item.id.len(), 3);
}

#[test]
fn test_id_length_grows_once_three_char_space_reaches_threshold() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);
    queue.seed(3_276);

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

    assert_eq!(item.id.len(), 4);
}

#[test]
fn test_metadata_preserved() {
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
            serde_json::json!({"nested": {"key": "value"}, "array": [1, 2, 3]}),
            vec![],
        )
        .unwrap();

    let found = queue.store.find(&item.id).unwrap().unwrap();
    assert_eq!(found.metadata["nested"]["key"], "value");
    assert_eq!(found.metadata["array"], serde_json::json!([1, 2, 3]));
}

#[test]
fn stale_edits_cannot_overwrite_or_recreate_tasks() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);
    let original = queue
        .push(
            vec![],
            Some("original".into()),
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();
    let edit = |title: &str| UpdateAttrs {
        title: Some(title.into()),
        ..Default::default()
    };
    let current = queue
        .store
        .update(&original, edit("winner"))
        .unwrap()
        .unwrap();
    let error = queue.store.update(&original, edit("stale")).unwrap_err();
    assert!(error.to_string().contains("changed concurrently"));
    assert_eq!(
        queue.store.find(&original.id).unwrap(),
        Some(current.clone())
    );
    queue.store.remove(&current.id).unwrap();
    assert!(queue
        .store
        .update(&current, edit("removed"))
        .unwrap()
        .is_none());
    assert!(queue.store.find(&current.id).unwrap().is_none());
}

#[test]
fn deletion_between_lookup_and_claim_returns_not_found() {
    let dir = TempDir::new().unwrap();
    let queue = test_queue(&dir);
    let task = queue
        .push(
            vec![],
            Some("delete me".into()),
            None,
            None,
            serde_json::json!({}),
            vec![],
        )
        .unwrap();
    let expected = queue.store.find(&task.id).unwrap().unwrap();
    // Force the competing deletion to commit before the guarded claim.
    test_queue(&dir).store.remove(&task.id).unwrap().unwrap();
    assert!(queue
        .store
        .claim(&expected, UpdateAttrs::default())
        .unwrap()
        .is_none());
    assert!(queue.store.find(&task.id).unwrap().is_none());
}

#[test]
fn size_checks_are_atomic_and_leave_room_for_claim() {
    use sift_queue::queue::MAX_TASK_BYTES;
    let dir = TempDir::new().unwrap();
    let store = test_queue(&dir).store;
    let task = |n| NewItem {
        title: Some("x".repeat(n)),
        description: None,
        sources: vec![],
        metadata: serde_json::json!({}),
        blocked_by: vec![],
        priority: None,
    };
    let err = store
        .push_many_with_description(vec![task(1), task(MAX_TASK_BYTES)])
        .unwrap_err();
    assert!(err.to_string().contains("1 MiB"));
    let batch = (0..9).map(|_| task(950_000)).collect();
    let err = store.push_many_with_description(batch).unwrap_err();
    assert!(err.to_string().contains("8 MiB"));
    assert!(store.ready().unwrap().is_empty());
    let original = store
        .push_many_with_description(vec![task(MAX_TASK_BYTES - 256)])
        .unwrap()
        .remove(0);
    let attrs = UpdateAttrs {
        description: Some("y".repeat(512)),
        ..Default::default()
    };
    assert!(store
        .claim(&original, attrs)
        .unwrap_err()
        .to_string()
        .contains("1 MiB"));
    assert_eq!(store.find(&original.id).unwrap().as_ref(), Some(&original));
    assert!(store
        .claim(&original, Default::default())
        .unwrap()
        .is_some());
}
