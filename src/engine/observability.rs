// Observability setup for axum-apcore.
//
// Configures metrics collection, structured logging, and error history from
// apcore-kit's 0.35 observability primitives. Core 0.35 removed the editable
// middleware chain and the built-in tracing/exporter stack (`TracingMiddleware`,
// `StdoutExporter`, ...), so tracing is owned by the host's standard `tracing`
// subscriber and the remaining telemetry is installed as Step 11
// `OutcomeObserver`s on the governed executor.

use std::sync::{Arc, Mutex};

use apcore_kit::core::perception::{ErrorHistory, ErrorHistoryObserver};
use apcore_kit::core::{Executor, OutcomeObserver};
use apcore_kit::ops::{ContextLogger, LoggingObserver, MetricsCollector, MetricsObserver};

use crate::config::ApcoreSettings;

/// Set up observability components based on settings.
///
/// Configures:
/// - tracing flag (host spans are emitted through the standard `tracing`
///   subscriber; Core no longer owns a tracing middleware or exporter stack)
/// - `MetricsCollector` + `MetricsObserver` for call counts and latency
///   (if metrics is enabled)
/// - `ContextLogger` + `LoggingObserver` for structured invocation logs
///   (if logging is enabled)
/// - `ErrorHistory` + `ErrorHistoryObserver` (if any observability feature is
///   enabled)
///
/// Call [`ObservabilityState::attach_observers`] with the executor these
/// observers should observe.
pub fn setup_observability(settings: &ApcoreSettings) -> ObservabilityState {
    let mut state = ObservabilityState::default();

    if settings.tracing {
        tracing::info!("Enabling apcore tracing support");
        state.tracing_enabled = true;
    }

    if settings.metrics {
        tracing::info!("Enabling apcore metrics collection");
        state.metrics_enabled = true;
        state.metrics_collector = Some(Arc::new(MetricsCollector::new()));
    }

    if settings.observability_logging {
        tracing::info!("Enabling apcore structured logging");
        state.logging_enabled = true;
        let logger = ContextLogger::named("axum-apcore");
        state.logging_observer = Some(Arc::new(LoggingObserver::new(logger)));
    }

    // Enable error history if any observability is active
    if state.tracing_enabled || state.metrics_enabled || state.logging_enabled {
        state.error_history = Some(Arc::new(ErrorHistory::new(100, None)));
    }

    state
}

/// Current observability configuration state.
#[derive(Debug, Default, Clone)]
pub struct ObservabilityState {
    pub tracing_enabled: bool,
    pub metrics_enabled: bool,
    pub logging_enabled: bool,
    pub metrics_collector: Option<Arc<MetricsCollector>>,
    pub logging_observer: Option<Arc<LoggingObserver>>,
    pub error_history: Option<Arc<ErrorHistory>>,
}

/// Handles of the observers currently attached to the process-wide executor.
///
/// `Executor` is a process singleton, so attaching a fresh ObservabilityState
/// must detach the previous one first; otherwise every new `AxumApcore` would
/// append duplicate observers and each call would be counted once per client.
static ATTACHED_OBSERVERS: Mutex<Vec<u64>> = Mutex::new(Vec::new());

impl ObservabilityState {
    /// Register the configured Step 11 observers on a governed executor.
    ///
    /// Any observers previously attached through this method are removed first
    /// so repeated client construction never duplicates observers.
    pub(crate) fn attach_observers(&self, executor: &Executor) {
        // A client with no observability configured must not disturb observers
        // attached by another client sharing the process-wide executor.
        if self.metrics_collector.is_none()
            && self.logging_observer.is_none()
            && self.error_history.is_none()
        {
            return;
        }
        let mut attached = ATTACHED_OBSERVERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for handle in attached.drain(..) {
            executor.remove_outcome_observer(handle);
        }
        if let Some(collector) = self.metrics_collector.as_ref() {
            attached.push(
                executor
                    .add_outcome_observer(Arc::new(MetricsObserver::new(Arc::clone(collector)))),
            );
        }
        if let Some(observer) = self.logging_observer.as_ref() {
            let observer: Arc<dyn OutcomeObserver> = Arc::<LoggingObserver>::clone(observer);
            attached.push(executor.add_outcome_observer(observer));
        }
        if let Some(history) = self.error_history.as_ref() {
            attached.push(
                executor
                    .add_outcome_observer(Arc::new(ErrorHistoryObserver::new(Arc::clone(history)))),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_setup_observability_defaults() {
        let settings = ApcoreSettings::default();
        let state = setup_observability(&settings);
        assert!(!state.tracing_enabled);
        assert!(!state.metrics_enabled);
        assert!(!state.logging_enabled);
        assert!(state.metrics_collector.is_none());
        assert!(state.logging_observer.is_none());
        assert!(state.error_history.is_none());
    }

    #[test]
    fn test_setup_observability_all_enabled() {
        let settings = ApcoreSettings {
            tracing: true,
            metrics: true,
            observability_logging: true,
            ..ApcoreSettings::default()
        };
        let state = setup_observability(&settings);
        assert!(state.tracing_enabled);
        assert!(state.metrics_enabled);
        assert!(state.logging_enabled);
        assert!(state.metrics_collector.is_some());
        assert!(state.logging_observer.is_some());
        assert!(state.error_history.is_some());
    }

    #[tokio::test]
    async fn test_attach_observers_replaces_previous_observers() {
        use std::collections::HashMap;

        use apcore_kit::core::decorator::FunctionModule;
        use apcore_kit::core::module::ModuleAnnotations;
        use apcore_kit::core::registry::ModuleDescriptor;
        use apcore_kit::core::{GovernedConfig, Registry};
        use serde_json::json;

        let settings = ApcoreSettings {
            metrics: true,
            ..ApcoreSettings::default()
        };
        let first = setup_observability(&settings);
        let second = setup_observability(&settings);

        let registry = Registry::new();
        let module = FunctionModule::new::<_, ()>(
            ModuleAnnotations::default(),
            json!({"type": "object"}),
            json!({"type": "object"}),
            |_args, _ctx| Box::pin(async move { Ok(json!({"ok": true})) }),
        );
        let descriptor = ModuleDescriptor {
            module_id: "obs.echo".to_string(),
            name: None,
            description: "obs echo".to_string(),
            documentation: None,
            input_schema: json!({"type": "object"}),
            output_schema: json!({"type": "object"}),
            version: "1.0.0".to_string(),
            tags: vec![],
            annotations: Some(ModuleAnnotations::default()),
            examples: vec![],
            metadata: HashMap::new(),
            display: None,
            sunset_date: None,
            dependencies: vec![],
            enabled: true,
        };
        registry
            .register("obs.echo", Box::new(module), descriptor)
            .expect("stub module registers");

        let mut governed = GovernedConfig::default();
        governed.local_zero_config = true;
        governed.audit_disabled = true;
        let executor = Executor::in_memory_governed(registry, governed);

        first.attach_observers(&executor);
        second.attach_observers(&executor);
        executor
            .call("obs.echo", json!({}), None, None)
            .await
            .expect("echo succeeds");

        let first_total = first
            .metrics_collector
            .as_ref()
            .expect("collector")
            .get_call_counts("obs.echo")
            .0;
        let second_total = second
            .metrics_collector
            .as_ref()
            .expect("collector")
            .get_call_counts("obs.echo")
            .0;
        assert_eq!(first_total, 0);
        assert_eq!(second_total, 1);
    }

    #[test]
    fn test_setup_observability_tracing_only() {
        let settings = ApcoreSettings {
            tracing: true,
            ..ApcoreSettings::default()
        };
        let state = setup_observability(&settings);
        assert!(state.tracing_enabled);
        assert!(!state.metrics_enabled);
        assert!(state.metrics_collector.is_none());
        assert!(state.logging_observer.is_none());
        assert!(state.error_history.is_some());
    }
}
