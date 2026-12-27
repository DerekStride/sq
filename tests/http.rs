//! Opt-in conformance target. Each test thread owns an isolated server process.
mod support;
const BACKEND: &str = "http";
mod spec;
