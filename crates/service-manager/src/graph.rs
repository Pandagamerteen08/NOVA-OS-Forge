//! Dependency graph, deterministic startup plan and bootstrap definitions.

use crate::ids::{
    Capability, ServiceClass, ServiceDefinition, ServiceId, ServiceOrigin, Version, trigger,
};
use crate::manifest::validate_definition;
use crate::{MAX_SERVICES, MAX_STAGE_SERVICES, MAX_STAGES, ServiceError};

/// Built-in critical service identifiers in the approved boot order group.
pub const CRITICAL_SERVICE_IDS: [&str; 9] = [
    "org.nova.service-manager",
    "org.nova.storage",
    "org.nova.security",
    "org.nova.settings",
    "org.nova.input",
    "org.nova.display",
    "org.nova.session",
    "org.nova.startup",
    "org.nova.recovery",
];

/// One startup stage. Required stages contain one service and are sequential;
/// optional stages are parallel batches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartupStage {
    parallel: bool,
    services: [Option<ServiceId>; MAX_STAGE_SERVICES],
    len: u8,
}

impl StartupStage {
    /// Creates an empty stage.
    pub const fn new(parallel: bool) -> Self {
        Self {
            parallel,
            services: [None; MAX_STAGE_SERVICES],
            len: 0,
        }
    }

    /// Returns true when the services in this stage start in parallel.
    pub const fn is_parallel(&self) -> bool {
        self.parallel
    }

    /// Appends a service identifier or fails when the stage is full.
    pub fn push(&mut self, id: ServiceId) -> Result<(), ServiceError> {
        let len = self.len as usize;
        if len >= MAX_STAGE_SERVICES {
            return Err(ServiceError::Capacity);
        }
        self.services[len] = Some(id);
        self.len += 1;
        Ok(())
    }

    /// Returns the number of services in the stage.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true when the stage has no services.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterates over the stage services in deterministic order.
    pub fn iter(&self) -> impl Iterator<Item = ServiceId> + '_ {
        self.services[..self.len as usize]
            .iter()
            .filter_map(|item| *item)
    }
}

/// Bounded startup plan made of sequential required stages and parallel
/// optional stages.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartupPlan {
    stages: [Option<StartupStage>; MAX_STAGES],
    len: u8,
}

impl StartupPlan {
    /// Creates an empty plan.
    pub const fn empty() -> Self {
        Self {
            stages: [None; MAX_STAGES],
            len: 0,
        }
    }

    /// Returns the number of stages.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true when there are no stages.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns one stage by index.
    pub fn get(&self, index: usize) -> Option<&StartupStage> {
        self.stages.get(index).and_then(|stage| stage.as_ref())
    }

    /// Iterates over all stages in order.
    pub fn iter(&self) -> impl Iterator<Item = &StartupStage> + '_ {
        self.stages[..self.len as usize]
            .iter()
            .filter_map(|stage| stage.as_ref())
    }

    fn push(&mut self, stage: StartupStage) -> Result<(), ServiceError> {
        let len = self.len as usize;
        if len >= MAX_STAGES || stage.is_empty() {
            return Err(ServiceError::Capacity);
        }
        self.stages[len] = Some(stage);
        self.len += 1;
        Ok(())
    }
}

/// Bounded registry of service definitions.
#[derive(Clone, Copy)]
pub struct ServiceGraph {
    defs: [Option<ServiceDefinition>; MAX_SERVICES],
    len: u8,
}

impl ServiceGraph {
    /// Creates an empty graph.
    pub const fn new() -> Self {
        Self {
            defs: [None; MAX_SERVICES],
            len: 0,
        }
    }

    /// Registers one definition after structural validation.
    pub fn register(&mut self, definition: ServiceDefinition) -> Result<(), ServiceError> {
        if self.find_index(&definition.id).is_some() {
            return Err(ServiceError::DuplicateService);
        }
        validate_definition(&definition)?;
        let len = self.len as usize;
        if len >= MAX_SERVICES {
            return Err(ServiceError::Capacity);
        }
        self.defs[len] = Some(definition);
        self.len += 1;
        Ok(())
    }

    /// Returns the number of registered definitions.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true when the graph is empty.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Looks up a definition by identifier.
    pub fn get(&self, id: &ServiceId) -> Option<&ServiceDefinition> {
        self.find_index(id)
            .and_then(|index| self.defs[index].as_ref())
    }

    /// Iterates over registered definitions in registration order.
    pub fn iter(&self) -> impl Iterator<Item = &ServiceDefinition> + '_ {
        self.defs[..self.len as usize]
            .iter()
            .filter_map(|definition| definition.as_ref())
    }

    /// Validates dependency existence, duplicate dependencies and cycles.
    pub fn validate(&self) -> Result<(), ServiceError> {
        for definition in self.iter() {
            for dependency in definition.requires.iter().chain(definition.wants.iter()) {
                if self.find_index(dependency).is_none() {
                    return Err(ServiceError::MissingDependency);
                }
            }
        }
        let mut mask = [false; MAX_SERVICES];
        for item in &mut mask[..self.len as usize] {
            *item = true;
        }
        self.compute_layers(&mask)?;
        Ok(())
    }

    /// Builds the deterministic boot startup plan.
    ///
    /// Required core services are emitted one per sequential stage. Optional
    /// boot services at the same dependency layer are grouped into parallel
    /// stages. Dependencies always appear before dependents.
    pub fn startup_plan(&self) -> Result<StartupPlan, ServiceError> {
        self.validate()?;
        let mut mask = [false; MAX_SERVICES];
        let mut queue = [0usize; MAX_SERVICES];
        let mut head = 0usize;
        let mut tail = 0usize;

        for index in 0..self.len as usize {
            let definition = self.defs[index]
                .as_ref()
                .ok_or(ServiceError::UnknownService)?;
            if definition.is_boot_service() || definition.class == ServiceClass::BuiltinCritical {
                if definition.class == ServiceClass::UserSession {
                    return Err(ServiceError::InvalidTrigger);
                }
                mask[index] = true;
                if tail >= MAX_SERVICES {
                    return Err(ServiceError::Capacity);
                }
                queue[tail] = index;
                tail += 1;
            }
        }

        while head < tail {
            let index = queue[head];
            head += 1;
            let definition = self.defs[index]
                .as_ref()
                .ok_or(ServiceError::UnknownService)?;
            for dependency in definition.requires.iter().chain(definition.wants.iter()) {
                let dep_index = self
                    .find_index(dependency)
                    .ok_or(ServiceError::MissingDependency)?;
                let dep_definition = self.defs[dep_index]
                    .as_ref()
                    .ok_or(ServiceError::MissingDependency)?;
                if dep_definition.class == ServiceClass::UserSession {
                    return Err(ServiceError::InvalidTrigger);
                }
                if !mask[dep_index] {
                    mask[dep_index] = true;
                    if tail >= MAX_SERVICES {
                        return Err(ServiceError::Capacity);
                    }
                    queue[tail] = dep_index;
                    tail += 1;
                }
            }
        }

        let (layers, max_layer) = self.compute_layers(&mask)?;
        let mut plan = StartupPlan::empty();

        for layer in 0..=max_layer {
            let mut required = [0usize; MAX_STAGE_SERVICES];
            let mut required_len = 0usize;
            let mut optional = [0usize; MAX_STAGE_SERVICES];
            let mut optional_len = 0usize;

            for index in 0..self.len as usize {
                if !mask[index] || layers[index] != layer {
                    continue;
                }
                let definition = self.defs[index]
                    .as_ref()
                    .ok_or(ServiceError::UnknownService)?;
                let bucket = if definition.class == ServiceClass::BuiltinCritical {
                    &mut required
                } else {
                    &mut optional
                };
                let count = if definition.class == ServiceClass::BuiltinCritical {
                    required_len
                } else {
                    optional_len
                };
                if count >= MAX_STAGE_SERVICES {
                    return Err(ServiceError::Capacity);
                }
                bucket[count] = index;
                if definition.class == ServiceClass::BuiltinCritical {
                    required_len += 1;
                } else {
                    optional_len += 1;
                }
            }

            sort_indices(&self.defs, &mut required[..required_len]);
            sort_indices(&self.defs, &mut optional[..optional_len]);

            for index in &required[..required_len] {
                let definition = self.defs[*index]
                    .as_ref()
                    .ok_or(ServiceError::UnknownService)?;
                let mut stage = StartupStage::new(false);
                stage.push(definition.id)?;
                plan.push(stage)?;
            }

            let mut offset = 0usize;
            while offset < optional_len {
                let end = (offset + MAX_STAGE_SERVICES).min(optional_len);
                let mut stage = StartupStage::new(true);
                for index in &optional[offset..end] {
                    let definition = self.defs[*index]
                        .as_ref()
                        .ok_or(ServiceError::UnknownService)?;
                    stage.push(definition.id)?;
                }
                plan.push(stage)?;
                offset = end;
            }
        }

        Ok(plan)
    }

    /// Returns boot services in reverse dependency order for graceful stop.
    ///
    /// `out` is filled from the front; the returned count is the number of
    /// valid entries. Dependents always appear before their dependencies.
    pub fn stop_order(
        &self,
        out: &mut [Option<ServiceId>; MAX_SERVICES],
    ) -> Result<usize, ServiceError> {
        self.validate()?;
        let mut mask = [false; MAX_SERVICES];
        for (index, definition) in self.defs[..self.len as usize].iter().enumerate() {
            if definition
                .as_ref()
                .is_some_and(|item| item.is_boot_service())
            {
                mask[index] = true;
            }
        }
        let (layers, max_layer) = self.compute_layers(&mask)?;
        let mut count = 0usize;
        if max_layer == u8::MAX {
            return Ok(0);
        }
        let mut layer = max_layer;
        loop {
            let mut indices = [0usize; MAX_STAGE_SERVICES];
            let mut index_len = 0usize;
            for candidate in 0..self.len as usize {
                if mask[candidate] && layers[candidate] == layer {
                    if index_len >= MAX_STAGE_SERVICES {
                        return Err(ServiceError::Capacity);
                    }
                    indices[index_len] = candidate;
                    index_len += 1;
                }
            }
            sort_indices(&self.defs, &mut indices[..index_len]);
            for index in indices[..index_len].iter().rev() {
                let definition = self.defs[*index]
                    .as_ref()
                    .ok_or(ServiceError::UnknownService)?;
                if count >= out.len() {
                    return Err(ServiceError::Capacity);
                }
                out[count] = Some(definition.id);
                count += 1;
            }
            if layer == 0 {
                break;
            }
            layer -= 1;
        }
        Ok(count)
    }

    fn find_index(&self, id: &ServiceId) -> Option<usize> {
        for (index, definition) in self.defs[..self.len as usize].iter().enumerate() {
            if definition.as_ref().is_some_and(|item| item.id == *id) {
                return Some(index);
            }
        }
        None
    }

    fn compute_layers(
        &self,
        mask: &[bool; MAX_SERVICES],
    ) -> Result<([u8; MAX_SERVICES], u8), ServiceError> {
        let mut layers = [0u8; MAX_SERVICES];
        let mut max_layer = 0u8;
        let passes = self.len as usize + 1;

        for pass in 0..passes {
            let mut changed = false;
            for index in 0..self.len as usize {
                if !mask[index] {
                    continue;
                }
                let definition = self.defs[index]
                    .as_ref()
                    .ok_or(ServiceError::UnknownService)?;
                for dependency in definition.requires.iter().chain(definition.wants.iter()) {
                    let dependency_index = self
                        .find_index(dependency)
                        .ok_or(ServiceError::MissingDependency)?;
                    if !mask[dependency_index] {
                        continue;
                    }
                    let candidate = layers[dependency_index]
                        .checked_add(1)
                        .ok_or(ServiceError::Capacity)?;
                    if candidate > layers[index] {
                        if pass + 1 == passes {
                            return Err(ServiceError::DependencyCycle);
                        }
                        layers[index] = candidate;
                        if candidate > max_layer {
                            max_layer = candidate;
                        }
                        changed = true;
                    }
                }
            }
            if !changed {
                return Ok((layers, max_layer));
            }
        }
        Err(ServiceError::DependencyCycle)
    }
}

impl Default for ServiceGraph {
    fn default() -> Self {
        Self::new()
    }
}

fn sort_indices(defs: &[Option<ServiceDefinition>; MAX_SERVICES], indices: &mut [usize]) {
    let mut index = 1usize;
    while index < indices.len() {
        let key = indices[index];
        let key_id = defs[key].as_ref().map(|item| item.id);
        let mut position = index;
        while position > 0 {
            let previous = defs[indices[position - 1]].as_ref().map(|item| item.id);
            if previous <= key_id {
                break;
            }
            indices[position] = indices[position - 1];
            position -= 1;
        }
        indices[position] = key;
        index += 1;
    }
}

fn definition(
    id: &str,
    version: Version,
    class: ServiceClass,
    origin: ServiceOrigin,
) -> Result<ServiceDefinition, ServiceError> {
    Ok(ServiceDefinition::new(
        ServiceId::parse(id)?,
        version,
        class,
        origin,
    ))
}

fn add_requires(definition: &mut ServiceDefinition, ids: &[&str]) -> Result<(), ServiceError> {
    for id in ids {
        definition.requires.push(ServiceId::parse(id)?)?;
    }
    Ok(())
}

fn add_capabilities(
    definition: &mut ServiceDefinition,
    capabilities: &[Capability],
) -> Result<(), ServiceError> {
    for capability in capabilities {
        definition.capabilities.push(*capability)?;
    }
    Ok(())
}

/// Builds the built-in critical service graph in a stable order.
pub fn builtin_critical_graph() -> Result<ServiceGraph, ServiceError> {
    let mut graph = ServiceGraph::new();
    let one = Version::new(1, 0, 0);

    let mut service_manager = definition(
        "org.nova.service-manager",
        one,
        ServiceClass::BuiltinCritical,
        ServiceOrigin::Builtin,
    )?;
    add_capabilities(
        &mut service_manager,
        &[Capability::ServiceControl, Capability::SettingsRead],
    )?;
    graph.register(service_manager)?;

    let mut storage = definition(
        "org.nova.storage",
        one,
        ServiceClass::BuiltinCritical,
        ServiceOrigin::Builtin,
    )?;
    add_capabilities(
        &mut storage,
        &[Capability::StorageRead, Capability::StorageWrite],
    )?;
    graph.register(storage)?;

    let mut security = definition(
        "org.nova.security",
        one,
        ServiceClass::BuiltinCritical,
        ServiceOrigin::Builtin,
    )?;
    add_requires(&mut security, &["org.nova.storage"])?;
    add_capabilities(
        &mut security,
        &[Capability::StorageRead, Capability::SettingsRead],
    )?;
    graph.register(security)?;

    let mut settings = definition(
        "org.nova.settings",
        one,
        ServiceClass::BuiltinCritical,
        ServiceOrigin::Builtin,
    )?;
    add_requires(&mut settings, &["org.nova.storage"])?;
    add_capabilities(
        &mut settings,
        &[Capability::SettingsRead, Capability::SettingsWrite],
    )?;
    graph.register(settings)?;

    let mut input = definition(
        "org.nova.input",
        one,
        ServiceClass::BuiltinCritical,
        ServiceOrigin::Builtin,
    )?;
    add_capabilities(&mut input, &[Capability::InputRead])?;
    graph.register(input)?;

    let mut display = definition(
        "org.nova.display",
        one,
        ServiceClass::BuiltinCritical,
        ServiceOrigin::Builtin,
    )?;
    add_requires(&mut display, &["org.nova.input"])?;
    add_capabilities(&mut display, &[Capability::DisplayPresent])?;
    graph.register(display)?;

    let mut session = definition(
        "org.nova.session",
        one,
        ServiceClass::BuiltinCritical,
        ServiceOrigin::Builtin,
    )?;
    add_requires(
        &mut session,
        &["org.nova.display", "org.nova.security", "org.nova.settings"],
    )?;
    add_capabilities(
        &mut session,
        &[Capability::NotificationPost, Capability::ServiceControl],
    )?;
    graph.register(session)?;

    let mut startup = definition(
        "org.nova.startup",
        one,
        ServiceClass::BuiltinCritical,
        ServiceOrigin::Builtin,
    )?;
    add_capabilities(
        &mut startup,
        &[Capability::DisplayPresent, Capability::InputRead],
    )?;
    graph.register(startup)?;

    let mut recovery = definition(
        "org.nova.recovery",
        one,
        ServiceClass::BuiltinCritical,
        ServiceOrigin::Builtin,
    )?;
    add_requires(&mut recovery, &["org.nova.storage", "org.nova.security"])?;
    add_capabilities(
        &mut recovery,
        &[Capability::StorageRead, Capability::DeviceAccess],
    )?;
    graph.register(recovery)?;

    Ok(graph)
}

/// Signed-official optional service manifests used by packages and tests.
pub fn default_optional_manifests() -> [&'static str; 6] {
    [
        "id = \"org.nova.device-manager\"\nversion = \"1.0.0\"\nclass = \"optional\"\ntriggers = [\"boot\", \"device\"]\nrequires = [\"org.nova.storage\", \"org.nova.security\"]\ncapabilities = [\"device-access\", \"storage-read\"]\nautostart = true\n",
        "id = \"org.nova.network\"\nversion = \"1.0.0\"\nclass = \"optional\"\ntriggers = [\"boot\", \"on-demand\"]\nrequires = [\"org.nova.device-manager\"]\ncapabilities = [\"network-client\", \"network-listen\"]\nautostart = true\n",
        "id = \"org.nova.audio\"\nversion = \"1.0.0\"\nclass = \"optional\"\ntriggers = [\"boot\", \"device\"]\nrequires = [\"org.nova.device-manager\"]\ncapabilities = [\"audio-output\", \"audio-capture\"]\nautostart = true\n",
        "id = \"org.nova.notifications\"\nversion = \"1.0.0\"\nclass = \"optional\"\ntriggers = [\"on-demand\"]\nrequires = [\"org.nova.session\"]\ncapabilities = [\"notification-post\"]\nautostart = false\n",
        "id = \"org.nova.packages\"\nversion = \"1.0.0\"\nclass = \"optional\"\ntriggers = [\"on-demand\"]\nrequires = [\"org.nova.storage\", \"org.nova.security\"]\ncapabilities = [\"storage-read\", \"storage-write\", \"network-client\"]\nautostart = false\n",
        "id = \"org.nova.accessibility\"\nversion = \"1.0.0\"\nclass = \"optional\"\ntriggers = [\"on-demand\"]\nrequires = [\"org.nova.display\", \"org.nova.audio\"]\ncapabilities = [\"accessibility-tree\", \"audio-output\"]\nautostart = false\n",
    ]
}

/// Runtime-managed optional boot services in the approved cold-boot order.
///
/// The ring-3 service manager starts these services in this order and only
/// after their declared dependencies are ready. Display is not in this list:
/// it is started on demand by the first registry request.
pub const RUNTIME_BOOT_ORDER: [&str; 9] = [
    "org.nova.logging",
    "org.nova.device-manager",
    "org.nova.settings",
    "org.nova.accounts",
    "org.nova.packages",
    "org.nova.audio",
    "org.nova.network",
    "org.nova.update",
    "org.nova.recovery",
];

/// Runtime-managed on-demand services excluded from the boot plan.
pub const RUNTIME_ON_DEMAND_SERVICES: [&str; 1] = ["org.nova.display"];

/// Dependency edges `(dependent, dependency)` among runtime-managed services.
const RUNTIME_DEPENDENCIES: [(&str, &str); 2] = [
    ("org.nova.audio", "org.nova.device-manager"),
    ("org.nova.network", "org.nova.device-manager"),
];

/// Builds the validated graph for services launched by the ring-3 service
/// manager. Boot services are optional (a failure degrades but never blocks
/// the session); display is on-demand only.
pub fn runtime_service_graph() -> Result<ServiceGraph, ServiceError> {
    let mut graph = ServiceGraph::new();
    let one = Version::new(1, 0, 0);
    for id in RUNTIME_BOOT_ORDER {
        let mut def = definition(
            id,
            one,
            ServiceClass::OptionalSystem,
            ServiceOrigin::Builtin,
        )?;
        def.triggers = trigger::BOOT | trigger::ON_DEMAND;
        def.autostart = true;
        for (dependent, dependency) in RUNTIME_DEPENDENCIES {
            if dependent == id {
                add_requires(&mut def, &[dependency])?;
            }
        }
        graph.register(def)?;
    }
    for id in RUNTIME_ON_DEMAND_SERVICES {
        let mut def = definition(
            id,
            one,
            ServiceClass::OptionalSystem,
            ServiceOrigin::Builtin,
        )?;
        def.triggers = trigger::ON_DEMAND | trigger::DEVICE;
        def.autostart = false;
        for (dependent, dependency) in RUNTIME_DEPENDENCIES {
            if dependent == id {
                add_requires(&mut def, &[dependency])?;
            }
        }
        graph.register(def)?;
    }
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{InstanceMode, trigger};
    use crate::parse_manifest;

    fn graph_with(
        defs: &[(&str, ServiceClass, &[&str], &[&str])],
    ) -> Result<ServiceGraph, ServiceError> {
        let mut graph = ServiceGraph::new();
        for (id, class, requires, wants) in defs {
            let mut item = definition(
                id,
                Version::new(1, 0, 0),
                *class,
                ServiceOrigin::SignedOfficial,
            )?;
            if *class == ServiceClass::BuiltinCritical {
                item.triggers = trigger::BOOT;
                item.autostart = true;
            } else if *class == ServiceClass::OptionalSystem {
                item.triggers = trigger::BOOT | trigger::ON_DEMAND;
                item.autostart = true;
            } else {
                item.triggers = trigger::USER_SESSION;
                item.instance = InstanceMode::PerUserSession;
            }
            for dep in *requires {
                item.requires.push(ServiceId::parse(dep)?)?;
            }
            for dep in *wants {
                item.wants.push(ServiceId::parse(dep)?)?;
            }
            graph.register(item)?;
        }
        Ok(graph)
    }

    #[test]
    fn built_in_graph_is_valid_and_plans_required_sequentially() {
        let graph = builtin_critical_graph().expect("builtin graph");
        assert_eq!(graph.len(), CRITICAL_SERVICE_IDS.len());
        let plan = graph.startup_plan().expect("plan");
        assert!(!plan.is_empty());
        for stage in plan.iter() {
            assert!(!stage.is_parallel());
            assert_eq!(stage.len(), 1);
        }
        let mut positions = [0usize; MAX_SERVICES];
        let mut position = 0usize;
        for stage in plan.iter() {
            for id in stage.iter() {
                positions[position] = stage_index(&graph, &id);
                position += 1;
            }
        }
        let storage = stage_index(&graph, &ServiceId::parse("org.nova.storage").unwrap());
        let security = stage_index(&graph, &ServiceId::parse("org.nova.security").unwrap());
        let display = stage_index(&graph, &ServiceId::parse("org.nova.display").unwrap());
        let pos = |index: usize| {
            positions[..position]
                .iter()
                .position(|item| *item == index)
                .unwrap()
        };
        assert!(pos(storage) < pos(security));
        assert!(
            pos(display)
                < pos(stage_index(
                    &graph,
                    &ServiceId::parse("org.nova.session").unwrap()
                ))
        );
    }

    fn stage_index(graph: &ServiceGraph, id: &ServiceId) -> usize {
        graph.iter().position(|def| def.id == *id).unwrap()
    }

    #[test]
    fn optional_manifests_parse_and_join_the_critical_graph() {
        let mut graph = builtin_critical_graph().expect("critical graph");
        for text in default_optional_manifests() {
            let definition = parse_manifest(text).expect("optional manifest");
            graph.register(definition).expect("register optional");
        }
        assert_eq!(graph.len(), CRITICAL_SERVICE_IDS.len() + 6);
        let plan = graph.startup_plan().expect("plan");
        assert!(plan.iter().any(|stage| stage.is_parallel()));
        assert!(
            plan.iter()
                .filter(|stage| !stage.is_parallel())
                .all(|stage| stage.len() == 1)
        );
        for stage in plan.iter() {
            let first = stage.iter().next().expect("non-empty stage");
            let first_layer = def_layer(&graph, &first);
            for id in stage.iter().skip(1) {
                assert_eq!(first_layer, def_layer(&graph, &id));
            }
        }
    }

    fn def_layer(graph: &ServiceGraph, id: &ServiceId) -> u8 {
        let plan = graph.startup_plan().expect("plan");
        let mut layer = 0u8;
        for stage in plan.iter() {
            if stage.iter().any(|item| item == *id) {
                return layer;
            }
            if stage.is_parallel() {
                layer = layer.saturating_add(1);
            }
        }
        u8::MAX
    }

    #[test]
    fn rejects_duplicate_missing_and_cycles() {
        let mut graph = ServiceGraph::new();
        let first = definition(
            "org.nova.one",
            Version::new(1, 0, 0),
            ServiceClass::BuiltinCritical,
            ServiceOrigin::Builtin,
        )
        .unwrap();
        graph.register(first).unwrap();
        assert_eq!(graph.register(first), Err(ServiceError::DuplicateService));

        let mut missing = graph;
        let mut broken = definition(
            "org.nova.two",
            Version::new(1, 0, 0),
            ServiceClass::OptionalSystem,
            ServiceOrigin::SignedOfficial,
        )
        .unwrap();
        broken
            .requires
            .push(ServiceId::parse("org.nova.none").unwrap())
            .unwrap();
        missing.register(broken).unwrap();
        assert_eq!(missing.validate(), Err(ServiceError::MissingDependency));

        let cyclic = graph_with(&[
            (
                "org.nova.a",
                ServiceClass::BuiltinCritical,
                &["org.nova.b"],
                &[],
            ),
            (
                "org.nova.b",
                ServiceClass::BuiltinCritical,
                &["org.nova.a"],
                &[],
            ),
        ])
        .unwrap();
        assert_eq!(cyclic.validate(), Err(ServiceError::DependencyCycle));
        assert_eq!(cyclic.startup_plan(), Err(ServiceError::DependencyCycle));
    }

    #[test]
    fn self_dependency_is_a_cycle() {
        let mut graph = ServiceGraph::new();
        let mut item = definition(
            "org.nova.self",
            Version::new(1, 0, 0),
            ServiceClass::OptionalSystem,
            ServiceOrigin::SignedOfficial,
        )
        .unwrap();
        item.triggers = trigger::BOOT;
        item.requires.push(item.id).unwrap();
        graph.register(item).unwrap();
        assert_eq!(graph.validate(), Err(ServiceError::DependencyCycle));
    }

    #[test]
    fn optional_services_share_parallel_stages_and_order_is_deterministic() {
        let graph = graph_with(&[
            ("org.nova.core", ServiceClass::BuiltinCritical, &[], &[]),
            (
                "org.nova.b-opt",
                ServiceClass::OptionalSystem,
                &["org.nova.core"],
                &[],
            ),
            (
                "org.nova.a-opt",
                ServiceClass::OptionalSystem,
                &["org.nova.core"],
                &[],
            ),
            (
                "org.nova.downstream",
                ServiceClass::OptionalSystem,
                &["org.nova.a-opt"],
                &[],
            ),
        ])
        .unwrap();
        let plan = graph.startup_plan().unwrap();
        let stages: std::vec::Vec<_> = plan.iter().collect();
        assert_eq!(stages.len(), 3);
        assert!(!stages[0].is_parallel());
        assert_eq!(stages[0].iter().next().unwrap().as_str(), "org.nova.core");
        assert!(stages[1].is_parallel());
        let ids: std::vec::Vec<_> = stages[1].iter().collect();
        assert_eq!(
            ids,
            std::vec![
                ServiceId::parse("org.nova.a-opt").unwrap(),
                ServiceId::parse("org.nova.b-opt").unwrap()
            ]
        );
        assert!(stages[2].is_parallel());
        assert_eq!(
            stages[2].iter().next().unwrap().as_str(),
            "org.nova.downstream"
        );
    }

    #[test]
    fn stop_order_is_reverse_dependency_order() {
        let graph = graph_with(&[
            ("org.nova.base", ServiceClass::BuiltinCritical, &[], &[]),
            (
                "org.nova.mid",
                ServiceClass::BuiltinCritical,
                &["org.nova.base"],
                &[],
            ),
            (
                "org.nova.top",
                ServiceClass::BuiltinCritical,
                &["org.nova.mid"],
                &[],
            ),
        ])
        .unwrap();
        let mut out = [None; MAX_SERVICES];
        let count = graph.stop_order(&mut out).unwrap();
        let ids: std::vec::Vec<_> = out[..count].iter().map(|item| item.unwrap()).collect();
        assert_eq!(
            ids,
            std::vec![
                ServiceId::parse("org.nova.top").unwrap(),
                ServiceId::parse("org.nova.mid").unwrap(),
                ServiceId::parse("org.nova.base").unwrap()
            ]
        );
    }

    #[test]
    fn runtime_service_graph_matches_boot_policy_order() {
        let graph = runtime_service_graph().expect("runtime graph");
        assert_eq!(
            graph.len(),
            RUNTIME_BOOT_ORDER.len() + RUNTIME_ON_DEMAND_SERVICES.len()
        );
        graph.validate().expect("valid runtime graph");
        let plan = graph.startup_plan().expect("runtime plan");
        let mut planned = std::vec::Vec::new();
        for stage in plan.iter() {
            for id in stage.iter() {
                planned.push(id);
            }
        }
        assert!(!planned.is_empty());
        for id in RUNTIME_BOOT_ORDER {
            let service = ServiceId::parse(id).unwrap();
            assert_eq!(planned.iter().filter(|item| **item == service).count(), 1);
        }
        let display = ServiceId::parse("org.nova.display").unwrap();
        assert!(!planned.contains(&display));
        let display_def = graph.get(&display).expect("display definition");
        assert!(!display_def.is_boot_service());
        for (dependent, dependency) in RUNTIME_DEPENDENCIES {
            let dependent_pos = RUNTIME_BOOT_ORDER
                .iter()
                .position(|id| *id == dependent)
                .unwrap();
            let dependency_pos = RUNTIME_BOOT_ORDER
                .iter()
                .position(|id| *id == dependency)
                .unwrap();
            assert!(dependency_pos < dependent_pos);
        }
        let pos = |id: &str| planned.iter().position(|item| item.as_str() == id).unwrap();
        assert!(pos("org.nova.device-manager") < pos("org.nova.audio"));
        assert!(pos("org.nova.device-manager") < pos("org.nova.network"));
    }

    #[test]
    fn registration_and_trigger_validation() {
        let mut graph = ServiceGraph::new();
        let mut session = definition(
            "org.nova.app",
            Version::new(1, 0, 0),
            ServiceClass::UserSession,
            ServiceOrigin::SignedOfficial,
        )
        .unwrap();
        session.instance = InstanceMode::PerUserSession;
        session.triggers = trigger::USER_SESSION;
        graph.register(session).unwrap();

        let mut bad = ServiceDefinition::new(
            ServiceId::parse("org.nova.bad").unwrap(),
            Version::new(1, 0, 0),
            ServiceClass::UserSession,
            ServiceOrigin::SignedOfficial,
        );
        bad.triggers = trigger::BOOT;
        assert_eq!(graph.register(bad), Err(ServiceError::InvalidTrigger));
    }
}
