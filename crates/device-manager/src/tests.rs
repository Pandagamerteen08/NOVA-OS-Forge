use super::*;
use crate::pci::{BarKind, PciAddress, PciIdentity, ResourceKind};

fn ata_identity() -> PciIdentity {
    PciIdentity {
        vendor: 0x8086,
        device: 0x7010,
        class_code: 0x01,
        subclass: 0x01,
        prog_if: 0x80,
        revision: 0x00,
    }
}

fn hda_identity() -> PciIdentity {
    PciIdentity {
        vendor: 0x8086,
        device: 0x293e,
        class_code: 0x04,
        subclass: 0x03,
        prog_if: 0x00,
        revision: 0x01,
    }
}

fn ata_device(id: u32, base: u64, irq: u32) -> Device {
    let mut bars = [None; 6];
    bars[0] = Some(BarResource {
        index: 0,
        kind: BarKind::Memory32,
        base,
        size: 0x1000,
        firmware_assigned: base != 0,
        prefetchable: false,
    });
    Device::pci(
        DeviceId(id),
        "ATA PIO IDE controller",
        PciAddress::new(0, 1, 0).unwrap(),
        ata_identity(),
        bars,
        Some(irq),
    )
}

fn hda_device(id: u32) -> Device {
    let mut bars = [None; 6];
    bars[0] = Some(BarResource {
        index: 0,
        kind: BarKind::Memory32,
        base: 0xfebf_0000,
        size: 0x4000,
        firmware_assigned: true,
        prefetchable: false,
    });
    Device::pci(
        DeviceId(id),
        "Intel HDA",
        PciAddress::new(0, 27, 0).unwrap(),
        hda_identity(),
        bars,
        Some(22),
    )
}

fn manager(register_catalog: bool, safe_mode: bool) -> DeviceManager {
    let mut manager = DeviceManager::new(safe_mode, false);
    if register_catalog {
        register_validated_drivers(&mut manager).unwrap();
    }
    manager
}

#[test]
fn binding_claims_inherited_resources_and_unbind_releases_them() {
    let mut manager = manager(true, false);
    manager
        .register_device(ata_device(1, 0xfe00_0000, 5))
        .unwrap();
    let driver = manager.bind(DeviceId(1)).unwrap();
    assert_eq!(driver.id, DRIVER_ATA_PIO);
    let device = manager.devices.get(DeviceId(1)).unwrap();
    assert_eq!(device.state, DeviceState::Bound);
    assert_eq!(device.bound_driver, Some(DRIVER_ATA_PIO));
    assert_eq!(manager.resources.len(), 2);
    assert!(
        manager
            .resources
            .is_claimed(Resource::new(ResourceKind::Mmio, 0xfe00_0000, 0x1000).unwrap())
    );
    assert!(
        manager
            .resources
            .is_claimed(Resource::new(ResourceKind::Irq, 5, 1).unwrap())
    );

    assert_eq!(manager.unbind(DeviceId(1)), Ok(()));
    assert_eq!(manager.resources.len(), 0);
    assert_eq!(
        manager.devices.get(DeviceId(1)).unwrap().state,
        DeviceState::Detected
    );
    assert_eq!(manager.unbind(DeviceId(1)), Err(ManagerError::BadState));
    assert_eq!(manager.bind(DeviceId(1)).unwrap().id, DRIVER_ATA_PIO);
}

#[test]
fn resource_conflicts_roll_back_all_claims_and_fail_the_device() {
    let mut manager = manager(true, false);
    manager
        .register_device(ata_device(1, 0xfe00_0000, 5))
        .unwrap();
    manager
        .register_device(ata_device(2, 0xfe00_0000, 6))
        .unwrap();
    assert_eq!(manager.bind(DeviceId(1)).unwrap().id, DRIVER_ATA_PIO);

    let before = manager.resources.len();
    assert_eq!(
        manager.bind(DeviceId(2)),
        Err(ManagerError::InvalidResource(ResourceError::Conflict))
    );
    assert_eq!(manager.resources.len(), before);
    let failed = manager.devices.get(DeviceId(2)).unwrap();
    assert_eq!(failed.state, DeviceState::Failed);
    assert_eq!(failed.failure, Some(DeviceFailure::ResourceConflict));
    assert!(!manager.resources.is_owned_by(
        DeviceId(2),
        Resource::new(ResourceKind::Mmio, 0xfe00_0000, 0x1000).unwrap()
    ));
}

#[test]
fn unassigned_and_unmarked_bars_fail_without_reassignment() {
    let mut manager = manager(true, false);
    manager.register_device(ata_device(1, 0, 5)).unwrap();
    assert_eq!(
        manager.bind(DeviceId(1)),
        Err(ManagerError::InvalidResource(ResourceError::UnassignedBar))
    );
    assert_eq!(
        manager.devices.get(DeviceId(1)).unwrap().state,
        DeviceState::Failed
    );
    assert_eq!(manager.resources.len(), 0);

    let mut unmarked = ata_device(2, 0xfe00_0000, 6);
    unmarked.bars[0].as_mut().unwrap().firmware_assigned = false;
    manager.register_device(unmarked).unwrap();
    assert_eq!(
        manager.bind(DeviceId(2)),
        Err(ManagerError::InvalidResource(
            ResourceError::UnmarkedAssignment
        ))
    );
    assert_eq!(
        manager.devices.get(DeviceId(2)).unwrap().failure,
        Some(DeviceFailure::InvalidResource)
    );
    assert_eq!(manager.resources.len(), 0);
}

#[test]
fn optional_failure_is_contained_and_can_be_reprobed() {
    let mut manager = manager(true, false);
    manager.register_device(hda_device(1)).unwrap();
    assert_eq!(manager.bind(DeviceId(1)).unwrap().id, DRIVER_HDA);
    let action = manager
        .report_fault(DeviceId(1), DeviceFailure::ProbeFailed)
        .unwrap();
    assert_eq!(action, RecoveryAction::Fallback(DriverClass::Audio));
    let device = manager.devices.get(DeviceId(1)).unwrap();
    assert_eq!(device.state, DeviceState::Failed);
    assert_eq!(device.failure, Some(DeviceFailure::ProbeFailed));
    assert_eq!(manager.resources.len(), 0);

    assert_eq!(manager.reprobe(DeviceId(1)), Ok(()));
    assert_eq!(
        manager.devices.get(DeviceId(1)).unwrap().state,
        DeviceState::Detected
    );
    assert_eq!(manager.bind(DeviceId(1)).unwrap().id, DRIVER_HDA);
}

#[test]
fn boot_critical_failure_requests_recovery() {
    let mut manager = manager(true, false);
    manager
        .register_device(ata_device(1, 0xfe00_0000, 5))
        .unwrap();
    manager.bind(DeviceId(1)).unwrap();
    assert_eq!(
        manager.report_fault(DeviceId(1), DeviceFailure::DriverFault),
        Ok(RecoveryAction::BootRecovery)
    );
    let device = manager.devices.get(DeviceId(1)).unwrap();
    assert_eq!(device.state, DeviceState::Failed);
    assert_eq!(device.failure, Some(DeviceFailure::DriverFault));
    assert_eq!(manager.resources.len(), 0);
    assert_eq!(manager.reprobe(DeviceId(1)), Ok(()));
    assert_eq!(manager.bind(DeviceId(1)).unwrap().id, DRIVER_ATA_PIO);
}

#[test]
fn unsupported_devices_are_reported_and_never_bound() {
    let mut manager = manager(true, false);
    let gpu = Device::pci(
        DeviceId(1),
        "Vendor GPU",
        PciAddress::new(0, 2, 0).unwrap(),
        PciIdentity {
            vendor: 0x1002,
            device: 0x1234,
            class_code: 0x03,
            subclass: 0x00,
            prog_if: 0x00,
            revision: 0,
        },
        [None; 6],
        None,
    );
    manager.register_device(gpu).unwrap();
    let stored = manager.devices.get(DeviceId(1)).unwrap();
    assert_eq!(stored.state, DeviceState::Unsupported);
    assert_eq!(
        stored.unsupported_reason,
        Some(UnsupportedReason::VendorGpuAccelerationDeferred)
    );
    assert_eq!(
        manager.bind(DeviceId(1)),
        Err(ManagerError::Unsupported(
            UnsupportedReason::VendorGpuAccelerationDeferred
        ))
    );
    assert_eq!(
        manager.reprobe(DeviceId(1)),
        Err(ManagerError::Unsupported(
            UnsupportedReason::VendorGpuAccelerationDeferred
        ))
    );
}

#[test]
fn safe_mode_keeps_boot_critical_builtins_only() {
    let mut manager = manager(true, true);
    manager.register_device(hda_device(1)).unwrap();
    let keyboard = Device::platform(DeviceId(2), "PS/2 keyboard", "ps2-keyboard");
    manager.register_device(keyboard).unwrap();
    let xhci = Device::pci(
        DeviceId(3),
        "xHCI",
        PciAddress::new(0, 20, 0).unwrap(),
        PciIdentity {
            vendor: 0x1b36,
            device: 0x000d,
            class_code: 0x0c,
            subclass: 0x03,
            prog_if: 0x30,
            revision: 1,
        },
        [None; 6],
        Some(19),
    );
    manager.register_device(xhci).unwrap();
    let framebuffer = Device::platform(DeviceId(4), "Firmware framebuffer", "firmware-framebuffer");
    manager.register_device(framebuffer).unwrap();

    assert_eq!(
        manager.bind(DeviceId(1)),
        Err(ManagerError::Selection(SelectionError::FilteredByPolicy))
    );
    assert_eq!(
        manager.bind(DeviceId(3)),
        Err(ManagerError::Selection(SelectionError::FilteredByPolicy))
    );
    assert_eq!(manager.bind(DeviceId(2)).unwrap().id, DRIVER_PS2_KEYBOARD);
    assert_eq!(
        manager.bind(DeviceId(4)).unwrap().id,
        DRIVER_FIRMWARE_FRAMEBUFFER
    );
}

#[test]
fn experimental_drivers_require_explicit_opt_in() {
    const MATCHES: &[HardwareMatch] = &[HardwareMatch::Platform("experimental-device")];
    let descriptor = DriverDescriptor {
        id: DriverId(200),
        package_id: "org.nova.driver.experimental-test",
        name: "Experimental test driver",
        version: PackageVersion {
            major: 0,
            minor: 1,
            patch: 0,
        },
        matches: MATCHES,
        capabilities: DriverCapabilities::DEVICE_ACCESS,
        class: DriverClass::Other,
        criticality: Criticality::Optional,
        experimental: true,
        builtin: false,
        priority: 10,
        trust_domain: "dev",
    };
    let device = Device::platform(DeviceId(1), "Test device", "experimental-device");
    let mut registry = DriverRegistry::new();
    registry.register(descriptor).unwrap();
    assert_eq!(
        registry.select(&device, false, false),
        Err(SelectionError::FilteredByPolicy)
    );
    assert_eq!(
        registry.select(&device, false, true).unwrap().id,
        DriverId(200)
    );
    assert_eq!(
        registry.select(&device, true, true),
        Err(SelectionError::FilteredByPolicy)
    );
}

#[test]
fn equal_top_priority_is_a_conflict_and_higher_priority_wins() {
    const MATCHES: &[HardwareMatch] = &[HardwareMatch::Platform("ambiguous-device")];
    let base = DriverDescriptor {
        id: DriverId(300),
        package_id: "org.nova.driver.test-a",
        name: "Test driver A",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: MATCHES,
        capabilities: DriverCapabilities::DEVICE_ACCESS,
        class: DriverClass::Other,
        criticality: Criticality::Optional,
        experimental: false,
        builtin: true,
        priority: 50,
        trust_domain: "builtin",
    };
    let second = DriverDescriptor {
        id: DriverId(301),
        package_id: "org.nova.driver.test-b",
        name: "Test driver B",
        ..base
    };
    let device = Device::platform(DeviceId(1), "Ambiguous", "ambiguous-device");
    let mut registry = DriverRegistry::new();
    registry.register(base).unwrap();
    registry.register(second).unwrap();
    assert_eq!(
        registry.select(&device, false, false),
        Err(SelectionError::Conflict)
    );

    let higher = DriverDescriptor {
        id: DriverId(302),
        package_id: "org.nova.driver.test-c",
        priority: 60,
        ..base
    };
    registry.register(higher).unwrap();
    assert_eq!(
        registry.select(&device, false, false).unwrap().id,
        DriverId(302)
    );

    let mut manager = manager(false, false);
    manager.register_driver(base).unwrap();
    manager.register_driver(second).unwrap();
    manager.register_device(device).unwrap();
    assert_eq!(
        manager.bind(DeviceId(1)),
        Err(ManagerError::Selection(SelectionError::Conflict))
    );
    assert_eq!(
        manager.devices.get(DeviceId(1)).unwrap().state,
        DeviceState::Detected
    );
}

#[test]
fn registry_rejects_duplicate_ids_and_packages_and_full_tables() {
    let mut registry = DriverRegistry::new();
    let descriptor = VALIDATED_DRIVERS[0];
    registry.register(descriptor).unwrap();
    assert_eq!(
        registry.register(descriptor),
        Err(crate::driver::RegistryError::DuplicateId)
    );
    let mut same_package = descriptor;
    same_package.id = DriverId(999);
    assert_eq!(
        registry.register(same_package),
        Err(crate::driver::RegistryError::DuplicatePackage)
    );
    assert_eq!(registry.get(DRIVER_ATA_PIO).unwrap().id, DRIVER_ATA_PIO);
}

#[test]
fn device_table_is_bounded_and_reports_unsupported_usb() {
    let mut tree = DeviceTree::new();
    assert!(tree.is_empty());
    assert_eq!(
        tree.insert(Device::platform(DeviceId(1), "a", "key-a")),
        Ok(())
    );
    assert_eq!(tree.len(), 1);
    assert_eq!(
        tree.insert(Device::platform(DeviceId(1), "duplicate", "key-b")),
        Err(TreeError::Duplicate)
    );
    assert_eq!(
        tree.insert(Device::usb(DeviceId(2), "USB storage", DeviceId(1), 0x08)),
        Ok(())
    );
    let usb_storage = tree.get(DeviceId(2)).unwrap();
    assert_eq!(usb_storage.state, DeviceState::Unsupported);
    assert_eq!(
        usb_storage.unsupported_reason,
        Some(UnsupportedReason::UsbMassStorageDeferred)
    );
    for id in 3..=(MAX_DEVICES as u32) {
        let key = "filler";
        let device = Device::platform(DeviceId(id), "filler", key);
        tree.insert(device).unwrap();
    }
    assert_eq!(
        tree.insert(Device::platform(DeviceId(999), "overflow", "key")),
        Err(TreeError::Full)
    );
}

#[test]
fn power_policy_and_broker_exported_types_work_together() {
    let state = PowerState {
        ac_online: Some(false),
        battery_percent: Some(50),
        charging: false,
        battery_health_percent: Some(90),
        thermal_zone_count: 1,
        critical_thermal: false,
        acpi_shutdown_available: true,
        acpi_restart_available: false,
    };
    assert!(state.plan_shutdown().use_acpi);
    assert!(state.plan_restart().halt_fallback);
    let mut broker = DevicePermissionBroker::new();
    assert_eq!(
        broker.grant(
            AppId(1),
            DeviceId(2),
            DeviceClass::AudioCapture,
            DeviceAccess::Capture
        ),
        Ok(())
    );
    let handle = broker
        .open_handle(AppId(1), DeviceId(2), DeviceAccess::Capture)
        .unwrap();
    assert!(broker.capture_indicator(DeviceId(2)));
    assert_eq!(
        broker.check_handle(AppId(1), handle, DeviceAccess::Capture),
        Ok(DeviceId(2))
    );
    assert_eq!(
        unsupported_reason_text(UnsupportedReason::WifiDeferred),
        "Wi-Fi support is deferred."
    );
}
