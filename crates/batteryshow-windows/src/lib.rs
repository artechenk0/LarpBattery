//! Application model, persistence and Windows adapters. The test driver uses
//! the same command and snapshot types as the production WebView.
pub mod app;
#[cfg(windows)]
pub mod hardware;
pub mod profile;
pub mod sources;
