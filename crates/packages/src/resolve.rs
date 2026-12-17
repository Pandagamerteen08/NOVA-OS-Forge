//! Deterministic bounded dependency resolution.

use crate::db::{PackageDatabase, PackageKey};
use crate::error::PackageError;
use crate::types::{
    MAX_CATALOG, MAX_CONSTRAINTS_PER_ID, MAX_PLAN, PackageId, PackageManifest, PackageScope,
    Version, VersionConstraint,
};

const MAX_REQUIREMENTS: usize = MAX_PLAN * MAX_CONSTRAINTS_PER_ID;
const MAX_ITERATIONS: usize = 24;

/// Bounded catalog of verified package manifests.
#[derive(Clone, Debug)]
pub struct Catalog {
    entries: [Option<PackageManifest>; MAX_CATALOG],
    len: usize,
}

impl Default for Catalog {
    fn default() -> Self {
        Self::new()
    }
}

impl Catalog {
    /// Creates an empty catalog.
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_CATALOG],
            len: 0,
        }
    }

    /// Number of catalog entries.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// True when the catalog is empty.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterates over catalog manifests.
    pub fn iter(&self) -> impl Iterator<Item = &PackageManifest> {
        self.entries[..self.len].iter().flatten()
    }

    /// Adds a verified manifest. Duplicate identity and version are rejected.
    pub fn add(&mut self, manifest: PackageManifest) -> Result<(), PackageError> {
        manifest.validate()?;
        if self.len >= MAX_CATALOG {
            return Err(PackageError::Capacity);
        }
        let key = PackageKey::from_manifest(&manifest);
        for existing in self.iter() {
            if PackageKey::from_manifest(existing) == key && existing.version == manifest.version {
                return Err(PackageError::InvalidField);
            }
        }
        self.entries[self.len] = Some(manifest);
        self.len += 1;
        Ok(())
    }
}

/// Action required for one resolved package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolvedAction {
    /// Fresh installation.
    Install,
    /// Replacement of an installed version.
    Update {
        /// Previously installed version.
        from: Version,
    },
    /// Installed version is already selected.
    Keep,
}

/// One resolved package step in dependency order (dependencies first).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResolvedStep {
    /// Package manifest selected for the plan.
    pub manifest: PackageManifest,
    /// Action required to reach this selection.
    pub action: ResolvedAction,
    /// The package declares permissions that require explicit consent.
    pub requires_permission_consent: bool,
    /// The package newly requests autostart consent.
    pub requires_autostart_consent: bool,
}

/// Bounded dependency-ordered resolution plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolutionPlan {
    steps: [Option<ResolvedStep>; MAX_PLAN],
    len: usize,
}

impl ResolutionPlan {
    /// Number of steps.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// True when there are no steps.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns one step by dependency order index.
    pub fn get(&self, index: usize) -> Option<&ResolvedStep> {
        if index >= self.len {
            return None;
        }
        self.steps[index].as_ref()
    }

    /// Iterates over steps in dependency order.
    pub fn iter(&self) -> impl Iterator<Item = &ResolvedStep> {
        self.steps[..self.len].iter().flatten()
    }
}

#[derive(Clone, Copy)]
struct Requirement {
    id: PackageId,
    key: PackageKey,
    constraint: VersionConstraint,
}

#[derive(Clone, Copy)]
struct Selection {
    key: PackageKey,
    manifest: PackageManifest,
    action: ResolvedAction,
}

fn satisfies_all(version: Version, constraints: &[VersionConstraint]) -> bool {
    constraints
        .iter()
        .all(|constraint| constraint.matches(version))
}

fn compatible_exact(manifest: &PackageManifest, key: PackageKey) -> bool {
    PackageKey::from_manifest(manifest) == key
}

fn find_catalog_candidate(
    catalog: &Catalog,
    key: PackageKey,
    constraints: &[VersionConstraint],
) -> Result<Option<PackageManifest>, PackageError> {
    let mut best: Option<PackageManifest> = None;
    let mut any = false;
    for manifest in catalog.entries.iter().flatten() {
        if !compatible_exact(manifest, key) {
            continue;
        }
        any = true;
        if !satisfies_all(manifest.version, constraints) {
            continue;
        }
        if best.is_none_or(|current| manifest.version > current.version) {
            best = Some(*manifest);
        }
    }
    if best.is_none() && any {
        // Candidates exist for this identity, but none satisfy the collected
        // constraints. Let the caller distinguish an installed downgrade.
        return Ok(None);
    }
    Ok(best)
}

fn has_any_identity(catalog: &Catalog, db: &PackageDatabase, key: PackageKey) -> bool {
    db.find(key).is_some()
        || catalog
            .entries
            .iter()
            .flatten()
            .any(|manifest| compatible_exact(manifest, key))
}

fn has_viable_candidate(
    catalog: &Catalog,
    db: &PackageDatabase,
    key: PackageKey,
    constraint: VersionConstraint,
) -> bool {
    if db
        .find(key)
        .is_some_and(|package| constraint.matches(package.manifest.version))
    {
        return true;
    }
    catalog
        .entries
        .iter()
        .flatten()
        .any(|manifest| compatible_exact(manifest, key) && constraint.matches(manifest.version))
}

fn select_for_key(
    catalog: &Catalog,
    db: &PackageDatabase,
    key: PackageKey,
    constraints: &[VersionConstraint],
) -> Result<(PackageManifest, ResolvedAction), PackageError> {
    let installed = db.find(key);
    if let Some(package) = installed
        && satisfies_all(package.manifest.version, constraints)
    {
        return Ok((package.manifest, ResolvedAction::Keep));
    }
    let candidate = find_catalog_candidate(catalog, key, constraints)?;
    let Some(candidate) = candidate else {
        if installed.is_some() || has_any_identity(catalog, db, key) {
            return Err(PackageError::VersionConflict);
        }
        return Err(PackageError::MissingDependency);
    };
    if let Some(package) = installed {
        if candidate.version < package.manifest.version {
            return Err(PackageError::DowngradeNotAllowed);
        }
        if candidate.version == package.manifest.version {
            return Err(PackageError::VersionConflict);
        }
        return Ok((
            candidate,
            ResolvedAction::Update {
                from: package.manifest.version,
            },
        ));
    }
    Ok((candidate, ResolvedAction::Install))
}

fn collect_keys(
    requirements: &[Option<Requirement>; MAX_REQUIREMENTS],
) -> Result<([Option<PackageKey>; MAX_PLAN], usize), PackageError> {
    let mut keys = [None; MAX_PLAN];
    let mut len = 0usize;
    for requirement in requirements.iter().flatten() {
        if !keys[..len]
            .iter()
            .flatten()
            .any(|key| *key == requirement.key)
        {
            if len >= MAX_PLAN {
                return Err(PackageError::ResolutionLimit);
            }
            keys[len] = Some(requirement.key);
            len += 1;
        }
    }
    Ok((keys, len))
}

fn collect_constraints(
    requirements: &[Option<Requirement>; MAX_REQUIREMENTS],
    key: PackageKey,
) -> Result<([VersionConstraint; MAX_CONSTRAINTS_PER_ID], usize), PackageError> {
    let mut constraints = [VersionConstraint::Any; MAX_CONSTRAINTS_PER_ID];
    let mut len = 0usize;
    for requirement in requirements.iter().flatten() {
        if requirement.key != key {
            continue;
        }
        if len >= MAX_CONSTRAINTS_PER_ID {
            return Err(PackageError::ResolutionLimit);
        }
        constraints[len] = requirement.constraint;
        len += 1;
    }
    Ok((constraints, len))
}

fn add_requirement(
    requirements: &mut [Option<Requirement>; MAX_REQUIREMENTS],
    count: &mut usize,
    requirement: Requirement,
) -> Result<bool, PackageError> {
    for existing in requirements.iter().flatten() {
        if existing.id == requirement.id
            && existing.key == requirement.key
            && existing.constraint == requirement.constraint
        {
            return Ok(false);
        }
    }
    let constraints_for_key = requirements
        .iter()
        .flatten()
        .filter(|existing| existing.key == requirement.key)
        .count();
    if constraints_for_key >= MAX_CONSTRAINTS_PER_ID {
        return Err(PackageError::ResolutionLimit);
    }
    if *count >= MAX_REQUIREMENTS {
        return Err(PackageError::ResolutionLimit);
    }
    let slot = requirements
        .iter_mut()
        .find(|slot| slot.is_none())
        .ok_or(PackageError::ResolutionLimit)?;
    *slot = Some(requirement);
    *count += 1;
    Ok(true)
}

fn dependency_key(
    catalog: &Catalog,
    db: &PackageDatabase,
    requirements: &[Option<Requirement>; MAX_REQUIREMENTS],
    parent: &PackageManifest,
    dependency_id: PackageId,
    constraint: VersionConstraint,
) -> PackageKey {
    let primary = match parent.scope {
        PackageScope::System => PackageKey::system(dependency_id),
        PackageScope::User => PackageKey::user(dependency_id, parent.owner),
    };
    // Reuse a key already chosen for this dependency when it is compatible
    // with the parent scope. This keeps one package identity per plan.
    for requirement in requirements.iter().flatten() {
        if requirement.id != dependency_id {
            continue;
        }
        let compatible = requirement.key == primary
            || (parent.scope == PackageScope::User && requirement.key.is_system());
        if compatible {
            return requirement.key;
        }
    }
    if parent.scope == PackageScope::User && !has_viable_candidate(catalog, db, primary, constraint)
    {
        let system = PackageKey::system(dependency_id);
        if has_viable_candidate(catalog, db, system, constraint) {
            return system;
        }
    }
    primary
}

fn selected_index(
    selections: &[Option<Selection>; MAX_PLAN],
    len: usize,
    id: PackageId,
) -> Option<usize> {
    selections[..len]
        .iter()
        .position(|slot| slot.is_some_and(|selection| selection.manifest.id == id))
}

fn check_conflicts(
    catalog: &Catalog,
    db: &PackageDatabase,
    requirements: &[Option<Requirement>; MAX_REQUIREMENTS],
    selections: &[Option<Selection>; MAX_PLAN],
    len: usize,
) -> Result<(), PackageError> {
    // Duplicate identifiers in different scopes are ambiguous for capability
    // and dependency lookup; reject them in one plan.
    for index in 0..len {
        let Some(first) = selections[index] else {
            continue;
        };
        for other in selections[index + 1..len].iter().flatten() {
            if other.manifest.id == first.manifest.id && other.key != first.key {
                return Err(PackageError::ScopeConflict);
            }
            if first
                .manifest
                .conflicts()
                .any(|id| *id == other.manifest.id)
                || other
                    .manifest
                    .conflicts()
                    .any(|id| *id == first.manifest.id)
            {
                return Err(PackageError::Conflict);
            }
        }
    }
    // Compare planned packages with installed packages that are not being
    // replaced by this plan.
    for selection in selections[..len].iter().flatten() {
        let replaces_self = db.find(selection.key).is_some()
            && db
                .find(selection.key)
                .is_some_and(|installed| installed.manifest.id == selection.manifest.id);
        for installed in db.iter() {
            let installed_key = PackageKey::from_manifest(&installed.manifest);
            if installed_key == selection.key && replaces_self {
                continue;
            }
            if installed_key == selection.key && installed.manifest.id == selection.manifest.id {
                continue;
            }
            if installed.manifest.id == selection.manifest.id {
                return Err(PackageError::Conflict);
            }
            if selection
                .manifest
                .conflicts()
                .any(|id| *id == installed.manifest.id)
                || installed
                    .manifest
                    .conflicts()
                    .any(|id| *id == selection.manifest.id)
            {
                return Err(PackageError::Conflict);
            }
        }
    }
    // Avoid unused-parameter warnings in no_std builds where catalog inlining
    // differs; catalog is intentionally part of this validation boundary.
    let _ = (catalog, requirements);
    Ok(())
}

fn dependency_indices(
    selections: &[Option<Selection>; MAX_PLAN],
    len: usize,
    index: usize,
) -> ([usize; MAX_PLAN], usize) {
    let mut out = [0usize; MAX_PLAN];
    let mut count = 0usize;
    let Some(selection) = selections[index] else {
        return (out, 0);
    };
    for dependency in selection.manifest.dependencies() {
        if let Some(target) = selected_index(selections, len, dependency.id)
            && target != index
            && !out[..count].contains(&target)
        {
            out[count] = target;
            count += 1;
        }
    }
    (out, count)
}

fn visit(
    selections: &[Option<Selection>; MAX_PLAN],
    len: usize,
    index: usize,
    state: &mut [u8; MAX_PLAN],
    order: &mut [usize; MAX_PLAN],
    order_len: &mut usize,
) -> Result<(), PackageError> {
    match state[index] {
        1 => return Err(PackageError::DependencyCycle),
        2 => return Ok(()),
        _ => {}
    }
    state[index] = 1;
    let (children, child_count) = dependency_indices(selections, len, index);
    for child in children[..child_count].iter().copied() {
        visit(selections, len, child, state, order, order_len)?;
    }
    state[index] = 2;
    if *order_len >= MAX_PLAN {
        return Err(PackageError::ResolutionLimit);
    }
    order[*order_len] = index;
    *order_len += 1;
    Ok(())
}

/// Resolves the requested package and its dependencies against a catalog and
/// the installed database.
///
/// The returned plan is ordered with dependencies before dependents. The
/// resolver is deterministic, bounded, rejects cycles, conflicts and silent
/// downgrades, and never writes state.
pub fn resolve(
    catalog: &Catalog,
    db: &PackageDatabase,
    root: PackageKey,
    constraint: VersionConstraint,
) -> Result<ResolutionPlan, PackageError> {
    if !root.is_system() && root.owner.is_empty() {
        return Err(PackageError::InvalidUser);
    }
    let mut requirements: [Option<Requirement>; MAX_REQUIREMENTS] = [None; MAX_REQUIREMENTS];
    let mut requirement_count = 0usize;
    add_requirement(
        &mut requirements,
        &mut requirement_count,
        Requirement {
            id: root.id,
            key: root,
            constraint,
        },
    )?;

    let mut selections: [Option<Selection>; MAX_PLAN] = [None; MAX_PLAN];
    let mut selection_len = 0usize;
    let mut loop_index = 0usize;
    loop {
        if loop_index >= MAX_ITERATIONS {
            return Err(PackageError::ResolutionLimit);
        }
        if loop_index > 0 {
            selections = [None; MAX_PLAN];
            selection_len = 0;
        }
        loop_index += 1;
        let (keys, key_len) = collect_keys(&requirements)?;
        for key in keys[..key_len].iter().flatten().copied() {
            let (constraints, count) = collect_constraints(&requirements, key)?;
            let (manifest, action) = select_for_key(catalog, db, key, &constraints[..count])?;
            selections[selection_len] = Some(Selection {
                key,
                manifest,
                action,
            });
            selection_len += 1;
        }

        // Expand dependencies into new requirements. The loop repeats when at
        // least one new requirement appears.
        let mut added = false;
        let mut index = 0usize;
        while index < selection_len {
            let manifest = match selections[index] {
                Some(selection) => selection.manifest,
                None => {
                    index += 1;
                    continue;
                }
            };
            for dependency in manifest.dependencies() {
                let key = dependency_key(
                    catalog,
                    db,
                    &requirements,
                    &manifest,
                    dependency.id,
                    dependency.constraint,
                );
                let is_new = add_requirement(
                    &mut requirements,
                    &mut requirement_count,
                    Requirement {
                        id: dependency.id,
                        key,
                        constraint: dependency.constraint,
                    },
                )?;
                added |= is_new;
            }
            index += 1;
        }
        if !added {
            break;
        }
    }

    check_conflicts(catalog, db, &requirements, &selections, selection_len)?;

    let mut state = [0u8; MAX_PLAN];
    let mut order = [0usize; MAX_PLAN];
    let mut order_len = 0usize;
    for index in 0..selection_len {
        visit(
            &selections,
            selection_len,
            index,
            &mut state,
            &mut order,
            &mut order_len,
        )?;
    }

    let mut steps: [Option<ResolvedStep>; MAX_PLAN] = [None; MAX_PLAN];
    for (position, selection_index) in order[..order_len].iter().copied().enumerate() {
        let selection = selections[selection_index].ok_or(PackageError::State)?;
        let installed = db.find(selection.key);
        let action = selection.action;
        let (permission_consent, autostart_consent) = match action {
            ResolvedAction::Keep => (false, false),
            ResolvedAction::Install => (
                !selection.manifest.permissions.is_empty(),
                selection.manifest.requests_autostart(),
            ),
            ResolvedAction::Update { .. } => {
                let old = installed.ok_or(PackageError::State)?;
                let increased = !selection
                    .manifest
                    .permissions
                    .difference(old.manifest.permissions)
                    .is_empty();
                let autostart = selection.manifest.requests_autostart()
                    && !(old.manifest.requests_autostart() && old.autostart_consent);
                (increased, autostart)
            }
        };
        steps[position] = Some(ResolvedStep {
            manifest: selection.manifest,
            action,
            requires_permission_consent: permission_consent,
            requires_autostart_consent: autostart_consent,
        });
    }
    Ok(ResolutionPlan {
        steps,
        len: order_len,
    })
}
