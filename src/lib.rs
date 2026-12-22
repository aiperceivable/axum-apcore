// axum-apcore — Axum integration for the apcore AI-Perceivable Core ecosystem.
//
// Exposes Axum routes as apcore modules via automatic scanning,
// with full execution, context mapping, and MCP serving support.

#![allow(clippy::result_large_err)]

// Keep the Tower HTTP middleware stack linked for host applications that
// install it alongside the Axum routes scanned by this adapter.
use tower_http as _;

pub mod client;
pub mod config;
pub mod context;
pub mod engine;
pub mod errors;
pub mod output;
pub mod scanner;

#[cfg(feature = "cli")]
pub mod cli;

// Re-export primary types at crate root for convenience.
pub use client::AxumApcore;
pub use config::ApcoreSettings;
pub use context::{ApContext, AxumContextFactory, RequestIdentity};
pub use engine::extensions::{AxumDiscoverer, AxumModuleValidator};
pub use engine::registry::{get_executor, get_registry};
pub use engine::tasks::{TaskInfo, TaskManager};
pub use output::AxumRegistryWriter;
pub use scanner::native::NativeAxumScanner;
pub use scanner::{get_scanner, get_scanner_with_spec, AxumScanner};

#[cfg(feature = "openapi")]
pub use scanner::openapi::OpenAPIScanner;

// Re-export apcore Core types through the unified apcore-kit SDK.
pub use apcore_kit::core::cancel::CancelToken;
pub use apcore_kit::core::module::{ModuleAnnotations, ModuleExample};
pub use apcore_kit::core::{
    APCore, ApprovalHandler, Context, ErrorCode, Executor, Identity, Module, ModuleError, Registry,
};

// Re-export the Kit config layer (Config Bus and the official ACL rule engine).
pub use apcore_kit::config::acl::ACL;
pub use apcore_kit::config::Config;

// Re-export the Kit runtime event types formerly provided by Core.
pub use apcore_kit::runtime::events::{ApCoreEvent, EventEmitter};

// Re-export toolkit types used in the public API.
pub use apcore_kit::toolkit::ScannedModule;

#[cfg(feature = "cli")]
pub use apcore_kit::toolkit::HTTPProxyRegistryWriter;

// Re-export CLI config type when the CLI feature is enabled.
#[cfg(feature = "cli")]
pub use client::CreateCliConfig;
