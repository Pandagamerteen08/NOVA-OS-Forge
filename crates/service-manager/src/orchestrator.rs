//! Host-testable service orchestration engine.
//!
//! `ServiceManager` joins the bounded dependency graph, runtime lifecycle and
//! capability broker into a concrete startup/stop state machine. It performs
//! no OS calls itself: a [`ServicePort`] callback starts and stops service
//! processes, while readiness, crashes and stop completions are delivered as
//! explicit events. All capacities and timers are bounded.

use crate::broker::CapabilityBroker;
use crate::graph::{ServiceGraph, StartupPlan};
use crate::ids::{ServiceClass, ServiceDefinition, ServiceId};
use crate::policy::{
    ServiceLimits, ServiceUsage, StatusEntry, StatusSummary, check_limits, validate_limits,
};
use crate::runtime::{
    AttemptOutcome, FailureReason, HealthState, LifecycleState, ServiceRuntime, TickOutcome,
};
use crate::{MAX_SERVICES, ServiceError};

/// Process-control callback implemented by a ring-3 service manager or test.
pub trait ServicePort {
    /// Starts one service process for a given attempt number (1 or 2 within a
    /// start cycle). The manager calls this only from `tick`.
    fn start(&mut self, definition: &ServiceDefinition, attempt: u8) -> Result<(), ServiceError>;
    /// Requests a graceful stop for one service process.
    fn stop(&mut self, definition: &ServiceDefinition) -> Result<(), ServiceError>;
}

/// Overall orchestration state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManagerState {
    /// Created, not started.
    Idle,
    /// Startup plan in progress; required services are still becoming ready.
    Starting,
    /// Every required service is ready and no optional degradation is active.
    Running,
    /// Required services are ready but at least one optional service is failing,
    /// restarting or failed. The normal session must not be blocked.
    Degraded,
    /// A critical service failed terminally or could not start.
    Failed,
    /// Ordered graceful shutdown in progress.
    Stopping,
    /// Shutdown completed.
    Stopped,
}

/// One concrete bounded service manager.
pub struct ServiceManager {
    graph: ServiceGraph,
    ids: [ServiceId; MAX_SERVICES],
    len: usize,
    runtimes: [Option<ServiceRuntime>; MAX_SERVICES],
    endpoint_registered: [bool; MAX_SERVICES],
    pending_start: [bool; MAX_SERVICES],
    plan: StartupPlan,
    stage_index: usize,
    stage_open: bool,
    state: ManagerState,
    critical_failed: bool,
    optional_degraded: bool,
    broker: CapabilityBroker,
    stop_order: [Option<ServiceId>; MAX_SERVICES],
    stop_len: usize,
    stop_index: usize,
    stop_issued: [bool; MAX_SERVICES],
}

impl ServiceManager {
    /// Validates a graph and prepares a manager in the `Idle` state.
    pub fn new(graph: ServiceGraph) -> Result<Self, ServiceError> {
        graph.validate()?;
        let len = graph.len();
        if len > MAX_SERVICES {
            return Err(ServiceError::Capacity);
        }
        let mut ids = [ServiceId::empty(); MAX_SERVICES];
        let mut runtimes = [None; MAX_SERVICES];
        for (index, definition) in graph.iter().enumerate() {
            ids[index] = definition.id;
            runtimes[index] = Some(ServiceRuntime::new(definition.id));
        }
        Ok(Self {
            graph,
            ids,
            len,
            runtimes,
            endpoint_registered: [false; MAX_SERVICES],
            pending_start: [false; MAX_SERVICES],
            plan: StartupPlan::empty(),
            stage_index: 0,
            stage_open: false,
            state: ManagerState::Idle,
            critical_failed: false,
            optional_degraded: false,
            broker: CapabilityBroker::new(),
            stop_order: [None; MAX_SERVICES],
            stop_len: 0,
            stop_index: 0,
            stop_issued: [false; MAX_SERVICES],
        })
    }

    /// Returns the current orchestration state.
    pub const fn state(&self) -> ManagerState {
        self.state
    }

    /// Returns true when a built-in critical service failed terminally.
    pub const fn critical_failure(&self) -> bool {
        self.critical_failed
    }

    /// Returns true when any optional service failed, crashed or is backing off.
    pub const fn optional_degraded(&self) -> bool {
        self.optional_degraded
    }

    /// Returns true when the initial startup plan has completed.
    pub fn startup_complete(&self) -> bool {
        !self.plan.is_empty()
            && self.stage_index >= self.plan.len()
            && !matches!(self.state, ManagerState::Idle | ManagerState::Failed)
    }

    /// Number of services registered in the manager.
    pub const fn service_count(&self) -> usize {
        self.len
    }

    /// Number of startup stages in the active (or last) plan.
    pub const fn stage_count(&self) -> usize {
        self.plan.len()
    }

    /// Index of the current startup stage (equal to stage count when done).
    pub const fn current_stage(&self) -> usize {
        self.stage_index
    }

    /// Access to the manager's capability broker.
    pub const fn broker(&self) -> &CapabilityBroker {
        &self.broker
    }

    /// Mutable access for explicit capability-grant administration.
    pub fn broker_mut(&mut self) -> &mut CapabilityBroker {
        &mut self.broker
    }

    /// Begins the deterministic startup plan. Can be called once while Idle.
    pub fn begin(&mut self) -> Result<(), ServiceError> {
        if self.state != ManagerState::Idle {
            return Err(ServiceError::InvalidState);
        }
        let plan = self.graph.startup_plan()?;
        self.plan = plan;
        self.stage_index = 0;
        self.stage_open = false;
        self.critical_failed = false;
        self.optional_degraded = false;
        self.broker = CapabilityBroker::new();
        self.endpoint_registered = [false; MAX_SERVICES];
        self.pending_start = [false; MAX_SERVICES];
        self.stop_order = [None; MAX_SERVICES];
        self.stop_len = 0;
        self.stop_index = 0;
        self.stop_issued = [false; MAX_SERVICES];
        for (index, definition) in self.graph.iter().enumerate() {
            self.runtimes[index] = Some(ServiceRuntime::new(definition.id));
        }
        self.state = if self.plan.is_empty() {
            ManagerState::Running
        } else {
            ManagerState::Starting
        };
        Ok(())
    }

    /// Advances timers, starts pending services, opens stages and completes
    /// startup. Safe to call repeatedly with monotonic `now_ms`.
    pub fn tick(&mut self, now_ms: u64, port: &mut dyn ServicePort) -> Result<(), ServiceError> {
        match self.state {
            ManagerState::Idle | ManagerState::Stopped | ManagerState::Failed => return Ok(()),
            ManagerState::Stopping => return self.tick_shutdown(port),
            ManagerState::Starting | ManagerState::Running | ManagerState::Degraded => {}
        }

        // 1. Advance timers and handle timeouts/backoff/stable-run resets.
        for index in 0..self.len {
            let Some(runtime) = self.runtimes[index].as_mut() else {
                continue;
            };
            if matches!(
                runtime.state(),
                LifecycleState::Stopped | LifecycleState::Failed | LifecycleState::Stopping
            ) {
                continue;
            }
            let outcome = runtime.tick(now_ms)?;
            match outcome {
                TickOutcome::RetryStarted | TickOutcome::BackoffElapsed => {
                    self.pending_start[index] = true;
                }
                TickOutcome::BackoffScheduled => {
                    self.pending_start[index] = false;
                    self.revoke_and_note_optional(index);
                }
                TickOutcome::Failed => {
                    self.pending_start[index] = false;
                    self.handle_terminal_failure(index);
                }
                TickOutcome::StableRunReset | TickOutcome::None => {}
            }
        }
        if self.state == ManagerState::Failed {
            return Ok(());
        }

        // 2. Advance completed startup stages, then open the next stage.
        if self.stage_index < self.plan.len() {
            if self.stage_open && self.stage_complete() {
                self.stage_index += 1;
                self.stage_open = false;
                if self.stage_index >= self.plan.len() {
                    self.enter_running_state();
                }
            }
            if self.stage_index < self.plan.len() && !self.stage_open {
                self.open_stage(now_ms)?;
                self.stage_open = true;
            }
        } else if !matches!(self.state, ManagerState::Idle | ManagerState::Failed) {
            self.enter_running_state();
        }
        if self.state == ManagerState::Failed {
            return Ok(());
        }

        // 3. Issue pending start callbacks. A callback error consumes one start
        // attempt and follows the normal retry/backoff policy.
        for index in 0..self.len {
            if !self.pending_start[index] {
                continue;
            }
            self.pending_start[index] = false;
            let Some(definition) = self.graph.get(&self.ids[index]).copied() else {
                continue;
            };
            let attempt = self.runtimes[index]
                .as_ref()
                .map_or(1, ServiceRuntime::attempt)
                .max(1);
            if port.start(&definition, attempt).is_ok() {
                continue;
            }
            let outcome = match self.runtimes[index].as_mut() {
                Some(runtime) => runtime.fail_start_attempt(now_ms, FailureReason::StartFailed)?,
                None => AttemptOutcome::Failed,
            };
            self.apply_attempt_outcome(index, outcome);
            if self.state == ManagerState::Failed {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Reports that a service finished initialization and is healthy.
    pub fn report_ready(&mut self, id: ServiceId, now_ms: u64) -> Result<(), ServiceError> {
        let index = self.index_of(id).ok_or(ServiceError::UnknownService)?;
        match self.runtimes[index].as_mut() {
            Some(runtime) => runtime.mark_ready(now_ms)?,
            None => return Err(ServiceError::UnknownService),
        }
        if !self.endpoint_registered[index] {
            let definition = self
                .graph
                .get(&id)
                .copied()
                .ok_or(ServiceError::UnknownService)?;
            self.broker.register_endpoint(
                definition.id,
                definition.version,
                definition.origin,
                definition.capabilities,
            )?;
            self.endpoint_registered[index] = true;
        }
        Ok(())
    }

    /// Reports a failed start attempt for a starting service.
    pub fn report_start_failure(
        &mut self,
        id: ServiceId,
        now_ms: u64,
        reason: FailureReason,
    ) -> Result<(), ServiceError> {
        let index = self.index_of(id).ok_or(ServiceError::UnknownService)?;
        let outcome = match self.runtimes[index].as_mut() {
            Some(runtime) => runtime.fail_start_attempt(now_ms, reason)?,
            None => return Err(ServiceError::UnknownService),
        };
        self.apply_attempt_outcome(index, outcome);
        Ok(())
    }

    /// Reports a crash of a ready service (or failed start of a starting one).
    pub fn report_crash(&mut self, id: ServiceId, now_ms: u64) -> Result<(), ServiceError> {
        let index = self.index_of(id).ok_or(ServiceError::UnknownService)?;
        self.revoke_service(index);
        let outcome = match self.runtimes[index].as_mut() {
            Some(runtime) => match runtime.state() {
                LifecycleState::Ready => runtime.on_crash(now_ms)?,
                LifecycleState::Starting => {
                    runtime.fail_start_attempt(now_ms, FailureReason::Crashed)?
                }
                _ => return Err(ServiceError::InvalidState),
            },
            None => return Err(ServiceError::UnknownService),
        };
        self.apply_attempt_outcome(index, outcome);
        Ok(())
    }

    /// Reports a health observation. Degraded health for a ready service is
    /// contained as a crash so bounded restart/fallback policy applies.
    pub fn report_health(
        &mut self,
        id: ServiceId,
        health: HealthState,
        now_ms: u64,
    ) -> Result<(), ServiceError> {
        let index = self.index_of(id).ok_or(ServiceError::UnknownService)?;
        let ready = self.runtimes[index]
            .as_ref()
            .is_some_and(|runtime| runtime.state() == LifecycleState::Ready);
        if ready && matches!(health, HealthState::Unhealthy | HealthState::TimedOut) {
            self.report_crash(id, now_ms)
        } else {
            Ok(())
        }
    }

    /// Begins an ordered graceful shutdown. Dependents are stopped before
    /// their dependencies, matching `ServiceGraph::stop_order`.
    pub fn request_shutdown(&mut self) -> Result<(), ServiceError> {
        match self.state {
            ManagerState::Stopping | ManagerState::Stopped => {
                return Err(ServiceError::InvalidState);
            }
            ManagerState::Idle => {
                self.state = ManagerState::Stopped;
                return Ok(());
            }
            _ => {}
        }
        let mut order = [None; MAX_SERVICES];
        let count = self.graph.stop_order(&mut order)?;
        self.stop_order = order;
        self.stop_len = count;
        self.stop_index = 0;
        self.stop_issued = [false; MAX_SERVICES];
        self.pending_start = [false; MAX_SERVICES];
        self.stage_open = false;
        self.state = ManagerState::Stopping;
        Ok(())
    }

    /// Completes a requested graceful stop for a service.
    pub fn report_stopped(&mut self, id: ServiceId, _now_ms: u64) -> Result<(), ServiceError> {
        let index = self.index_of(id).ok_or(ServiceError::UnknownService)?;
        let runtime = self.runtimes[index]
            .as_mut()
            .ok_or(ServiceError::UnknownService)?;
        runtime.mark_stopped()?;
        self.revoke_service(index);
        if self.broker.unregister_endpoint(&id) {
            self.endpoint_registered[index] = false;
        }
        self.stop_issued[index] = false;
        Ok(())
    }

    /// Builds a deterministic status summary for Settings/System Monitor.
    pub fn status_summary(&self) -> Result<StatusSummary, ServiceError> {
        let mut summary = StatusSummary::new();
        for index in 0..self.len {
            let Some(runtime) = self.runtimes[index].as_ref() else {
                continue;
            };
            let definition = self
                .graph
                .get(&self.ids[index])
                .ok_or(ServiceError::UnknownService)?;
            summary.push(StatusEntry::from_runtime(definition.class, runtime))?;
        }
        Ok(summary)
    }

    /// Checks resource usage against the default limits for a service class.
    pub fn check_service_quota(
        &self,
        id: ServiceId,
        usage: &ServiceUsage,
    ) -> Result<(), ServiceError> {
        let definition = self.graph.get(&id).ok_or(ServiceError::UnknownService)?;
        let limits = if definition.class == ServiceClass::BuiltinCritical {
            ServiceLimits::critical()
        } else {
            ServiceLimits::default_optional()
        };
        validate_limits(&limits)?;
        check_limits(&limits, usage).map_err(|_| ServiceError::QuotaExceeded)
    }

    /// Returns the lifecycle state of one registered service.
    pub fn service_state(&self, id: ServiceId) -> Option<LifecycleState> {
        let index = self.index_of(id)?;
        self.runtimes[index].as_ref().map(ServiceRuntime::state)
    }

    /// Returns true when a service is ready and healthy.
    pub fn is_serving(&self, id: ServiceId) -> bool {
        self.index_of(id)
            .and_then(|index| self.runtimes[index].as_ref())
            .is_some_and(ServiceRuntime::can_serve)
    }

    fn index_of(&self, id: ServiceId) -> Option<usize> {
        self.ids[..self.len].iter().position(|item| *item == id)
    }

    fn revoke_service(&mut self, index: usize) {
        let id = self.ids[index];
        self.broker.revoke_service(&id);
    }

    fn revoke_and_note_optional(&mut self, index: usize) {
        self.revoke_service(index);
        let is_critical = self
            .graph
            .get(&self.ids[index])
            .is_some_and(|definition| definition.class == ServiceClass::BuiltinCritical);
        if !is_critical {
            self.optional_degraded = true;
            if self.state == ManagerState::Running {
                self.state = ManagerState::Degraded;
            }
        }
    }

    fn apply_attempt_outcome(&mut self, index: usize, outcome: AttemptOutcome) {
        match outcome {
            AttemptOutcome::RetryStarted => {
                self.pending_start[index] = true;
            }
            AttemptOutcome::BackoffScheduled => {
                self.pending_start[index] = false;
                self.revoke_and_note_optional(index);
            }
            AttemptOutcome::Failed => {
                self.pending_start[index] = false;
                self.handle_terminal_failure(index);
            }
        }
    }

    fn handle_terminal_failure(&mut self, index: usize) {
        self.revoke_service(index);
        let is_critical = self
            .graph
            .get(&self.ids[index])
            .is_some_and(|definition| definition.class == ServiceClass::BuiltinCritical);
        if is_critical {
            self.critical_failed = true;
            self.state = ManagerState::Failed;
        } else {
            self.optional_degraded = true;
            if matches!(self.state, ManagerState::Starting | ManagerState::Running) {
                self.state = ManagerState::Degraded;
            }
        }
    }

    fn open_stage(&mut self, now_ms: u64) -> Result<(), ServiceError> {
        let stage = *self
            .plan
            .get(self.stage_index)
            .ok_or(ServiceError::InvalidState)?;
        let mut ids = [ServiceId::empty(); 16];
        let mut count = 0usize;
        for id in stage.iter() {
            if count >= ids.len() {
                return Err(ServiceError::Capacity);
            }
            ids[count] = id;
            count += 1;
        }
        for id in &ids[..count] {
            let index = self.index_of(*id).ok_or(ServiceError::UnknownService)?;
            let definition = self
                .graph
                .get(id)
                .copied()
                .ok_or(ServiceError::UnknownService)?;
            let dependency_failed = definition.requires.iter().any(|dependency| {
                self.index_of(*dependency).is_some_and(|dependency_index| {
                    self.runtimes[dependency_index]
                        .as_ref()
                        .is_some_and(|runtime| runtime.state() == LifecycleState::Failed)
                })
            });
            let runtime = self.runtimes[index]
                .as_mut()
                .ok_or(ServiceError::UnknownService)?;
            if dependency_failed {
                runtime.fail_without_start(FailureReason::StartFailed)?;
                self.pending_start[index] = false;
                self.handle_terminal_failure(index);
                continue;
            }
            if runtime.state() == LifecycleState::Stopped {
                runtime.begin_start(now_ms)?;
                self.pending_start[index] = true;
            }
        }
        Ok(())
    }

    fn stage_complete(&self) -> bool {
        let Some(stage) = self.plan.get(self.stage_index) else {
            return true;
        };
        for id in stage.iter() {
            let Some(index) = self.index_of(id) else {
                return false;
            };
            let Some(definition) = self.graph.get(&id) else {
                return false;
            };
            let state = self.runtimes[index]
                .as_ref()
                .map(ServiceRuntime::state)
                .unwrap_or(LifecycleState::Stopped);
            if definition.class == ServiceClass::BuiltinCritical {
                if state != LifecycleState::Ready {
                    return false;
                }
            } else if !matches!(
                state,
                LifecycleState::Ready
                    | LifecycleState::Failed
                    | LifecycleState::Backoff
                    | LifecycleState::Stopped
            ) {
                return false;
            }
        }
        true
    }

    fn enter_running_state(&mut self) {
        if matches!(self.state, ManagerState::Starting | ManagerState::Running) {
            self.state = if self.optional_degraded {
                ManagerState::Degraded
            } else {
                ManagerState::Running
            };
        }
    }

    fn tick_shutdown(&mut self, port: &mut dyn ServicePort) -> Result<(), ServiceError> {
        loop {
            if self.stop_index >= self.stop_len {
                self.state = ManagerState::Stopped;
                return Ok(());
            }
            let id = match self.stop_order[self.stop_index] {
                Some(id) => id,
                None => {
                    self.stop_index += 1;
                    continue;
                }
            };
            let index = self.index_of(id).ok_or(ServiceError::UnknownService)?;
            let state = self.runtimes[index]
                .as_ref()
                .map(ServiceRuntime::state)
                .unwrap_or(LifecycleState::Stopped);
            if state == LifecycleState::Stopped {
                self.revoke_service(index);
                if self.broker.unregister_endpoint(&id) {
                    self.endpoint_registered[index] = false;
                }
                self.stop_issued[index] = false;
                self.stop_index += 1;
                continue;
            }
            if self.stop_issued[index] {
                return Ok(());
            }
            if let Some(runtime) = self.runtimes[index].as_mut() {
                runtime.request_stop()?;
            }
            let definition = self
                .graph
                .get(&id)
                .copied()
                .ok_or(ServiceError::UnknownService)?;
            self.stop_issued[index] = true;
            if port.stop(&definition).is_err() {
                // A process that cannot be signalled is treated as stopped so
                // shutdown remains bounded; its runtime record is finalized.
                if let Some(runtime) = self.runtimes[index].as_mut() {
                    let _ = runtime.mark_stopped();
                }
                self.revoke_service(index);
                if self.broker.unregister_endpoint(&id) {
                    self.endpoint_registered[index] = false;
                }
                self.stop_issued[index] = false;
                self.stop_index += 1;
                continue;
            }
            return Ok(());
        }
    }
}

/// Returns true when a service class is a built-in critical class.
pub const fn is_critical_class(class: ServiceClass) -> bool {
    matches!(class, ServiceClass::BuiltinCritical)
}

/// Validates a manifest-defined optional limit set and enforces the approved
/// maximum optional payload/handle/memory policy.
pub fn check_service_limits(
    limits: &ServiceLimits,
    usage: &ServiceUsage,
) -> Result<(), ServiceError> {
    validate_limits(limits)?;
    check_limits(limits, usage).map_err(|_| ServiceError::QuotaExceeded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::builtin_critical_graph;
    use crate::ids::{Capability, ServiceOrigin, Version, trigger};
    use crate::manifest::parse_manifest;
    use crate::parse_manifest_with_origin;
    use crate::{MAX_RESTARTS, RESTART_BACKOFF_MS, STABLE_RUN_MS};
    use std::vec::Vec;

    const ONE: Version = Version::new(1, 0, 0);

    #[derive(Default)]
    struct RecordingPort {
        starts: Vec<(ServiceId, u8)>,
        stops: Vec<ServiceId>,
        fail_start: Option<ServiceId>,
        fail_stop: Option<ServiceId>,
    }

    impl ServicePort for RecordingPort {
        fn start(
            &mut self,
            definition: &ServiceDefinition,
            attempt: u8,
        ) -> Result<(), ServiceError> {
            self.starts.push((definition.id, attempt));
            if self.fail_start == Some(definition.id) {
                Err(ServiceError::InvalidState)
            } else {
                Ok(())
            }
        }

        fn stop(&mut self, definition: &ServiceDefinition) -> Result<(), ServiceError> {
            self.stops.push(definition.id);
            if self.fail_stop == Some(definition.id) {
                Err(ServiceError::InvalidState)
            } else {
                Ok(())
            }
        }
    }

    fn id(text: &str) -> ServiceId {
        ServiceId::parse(text).unwrap()
    }

    fn def(text: &str, class: ServiceClass, requires: &[&str]) -> ServiceDefinition {
        let mut definition =
            ServiceDefinition::new(id(text), ONE, class, ServiceOrigin::SignedOfficial);
        definition.triggers = if class == ServiceClass::BuiltinCritical {
            trigger::BOOT
        } else {
            trigger::BOOT | trigger::ON_DEMAND
        };
        definition.autostart = class != ServiceClass::UserSession;
        for required in requires {
            definition.requires.push(id(required)).unwrap();
        }
        definition
    }

    fn graph(defs: &[ServiceDefinition]) -> ServiceGraph {
        let mut graph = ServiceGraph::new();
        for definition in defs {
            graph.register(*definition).unwrap();
        }
        graph
    }

    fn ready(manager: &mut ServiceManager, target: ServiceId, now: u64) {
        assert!(manager.status_summary().is_ok());
        manager.report_ready(target, now).unwrap();
    }

    #[test]
    fn normal_dependency_ordered_startup_and_status() {
        let g = graph(&[
            def("org.nova.storage", ServiceClass::BuiltinCritical, &[]),
            def(
                "org.nova.security",
                ServiceClass::BuiltinCritical,
                &["org.nova.storage"],
            ),
            def(
                "org.nova.optional",
                ServiceClass::OptionalSystem,
                &["org.nova.security"],
            ),
        ]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort::default();
        assert_eq!(manager.state(), ManagerState::Idle);
        manager.begin().unwrap();
        assert_eq!(manager.state(), ManagerState::Starting);
        // First tick opens stage 0; second tick starts it.
        manager.tick(0, &mut port).unwrap();
        manager.tick(0, &mut port).unwrap();
        assert_eq!(port.starts[0], (id("org.nova.storage"), 1));
        ready(&mut manager, id("org.nova.storage"), 10);
        manager.tick(20, &mut port).unwrap();
        assert_eq!(port.starts[1], (id("org.nova.security"), 1));
        ready(&mut manager, id("org.nova.security"), 30);
        manager.tick(40, &mut port).unwrap();
        assert_eq!(port.starts[2], (id("org.nova.optional"), 1));
        ready(&mut manager, id("org.nova.optional"), 50);
        manager.tick(60, &mut port).unwrap();
        assert_eq!(manager.state(), ManagerState::Running);
        assert!(manager.startup_complete());
        assert!(!manager.critical_failure());
        assert!(manager.is_serving(id("org.nova.storage")));
        let summary = manager.status_summary().unwrap();
        assert_eq!(summary.len(), 3);
        assert!(summary.critical_ready());
        assert_eq!(summary.failed_count(), 0);
        let mut text = [0u8; 512];
        let len = summary.render_text(&mut text).unwrap();
        assert!(
            core::str::from_utf8(&text[..len])
                .unwrap()
                .contains("org.nova.storage=ready,healthy,ready=yes,restarts=0")
        );
    }

    #[test]
    fn duplicate_or_missing_dependency_graphs_are_rejected_before_begin() {
        let mut g = ServiceGraph::new();
        let missing = def(
            "org.nova.app",
            ServiceClass::OptionalSystem,
            &["org.nova.absent"],
        );
        g.register(missing).unwrap();
        assert_eq!(
            ServiceManager::new(g).err(),
            Some(ServiceError::MissingDependency)
        );
        // Malformed manifest bytes are rejected before any graph exists.
        assert!(
            parse_manifest("id = \"Bad ID\"\nversion = \"1.0.0\"\nclass = \"optional\"\n").is_err()
        );
        let parsed = parse_manifest_with_origin(
            "id = \"org.nova.app\"\nversion = \"1.0.0\"\nclass = \"optional\"\ntriggers = [\"on-demand\"]\nrequires = []\nwants = []\ncapabilities = []\nautostart = false\n",
            ServiceOrigin::SignedOfficial,
        )
        .unwrap();
        assert_eq!(parsed.origin, ServiceOrigin::SignedOfficial);
    }

    #[test]
    fn optional_failure_degrades_but_does_not_block_startup() {
        let g = graph(&[
            def("org.nova.core", ServiceClass::BuiltinCritical, &[]),
            def(
                "org.nova.audio",
                ServiceClass::OptionalSystem,
                &["org.nova.core"],
            ),
        ]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort::default();
        manager.begin().unwrap();
        manager.tick(0, &mut port).unwrap();
        ready(&mut manager, id("org.nova.core"), 1);
        manager.tick(2, &mut port).unwrap();
        assert_eq!(port.starts[1].0, id("org.nova.audio"));
        // Two failed start attempts schedule one-second backoff.
        manager
            .report_start_failure(id("org.nova.audio"), 10, FailureReason::StartFailed)
            .unwrap();
        manager.tick(10, &mut port).unwrap();
        assert_eq!(port.starts.len(), 3);
        assert_eq!(port.starts[2].1, 2);
        manager
            .report_start_failure(id("org.nova.audio"), 20, FailureReason::StartFailed)
            .unwrap();
        assert_eq!(
            manager.service_state(id("org.nova.audio")),
            Some(LifecycleState::Backoff)
        );
        manager.tick(21, &mut port).unwrap();
        assert!(manager.startup_complete());
        assert_eq!(manager.state(), ManagerState::Degraded);
        assert!(manager.optional_degraded());
        assert!(!manager.critical_failure());
        assert!(manager.is_serving(id("org.nova.core")));
        // Backoff expires and the optional service restarts without blocking.
        let restart_at = 20 + RESTART_BACKOFF_MS[0];
        manager.tick(restart_at, &mut port).unwrap();
        assert_eq!(
            manager.service_state(id("org.nova.audio")),
            Some(LifecycleState::Starting)
        );
        assert_eq!(port.starts.len(), 4);
        manager
            .report_ready(id("org.nova.audio"), restart_at + 1)
            .unwrap();
        assert!(manager.is_serving(id("org.nova.audio")));
    }

    #[test]
    fn critical_failure_halts_after_bounded_retries() {
        let core = id("org.nova.core");
        let g = graph(&[def("org.nova.core", ServiceClass::BuiltinCritical, &[])]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort {
            fail_start: Some(core),
            ..RecordingPort::default()
        };
        manager.begin().unwrap();
        let mut now = 0u64;
        manager.tick(now, &mut port).unwrap();
        // Each retry cycle has two failed attempts then one-second backoff.
        let mut cycle = 0usize;
        while cycle <= MAX_RESTARTS as usize {
            assert_eq!(manager.state(), ManagerState::Starting);
            assert!(manager.service_state(core) == Some(LifecycleState::Starting));
            // Two callback failures: retry attempt 2 then backoff/exhaustion.
            now += 1;
            manager.tick(now, &mut port).unwrap();
            let Some(delay) = RESTART_BACKOFF_MS.get(cycle).copied() else {
                assert_eq!(manager.service_state(core), Some(LifecycleState::Failed));
                break;
            };
            now += delay;
            manager.tick(now, &mut port).unwrap();
            assert_eq!(manager.service_state(core), Some(LifecycleState::Starting));
            cycle += 1;
        }
        assert_eq!(manager.service_state(core), Some(LifecycleState::Failed));
        assert_eq!(manager.state(), ManagerState::Failed);
        assert!(manager.critical_failure());
        assert!(!manager.startup_complete());
        let starts_before = port.starts.len();
        manager.tick(now + 100_000, &mut port).unwrap();
        assert_eq!(manager.state(), ManagerState::Failed);
        assert_eq!(port.starts.len(), starts_before);
    }

    #[test]
    fn start_timeout_retries_then_backs_off() {
        let g = graph(&[def("org.nova.core", ServiceClass::BuiltinCritical, &[])]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort::default();
        manager.begin().unwrap();
        manager.tick(0, &mut port).unwrap();
        assert_eq!(port.starts.len(), 1);
        manager.tick(9_999, &mut port).unwrap();
        assert_eq!(port.starts.len(), 1);
        manager.tick(10_000, &mut port).unwrap();
        assert_eq!(port.starts.len(), 2);
        assert_eq!(port.starts[1].1, 2);
        assert_eq!(
            manager.service_state(id("org.nova.core")),
            Some(LifecycleState::Starting)
        );
        manager.tick(20_000, &mut port).unwrap();
        assert_eq!(
            manager.service_state(id("org.nova.core")),
            Some(LifecycleState::Backoff)
        );
        assert_eq!(manager.state(), ManagerState::Starting);
    }

    #[test]
    fn start_callback_error_consumes_attempt_and_retries() {
        let core = id("org.nova.core");
        let g = graph(&[def("org.nova.core", ServiceClass::BuiltinCritical, &[])]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort {
            fail_start: Some(core),
            ..RecordingPort::default()
        };
        manager.begin().unwrap();
        manager.tick(0, &mut port).unwrap();
        // First callback failed; RetryStarted sets pending for attempt 2 and
        // the next tick invokes the callback again.
        assert_eq!(port.starts.len(), 1);
        assert_eq!(manager.service_state(core), Some(LifecycleState::Starting));
        manager.tick(1, &mut port).unwrap();
        assert_eq!(port.starts.len(), 2);
        assert_eq!(port.starts[1].1, 2);
        assert_eq!(manager.service_state(core), Some(LifecycleState::Backoff));
    }

    #[test]
    fn crash_restart_backoff_and_stable_run_reset() {
        let g = graph(&[
            def("org.nova.core", ServiceClass::BuiltinCritical, &[]),
            def(
                "org.nova.worker",
                ServiceClass::OptionalSystem,
                &["org.nova.core"],
            ),
        ]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort::default();
        manager.begin().unwrap();
        manager.tick(0, &mut port).unwrap();
        ready(&mut manager, id("org.nova.core"), 1);
        manager.tick(2, &mut port).unwrap();
        let worker = id("org.nova.worker");
        ready(&mut manager, worker, 10);
        manager.tick(11, &mut port).unwrap();
        assert_eq!(manager.state(), ManagerState::Running);
        // Crash at 20 ms: first backoff is 1s.
        manager.report_crash(worker, 20).unwrap();
        assert_eq!(manager.service_state(worker), Some(LifecycleState::Backoff));
        assert_eq!(manager.state(), ManagerState::Degraded);
        manager.tick(20 + RESTART_BACKOFF_MS[0], &mut port).unwrap();
        assert_eq!(
            manager.service_state(worker),
            Some(LifecycleState::Starting)
        );
        ready(&mut manager, worker, 20 + RESTART_BACKOFF_MS[0] + 1);
        // Staying ready for STABLE_RUN_MS resets the restart counter.
        let ready_at = 20 + RESTART_BACKOFF_MS[0] + 1;
        manager.tick(ready_at + STABLE_RUN_MS, &mut port).unwrap();
        manager
            .report_crash(worker, ready_at + STABLE_RUN_MS + 1)
            .unwrap();
        // Counter reset means the next backoff is again the first delay.
        let status = manager.status_summary().unwrap();
        let entry = status.iter().find(|entry| entry.id == worker).unwrap();
        assert_eq!(entry.restarts, 1);
    }

    #[test]
    fn health_failure_is_contained_as_crash() {
        let g = graph(&[def("org.nova.opt", ServiceClass::OptionalSystem, &[])]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort::default();
        manager.begin().unwrap();
        manager.tick(0, &mut port).unwrap();
        let opt = id("org.nova.opt");
        ready(&mut manager, opt, 1);
        manager.tick(2, &mut port).unwrap();
        manager.report_health(opt, HealthState::Healthy, 3).unwrap();
        assert!(manager.is_serving(opt));
        manager
            .report_health(opt, HealthState::Unhealthy, 4)
            .unwrap();
        assert_eq!(manager.service_state(opt), Some(LifecycleState::Backoff));
        assert_eq!(manager.state(), ManagerState::Degraded);
    }

    #[test]
    fn capability_grants_revoked_on_crash_and_shutdown() {
        let storage = id("org.nova.storage");
        let app = id("org.nova.app");
        // Both definitions declare storage-read so a real grant is authorized.
        let mut granted = def("org.nova.storage", ServiceClass::BuiltinCritical, &[]);
        granted.capabilities.push(Capability::StorageRead).unwrap();
        let mut consumer = def(
            "org.nova.app",
            ServiceClass::OptionalSystem,
            &["org.nova.storage"],
        );
        consumer.capabilities.push(Capability::StorageRead).unwrap();
        let g = graph(&[granted, consumer]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort::default();
        manager.begin().unwrap();
        manager.tick(0, &mut port).unwrap();
        manager.report_ready(storage, 1).unwrap();
        manager.tick(2, &mut port).unwrap();
        manager.report_ready(app, 3).unwrap();
        manager.tick(4, &mut port).unwrap();
        assert_eq!(manager.state(), ManagerState::Running);
        manager
            .broker_mut()
            .grant(app, ONE, storage, ONE, Capability::StorageRead)
            .unwrap();
        assert!(
            manager
                .broker()
                .authorize(app, ONE, storage, ONE, Capability::StorageRead, 5)
                .is_ok()
        );
        manager.report_crash(app, 6).unwrap();
        assert_eq!(manager.broker().grant_count(), 0);
        assert_eq!(
            manager
                .broker()
                .authorize(app, ONE, storage, ONE, Capability::StorageRead, 7),
            Err(ServiceError::CapabilityDenied)
        );
        // Recover the optional service, grant again, then shutdown revokes.
        manager.tick(6 + RESTART_BACKOFF_MS[0], &mut port).unwrap();
        manager.report_ready(app, 2000).unwrap();
        manager
            .broker_mut()
            .grant(app, ONE, storage, ONE, Capability::StorageRead)
            .unwrap();
        assert_eq!(manager.broker().grant_count(), 1);
        manager.request_shutdown().unwrap();
        manager.tick(3000, &mut port).unwrap();
        manager.report_stopped(app, 3001).unwrap();
        assert_eq!(manager.broker().grant_count(), 0);
        manager.tick(3002, &mut port).unwrap();
        manager.report_stopped(storage, 3003).unwrap();
        manager.tick(3004, &mut port).unwrap();
        assert_eq!(manager.state(), ManagerState::Stopped);
    }

    #[test]
    fn shutdown_stops_dependents_before_dependencies() {
        let g = graph(&[
            def("org.nova.base", ServiceClass::BuiltinCritical, &[]),
            def(
                "org.nova.mid",
                ServiceClass::BuiltinCritical,
                &["org.nova.base"],
            ),
            def(
                "org.nova.top",
                ServiceClass::BuiltinCritical,
                &["org.nova.mid"],
            ),
        ]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort::default();
        manager.begin().unwrap();
        for (target, now) in [
            ("org.nova.base", 1u64),
            ("org.nova.mid", 2),
            ("org.nova.top", 3),
        ] {
            manager.tick(now, &mut port).unwrap();
            manager.report_ready(id(target), now + 10).unwrap();
        }
        manager.tick(20, &mut port).unwrap();
        assert_eq!(manager.state(), ManagerState::Running);
        manager.request_shutdown().unwrap();
        assert_eq!(manager.state(), ManagerState::Stopping);
        let expected = ["org.nova.top", "org.nova.mid", "org.nova.base"];
        for (step, expected_id) in expected.iter().enumerate() {
            manager.tick(100 + step as u64, &mut port).unwrap();
            assert_eq!(port.stops.len(), step + 1);
            assert_eq!(port.stops[step], id(expected_id));
            manager
                .report_stopped(id(expected_id), 110 + step as u64)
                .unwrap();
        }
        manager.tick(200, &mut port).unwrap();
        assert_eq!(manager.state(), ManagerState::Stopped);
        assert!(!manager.is_serving(id("org.nova.base")));
    }

    #[test]
    fn start_failure_due_to_missing_required_dependency_forces_service_failed() {
        // Build a graph whose required dependency is optional so a failed
        // dependency can occur at runtime without being a critical class.
        let mut dependent = def(
            "org.nova.dependent",
            ServiceClass::BuiltinCritical,
            &["org.nova.dep"],
        );
        let dep = def("org.nova.dep", ServiceClass::BuiltinCritical, &[]);
        dependent.triggers = trigger::BOOT;
        let g = graph(&[dep, dependent]);
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort {
            fail_start: Some(id("org.nova.dep")),
            ..RecordingPort::default()
        };
        manager.begin().unwrap();
        // Fail attempts for dep until terminal; dependent must never start.
        let mut now = 0u64;
        manager.tick(now, &mut port).unwrap();
        for delay in RESTART_BACKOFF_MS {
            now += 1;
            manager.tick(now, &mut port).unwrap();
            now += delay;
            manager.tick(now, &mut port).unwrap();
        }
        now += 1;
        manager.tick(now, &mut port).unwrap();
        assert_eq!(
            manager.service_state(id("org.nova.dep")),
            Some(LifecycleState::Failed)
        );
        assert_eq!(manager.state(), ManagerState::Failed);
        assert!(manager.critical_failure());
        assert!(
            !port
                .starts
                .iter()
                .any(|(service, _)| *service == id("org.nova.dependent"))
        );
    }

    #[test]
    fn max_restarts_matches_policy_and_quota_is_enforced() {
        assert_eq!(MAX_RESTARTS, 3);
        let g = graph(&[def("org.nova.core", ServiceClass::BuiltinCritical, &[])]);
        let manager = ServiceManager::new(g).unwrap();
        let core = id("org.nova.core");
        let over = ServiceUsage {
            memory_bytes: 65 * 1024 * 1024,
            ..ServiceUsage::default()
        };
        assert_eq!(
            manager.check_service_quota(core, &over),
            Err(ServiceError::QuotaExceeded)
        );
        let ok = ServiceUsage {
            memory_bytes: 1024,
            handles: 4,
            ..ServiceUsage::default()
        };
        assert!(manager.check_service_quota(core, &ok).is_ok());
        let optional = ServiceLimits::default_optional();
        let usage = ServiceUsage {
            handles: optional.max_handles + 1,
            ..ServiceUsage::default()
        };
        assert_eq!(
            check_service_limits(&optional, &usage),
            Err(ServiceError::QuotaExceeded)
        );
    }

    #[test]
    fn built_in_critical_graph_orchestrates_with_mock_port() {
        let g = builtin_critical_graph().unwrap();
        let mut manager = ServiceManager::new(g).unwrap();
        let mut port = RecordingPort::default();
        manager.begin().unwrap();
        // Drive all critical services to ready in startup order.
        let mut now = 0u64;
        let mut started = 0usize;
        while !manager.startup_complete() && now < 1000 {
            manager.tick(now, &mut port).unwrap();
            if port.starts.len() > started {
                let (service, _) = port.starts[started];
                started += 1;
                manager.report_ready(service, now + 1).unwrap();
            }
            now += 1;
        }
        assert!(manager.startup_complete());
        assert_eq!(manager.state(), ManagerState::Running);
        assert_eq!(started, 9);
        assert!(manager.status_summary().unwrap().critical_ready());
    }
}
