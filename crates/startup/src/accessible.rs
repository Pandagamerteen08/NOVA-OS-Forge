//! Accessible semantic-tree construction for the startup experience.

use nova_ui::{
    ACTION_ACTIVATE, ACTION_FOCUS, Rect, Role, SemanticTree, StringKey, UiError, lookup_text,
    row_layout,
};

use crate::engine::{
    HardwareEntry, HardwareKind, ServiceClass, ServiceEntry, StartupEngine, StartupPhase,
};
use crate::failure::{FailureScreen, action_label_key};
use crate::timing::StartupTiming;

const SCREEN_WIDTH: u32 = 1024;
const SCREEN_HEIGHT: u32 = 768;
const BUTTON_WIDTH: u32 = 140;
const BUTTON_HEIGHT: u32 = 32;
const BUTTON_GAP: u32 = 12;

fn service_class_label(class: ServiceClass) -> &'static str {
    match class {
        ServiceClass::Critical => "Required service",
        ServiceClass::Optional => "Optional service",
    }
}

fn hardware_kind_label(kind: HardwareKind) -> &'static str {
    match kind {
        HardwareKind::Display => "Display",
        HardwareKind::Storage => "Storage",
        HardwareKind::Input => "Input",
        HardwareKind::Network => "Network",
        HardwareKind::Audio => "Audio",
    }
}

fn phase_label(phase: StartupPhase) -> &'static str {
    match phase {
        StartupPhase::Services => "Starting",
        StartupPhase::Ready => "Ready",
        StartupPhase::Degraded => "Degraded",
        StartupPhase::Failed => "Failed",
    }
}

fn add_service_nodes(
    tree: &mut SemanticTree,
    root: u16,
    services: &[ServiceEntry],
    start_y: i32,
) -> Result<(), UiError> {
    for (index, service) in services.iter().enumerate() {
        let y = start_y.saturating_add((index as i32).saturating_mul(22));
        let node = tree.add_node(
            Some(root),
            Role::Status,
            service.name,
            service_class_label(service.class),
            Rect::new(32, y, 520, 20),
            0,
        )?;
        tree.set_value(node, Some(service.state.label()))?;
    }
    Ok(())
}

fn add_hardware_nodes(
    tree: &mut SemanticTree,
    root: u16,
    hardware: &[HardwareEntry],
    start_y: i32,
) -> Result<(), UiError> {
    for (index, entry) in hardware.iter().enumerate() {
        let y = start_y.saturating_add((index as i32).saturating_mul(22));
        let node = tree.add_node(
            Some(root),
            Role::Status,
            hardware_kind_label(entry.kind),
            entry.detail,
            Rect::new(32, y, 520, 20),
            0,
        )?;
        tree.set_value(node, Some(entry.state.label()))?;
    }
    Ok(())
}

fn add_failure_nodes(
    tree: &mut SemanticTree,
    root: u16,
    screen: &FailureScreen,
) -> Result<Option<u16>, UiError> {
    let container_role = if screen.warning_only {
        Role::Panel
    } else {
        Role::Dialog
    };
    let container = tree.add_node(
        Some(root),
        container_role,
        lookup_text(screen.message_key(), 1)?,
        screen.failed_component,
        Rect::new(100, 200, 824, 240),
        0,
    )?;
    tree.set_value(container, Some(screen.cause))?;
    let actions = screen.allowed_actions();
    let mut widths = [0u32; 8];
    let mut labels = [StringKey::Ok; 8];
    let count = actions.len().min(widths.len());
    for (index, action) in actions.iter().take(count).enumerate() {
        widths[index] = BUTTON_WIDTH;
        labels[index] = action_label_key(*action);
    }
    let mut rects = [Rect::empty(); 8];
    let laid_out = row_layout(
        Rect::new(124, 360, 776, BUTTON_HEIGHT),
        BUTTON_GAP,
        &widths[..count],
        &mut rects,
    );
    let mut first_button = None;
    for index in 0..laid_out {
        let name = lookup_text(labels[index], 1)?;
        let button = tree.add_node(
            Some(container),
            Role::Button,
            name,
            "",
            rects[index],
            ACTION_FOCUS | ACTION_ACTIVATE,
        )?;
        if first_button.is_none() {
            first_button = Some(button);
        }
    }
    if !screen.warning_only {
        let _ = tree.open_dialog(container)?;
    } else if let Some(button) = first_button {
        tree.set_focus(button)?;
    }
    Ok(Some(container))
}

/// Builds an accessible startup snapshot. Service and hardware status come
/// only from the real engine state; no synthetic progress text is added.
pub fn build_startup_tree(
    engine: &StartupEngine,
    timing: &StartupTiming,
    now_ms: u64,
) -> Result<SemanticTree, UiError> {
    let mut tree = SemanticTree::new();
    let root = tree.add_node(
        None,
        Role::Window,
        lookup_text(StringKey::StartupProgress, 1)?,
        engine.mode().label(),
        Rect::new(0, 0, SCREEN_WIDTH, SCREEN_HEIGHT),
        0,
    )?;
    let _heading = tree.add_node(
        Some(root),
        Role::Heading,
        "NOVA OS",
        engine.mode().label(),
        Rect::new(32, 24, 520, 36),
        0,
    )?;
    let progress = tree.add_node(
        Some(root),
        Role::Progress,
        lookup_text(StringKey::StartupProgress, 1)?,
        "Service startup",
        Rect::new(32, 70, 520, 24),
        0,
    )?;
    tree.set_value(progress, Some(phase_label(engine.phase())))?;
    add_service_nodes(&mut tree, root, engine.services(), 108)?;
    let hardware_start = 108i32
        .saturating_add((engine.services().len() as i32).saturating_mul(22))
        .saturating_add(20);
    add_hardware_nodes(&mut tree, root, engine.hardware(), hardware_start)?;
    if timing.should_show_slow_warning(now_ms) {
        let warning = tree.add_node(
            Some(root),
            Role::Status,
            lookup_text(StringKey::StartupSlow, 1)?,
            "Startup warning",
            Rect::new(32, 560, 900, 24),
            0,
        )?;
        tree.set_value(warning, Some("Still starting"))?;
    }
    if let Some(failed) = engine.critical_failure() {
        let screen = FailureScreen::for_service(
            failed.name,
            "Required service failed to start.",
            ServiceClass::Critical,
        );
        let _ = add_failure_nodes(&mut tree, root, &screen)?;
    } else if let Some(failed) = engine.optional_failure() {
        let screen = FailureScreen::for_service(
            failed.name,
            "Optional service failed to start.",
            ServiceClass::Optional,
        );
        let _ = add_failure_nodes(&mut tree, root, &screen)?;
    }
    Ok(tree)
}

/// Builds a standalone accessible failure screen.
pub fn build_failure_tree(screen: &FailureScreen) -> Result<SemanticTree, UiError> {
    let mut tree = SemanticTree::new();
    let root = tree.add_node(
        None,
        Role::Window,
        lookup_text(StringKey::StartupFailed, 1)?,
        "",
        Rect::new(0, 0, SCREEN_WIDTH, SCREEN_HEIGHT),
        0,
    )?;
    let _ = add_failure_nodes(&mut tree, root, screen)?;
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{HardwareState, ServiceState};
    use crate::{BootAttemptPolicy, BootEntry, ChimePolicy, StartupMode};
    use std::string::String;

    fn export(tree: &SemanticTree) -> String {
        let mut buffer = [0u8; 8192];
        let written = tree.export_text(&mut buffer).unwrap();
        String::from(core::str::from_utf8(&buffer[..written]).unwrap())
    }

    fn engine_with_services(
        services: &[ServiceEntry],
        hardware: &[HardwareEntry],
    ) -> StartupEngine {
        StartupEngine::new(StartupMode::Normal, services, hardware).unwrap()
    }

    #[test]
    fn accessible_snapshot_reflects_real_service_and_hardware_state() {
        let services = [
            ServiceEntry::new(
                "org.nova.storage",
                ServiceClass::Critical,
                ServiceState::Ready,
            ),
            ServiceEntry::new(
                "org.nova.audio",
                ServiceClass::Optional,
                ServiceState::Starting,
            ),
        ];
        let hardware = [HardwareEntry::new(
            HardwareKind::Audio,
            HardwareState::Absent,
            "No HDA codec",
        )];
        let mut engine = engine_with_services(&services, &hardware);
        engine
            .set_service_state("org.nova.audio", ServiceState::Starting)
            .unwrap();
        let timing = StartupTiming::new(0);
        let tree = build_startup_tree(&engine, &timing, 500).unwrap();
        let text = export(&tree);
        assert!(text.contains("org.nova.storage"));
        assert!(text.contains("value=\"Ready\""));
        assert!(text.contains("org.nova.audio"));
        assert!(text.contains("value=\"Starting\""));
        assert!(text.contains("name=\"Audio\""));
        assert!(text.contains("value=\"Absent\""));
        assert!(text.contains("value=\"Starting\""));
        assert_eq!(tree.check_integrity(), Ok(()));
    }

    #[test]
    fn slow_startup_adds_warning_status_at_twenty_five_seconds() {
        let services = [ServiceEntry::new(
            "org.nova.storage",
            ServiceClass::Critical,
            ServiceState::Starting,
        )];
        let engine = engine_with_services(&services, &[]);
        let timing = StartupTiming::new(0);
        let before = export(&build_startup_tree(&engine, &timing, 24_999).unwrap());
        assert!(!before.contains("Still starting"));
        let after = export(&build_startup_tree(&engine, &timing, 25_000).unwrap());
        assert!(after.contains("name=\"Still starting"));
    }

    #[test]
    fn critical_failure_dialog_blocks_continue_and_traps_focus() {
        let services = [
            ServiceEntry::new(
                "org.nova.storage",
                ServiceClass::Critical,
                ServiceState::Failed,
            ),
            ServiceEntry::new(
                "org.nova.display",
                ServiceClass::Critical,
                ServiceState::Ready,
            ),
        ];
        let engine = engine_with_services(&services, &[]);
        let tree = build_startup_tree(&engine, &StartupTiming::new(0), 100).unwrap();
        let text = export(&tree);
        assert!(text.contains("dialog"));
        assert!(text.contains("modal"));
        assert!(text.contains("name=\"Retry\""));
        assert!(text.contains("name=\"Recovery\""));
        assert!(text.contains("name=\"Safe mode\""));
        assert!(text.contains("name=\"Diagnostics\""));
        assert!(text.contains("name=\"Retry\"") && text.contains("modal"));
        assert!(!text.contains("name=\"Continue\""));
        assert!(tree.dialog_root().is_some());
        assert!(tree.focused().is_some());
    }

    #[test]
    fn optional_failure_allows_continue_as_warning_only() {
        let services = [
            ServiceEntry::new(
                "org.nova.storage",
                ServiceClass::Critical,
                ServiceState::Ready,
            ),
            ServiceEntry::new(
                "org.nova.audio",
                ServiceClass::Optional,
                ServiceState::Failed,
            ),
        ];
        let engine = engine_with_services(&services, &[]);
        let tree = build_startup_tree(&engine, &StartupTiming::new(0), 100).unwrap();
        let text = export(&tree);
        assert!(!text.contains("modal"));
        assert!(text.contains("name=\"Continue\""));
        assert!(text.contains("name=\"Retry\""));
        assert!(tree.dialog_root().is_none());
        assert!(tree.focused().is_some());
    }

    #[test]
    fn standalone_failure_trees_follow_policy() {
        let critical = FailureScreen::for_service(
            "org.nova.storage",
            "verification failed",
            ServiceClass::Critical,
        );
        let tree = build_failure_tree(&critical).unwrap();
        let text = export(&tree);
        assert!(text.contains("modal"));
        assert!(text.contains("Retry"));
        assert!(!text.contains("name=\"Continue\""));
        assert!(tree.dialog_root().is_some());

        let optional =
            FailureScreen::for_service("org.nova.audio", "unavailable", ServiceClass::Optional);
        let tree = build_failure_tree(&optional).unwrap();
        let text = export(&tree);
        assert!(text.contains("name=\"Continue\""));
        assert_eq!(tree.dialog_root(), None);
    }

    #[test]
    fn chime_and_boot_policies_share_startup_contracts() {
        let default_chime = ChimePolicy::new().evaluate();
        assert!(!default_chime.play_audio);
        let mut attempts = BootAttemptPolicy::new();
        attempts.record_failed_boot();
        assert!(attempts.offers(BootEntry::SafeMode));
        attempts.record_failed_boot();
        assert_eq!(attempts.decision().default_entry, BootEntry::Recovery);
    }
}
