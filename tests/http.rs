//! Opt-in conformance target. Each test thread owns an isolated server process.
mod support;
const BACKEND: &str = "http";
mod spec;

#[test]
fn list_accepts_more_than_ten_mib_of_tasks() {
    use sift_queue::queue::{http::Client, NewItem, Source, Store};

    let store = Store::Http(Client::new(&spec::remote::url()).unwrap());
    // Each add fits the server's request limit, but together the tasks exceed
    // ureq's default 10 MiB response limit.
    for n in 0..12 {
        store
            .push_many_with_description(vec![NewItem {
                title: Some(format!("Task {n}")),
                description: None,
                sources: vec![Source {
                    type_: "text".into(),
                    path: None,
                    content: Some("x".repeat(900_000)),
                }],
                priority: None,
                metadata: serde_json::json!({}),
                blocked_by: vec![],
            }])
            .unwrap();
    }
    assert_eq!(store.all_with_computed_status().unwrap().len(), 12);
    assert_eq!(store.ready().unwrap().len(), 12);
}
