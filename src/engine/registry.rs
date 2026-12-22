// Thread-safe singleton management for apcore Registry and Executor.
//
// Mirrors the pattern from fastapi-apcore's engine/registry.py.

use std::sync::{Arc, Mutex, OnceLock};

use apcore_kit::config::acl::{ACLAuthorizer, ACL};
use apcore_kit::core::audit::AuditFailurePolicy;
use apcore_kit::core::{Executor, GovernedConfig, InMemoryAuditSink, Registry};

use crate::config::get_apcore_settings;

/// Global singleton for the apcore Registry.
static REGISTRY: OnceLock<Arc<Mutex<Registry>>> = OnceLock::new();

/// Global singleton for the apcore Executor.
///
/// Stored as a bare `Arc<Executor>` (no outer lock). Since apcore 0.25 the
/// `Executor` is fully interior-mutable — `call`/`stream` take `&self` and its
/// `registry` is an interior-mutable `Arc<Registry>` — so concurrent callers
/// can share one executor without serializing through a `Mutex`.
static EXECUTOR: OnceLock<Arc<Executor>> = OnceLock::new();

/// Get or initialize the global Registry singleton.
pub fn get_registry() -> Arc<Mutex<Registry>> {
    REGISTRY
        .get_or_init(|| {
            tracing::debug!("Initializing apcore Registry");
            Arc::new(Mutex::new(Registry::new()))
        })
        .clone()
}

/// Get or initialize the global Executor singleton.
///
/// Returns a shared `Arc<Executor>`. The executor is interior-mutable, so
/// `call()`, `stream()`, and `cancellable_call()` operate on `&self` without
/// any outer lock.
///
/// When `APCORE_ACL_PATH` (settings `acl_path`) points at an ACL YAML file, the
/// executor is assembled in Governed Assembly Mode with Kit's `ACLAuthorizer`
/// and a fail-closed `InMemoryAuditSink`: every `call`/`stream` is authorized
/// by the ACL in both authorization phases. Without `acl_path` the executor
/// uses the Core 0.35 local zero-config assembly (audit disabled, all calls
/// permitted), matching fastapi-apcore's `acl_path`-driven wiring.
pub fn get_executor() -> Arc<Executor> {
    EXECUTOR
        .get_or_init(|| {
            tracing::debug!("Initializing apcore Executor");
            let registry = Registry::new();
            let governed = build_governed_config(load_acl());
            Arc::new(Executor::in_memory_governed(registry, governed))
        })
        .clone()
}

/// Assemble the governed configuration for the executor.
///
/// An ACL is wrapped in Kit's `ACLAuthorizer` and paired with a real
/// fail-closed audit sink. Without an ACL the local single-principal
/// zero-config posture is used (no authorizer, audit disabled).
fn build_governed_config(acl: Option<ACL>) -> GovernedConfig {
    let mut governed = GovernedConfig::default();
    match acl {
        Some(acl) => {
            governed.authorizer = Some(Arc::new(ACLAuthorizer::new(acl)));
            governed.audit_sink = Some(Arc::new(InMemoryAuditSink::new(true, Some(1024))));
            governed.audit_failure_policy = AuditFailurePolicy::FailClosed;
        }
        None => {
            governed.local_zero_config = true;
            governed.audit_disabled = true;
        }
    }
    governed
}

/// Load the ACL from `settings.acl_path`, if configured.
///
/// Returns `None` when no `acl_path` is set. A configured-but-unloadable ACL
/// (missing file, malformed rules) is logged and treated as `None` rather than
/// panicking — a broken ACL must not crash executor initialization. This is a
/// deliberate fail-open on *load* errors only; once a valid ACL is loaded its
/// own `default_effect` governs unmatched calls (default-deny per apcore).
fn load_acl() -> Option<ACL> {
    let settings = get_apcore_settings();
    let path = settings.acl_path.as_deref()?;
    match ACL::load(path) {
        Ok(acl) => {
            tracing::info!(acl_path = path, "Loaded ACL for executor");
            Some(acl)
        }
        Err(e) => {
            tracing::error!(acl_path = path, error = %e.message, "Failed to load ACL; proceeding without access control");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_registry_returns_same_instance() {
        let r1 = get_registry();
        let r2 = get_registry();
        assert!(Arc::ptr_eq(&r1, &r2));
    }

    #[test]
    fn test_local_governed_config_has_no_authorizer() {
        let governed = build_governed_config(None);
        assert!(governed.authorizer.is_none());
        assert!(governed.audit_disabled);
        assert!(governed.local_zero_config);
    }

    #[test]
    fn test_acl_governed_config_uses_authorizer_and_audit_sink() {
        let acl = ACL::new(vec![], "deny", None);
        let governed = build_governed_config(Some(acl));
        assert!(governed.authorizer.is_some());
        assert!(governed.audit_sink.is_some());
        assert!(!governed.audit_disabled);
        assert!(!governed.local_zero_config);
        assert_eq!(
            governed.audit_failure_policy,
            AuditFailurePolicy::FailClosed
        );
    }
}
