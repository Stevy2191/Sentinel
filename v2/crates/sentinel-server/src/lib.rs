//! Sentinel 2 central server: configuration, secrets, settings, the HTTP API
//! and the web UI. `main.rs` wires them together.

pub mod access;
pub mod accounts;
pub mod alerts;
pub mod api;
pub mod api_tokens;
pub mod bulk;
pub mod config;
pub mod csv;
pub mod dependencies;
pub mod downtime;
pub mod folders;
pub mod health;
pub mod heartbeat;
pub mod help;
pub mod host_groups;
pub mod hosts;
pub mod ingest;
pub mod labels;
pub mod live;
pub mod machine;
pub mod mail;
pub mod markdown;
pub mod microsoft;
pub mod nagios;
pub mod parents;
pub mod probes;
pub mod problems;
pub mod push;
pub mod repoint;
pub mod retention;
pub mod roles;
pub mod rules;
pub mod scheduler;
pub mod secrets;
pub mod services;
pub mod settings;
pub mod setup;
pub mod tags;
pub mod time_periods;
pub mod triggers;
pub mod user_groups;
pub mod versions;
pub mod web;
pub mod webhooks;

pub use api::{AppState, app};
