//! Per-application device permission broker.

use crate::DeviceId;

/// Maximum active permission grants.
pub const MAX_GRANTS: usize = 64;
/// Maximum open opaque device handles.
pub const MAX_HANDLES: usize = 32;

/// Stable application identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct AppId(pub u32);

/// Device category visible to the permission broker.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceClass {
    /// Block or removable storage device.
    Storage,
    /// Keyboard, pointer or other input device.
    Input,
    /// Display output.
    Display,
    /// Audio playback endpoint.
    AudioPlayback,
    /// Audio capture endpoint. Capture opens require an indicator.
    AudioCapture,
    /// Camera device. Capture opens require an indicator.
    Camera,
    /// Network adapter.
    Network,
    /// Generic USB device.
    Usb,
    /// Other device category.
    Other,
}

impl DeviceClass {
    /// Returns true when access activates a capture indicator.
    pub const fn is_capture(self) -> bool {
        matches!(self, Self::AudioCapture | Self::Camera)
    }
}

/// Specific operation requested on a device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceAccess {
    /// Read-only data access.
    Read,
    /// Data write access.
    Write,
    /// Device configuration.
    Configure,
    /// Capture audio or video.
    Capture,
}

impl DeviceAccess {
    /// Returns true when `granted` includes the requested access.
    pub const fn covered_by(self, granted: Self) -> bool {
        match self {
            Self::Read => matches!(granted, Self::Read | Self::Write | Self::Configure),
            Self::Write => matches!(granted, Self::Write | Self::Configure),
            Self::Configure => matches!(granted, Self::Configure),
            Self::Capture => matches!(granted, Self::Capture),
        }
    }
}

/// Opaque broker handle. It is never a raw device resource handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct DeviceHandle(u32);

impl DeviceHandle {
    /// Raw opaque handle value for IPC serialization; it cannot address
    /// hardware directly.
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Errors from permission requests and handle operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BrokerError {
    /// Permission was previously denied or never granted.
    PermissionDenied,
    /// The handle is stale, revoked or belongs to another application.
    InvalidHandle,
    /// The grant or handle table is full.
    TableFull,
    /// The device category does not support the requested access.
    InvalidClassAccess,
    /// The grant request is invalid.
    InvalidRequest,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Grant {
    app: AppId,
    device: DeviceId,
    class: DeviceClass,
    access: DeviceAccess,
    revoked: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct HandleRecord {
    handle: DeviceHandle,
    app: AppId,
    device: DeviceId,
    class: DeviceClass,
    access: DeviceAccess,
    active: bool,
}

/// Bounded device permission and opaque-handle broker.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DevicePermissionBroker {
    grants: [Option<Grant>; MAX_GRANTS],
    handles: [Option<HandleRecord>; MAX_HANDLES],
    next_handle: u32,
}

impl DevicePermissionBroker {
    /// Creates an empty broker. Every access is denied by default.
    pub const fn new() -> Self {
        Self {
            grants: [None; MAX_GRANTS],
            handles: [None; MAX_HANDLES],
            next_handle: 1,
        }
    }

    /// Grants explicit access to one application. Existing access is not
    /// implied; the caller must have user/admin approval before this call.
    pub fn grant(
        &mut self,
        app: AppId,
        device: DeviceId,
        class: DeviceClass,
        access: DeviceAccess,
    ) -> Result<(), BrokerError> {
        if app.0 == 0 || device.0 == 0 {
            return Err(BrokerError::InvalidRequest);
        }
        if access == DeviceAccess::Capture && !class.is_capture() {
            return Err(BrokerError::InvalidClassAccess);
        }
        if class == DeviceClass::Camera && matches!(access, DeviceAccess::Write) {
            return Err(BrokerError::InvalidClassAccess);
        }

        for slot in &mut self.grants {
            if let Some(existing) = slot {
                if existing.app == app && existing.device == device && !existing.revoked {
                    existing.class = class;
                    existing.access = access;
                    return Ok(());
                }
                if existing.app == app
                    && existing.device == device
                    && existing.revoked
                    && existing.class == class
                {
                    *slot = Some(Grant {
                        app,
                        device,
                        class,
                        access,
                        revoked: false,
                    });
                    return Ok(());
                }
            }
        }

        let Some(slot) = self.grants.iter_mut().find(|slot| slot.is_none()) else {
            return Err(BrokerError::TableFull);
        };
        *slot = Some(Grant {
            app,
            device,
            class,
            access,
            revoked: false,
        });
        Ok(())
    }

    /// Returns true when a non-revoked grant covers `access`.
    pub fn can_access(&self, app: AppId, device: DeviceId, access: DeviceAccess) -> bool {
        self.grants.iter().flatten().any(|grant| {
            !grant.revoked
                && grant.app == app
                && grant.device == device
                && access.covered_by(grant.access)
        })
    }

    /// Opens an opaque handle after checking the grant.
    ///
    /// Ordinary applications receive only this broker handle, never a raw
    /// MMIO, DMA, interrupt or block-device handle.
    pub fn open_handle(
        &mut self,
        app: AppId,
        device: DeviceId,
        access: DeviceAccess,
    ) -> Result<DeviceHandle, BrokerError> {
        if !self.can_access(app, device, access) {
            return Err(BrokerError::PermissionDenied);
        }
        let class = self
            .grants
            .iter()
            .flatten()
            .find(|grant| !grant.revoked && grant.app == app && grant.device == device)
            .map(|grant| grant.class)
            .ok_or(BrokerError::PermissionDenied)?;

        let Some(slot) = self.handles.iter_mut().find(|slot| slot.is_none()) else {
            return Err(BrokerError::TableFull);
        };
        let raw = self.next_handle;
        self.next_handle = self.next_handle.wrapping_add(1).max(1);
        let handle = DeviceHandle(raw);
        *slot = Some(HandleRecord {
            handle,
            app,
            device,
            class,
            access,
            active: true,
        });
        Ok(handle)
    }

    /// Validates an opaque handle for the calling application.
    pub fn check_handle(
        &self,
        app: AppId,
        handle: DeviceHandle,
        access: DeviceAccess,
    ) -> Result<DeviceId, BrokerError> {
        let record = self
            .handles
            .iter()
            .flatten()
            .find(|record| record.handle == handle && record.active)
            .ok_or(BrokerError::InvalidHandle)?;
        if record.app != app {
            return Err(BrokerError::InvalidHandle);
        }
        if record.access != access {
            return Err(BrokerError::PermissionDenied);
        }
        if !self.can_access(app, record.device, access) {
            return Err(BrokerError::PermissionDenied);
        }
        Ok(record.device)
    }

    /// Closes one handle.
    pub fn close_handle(&mut self, handle: DeviceHandle) -> bool {
        let Some(slot) = self
            .handles
            .iter_mut()
            .find(|slot| slot.as_ref().is_some_and(|record| record.handle == handle))
        else {
            return false;
        };
        *slot = None;
        true
    }

    /// Revokes every grant and handle for an application/device pair.
    pub fn revoke(&mut self, app: AppId, device: DeviceId) -> usize {
        let mut count = 0usize;
        for grant in self.grants.iter_mut().flatten() {
            if grant.app == app && grant.device == device && !grant.revoked {
                grant.revoked = true;
                count += 1;
            }
        }
        for slot in &mut self.handles {
            if slot
                .as_ref()
                .is_some_and(|record| record.app == app && record.device == device)
            {
                *slot = None;
            }
        }
        count
    }

    /// Returns true when the camera or microphone indicator must be shown for
    /// `device`.
    pub fn capture_indicator(&self, device: DeviceId) -> bool {
        self.handles.iter().flatten().any(|record| {
            record.active
                && record.device == device
                && record.access == DeviceAccess::Capture
                && record.class.is_capture()
                && self.can_access(record.app, record.device, DeviceAccess::Capture)
        })
    }

    /// Returns true when any capture indicator is active.
    pub fn any_capture_indicator(&self) -> bool {
        self.handles.iter().flatten().any(|record| {
            record.active
                && record.access == DeviceAccess::Capture
                && record.class.is_capture()
                && self.can_access(record.app, record.device, DeviceAccess::Capture)
        })
    }

    /// Number of active handles.
    pub fn active_handles(&self) -> usize {
        self.handles
            .iter()
            .flatten()
            .filter(|record| record.active)
            .count()
    }
}

impl Default for DevicePermissionBroker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_is_denied_by_default() {
        let mut broker = DevicePermissionBroker::new();
        let app = AppId(10);
        let device = DeviceId(2);
        assert!(!broker.can_access(app, device, DeviceAccess::Read));
        assert_eq!(
            broker.open_handle(app, device, DeviceAccess::Read),
            Err(BrokerError::PermissionDenied)
        );
        assert!(!broker.any_capture_indicator());
    }

    #[test]
    fn explicit_grants_cover_requests_and_handles_are_opaque() {
        let mut broker = DevicePermissionBroker::new();
        let app = AppId(10);
        let other = AppId(11);
        let device = DeviceId(2);
        assert_eq!(
            broker.grant(app, device, DeviceClass::Storage, DeviceAccess::Read),
            Ok(())
        );
        assert!(broker.can_access(app, device, DeviceAccess::Read));
        assert!(!broker.can_access(app, device, DeviceAccess::Write));
        assert!(!broker.can_access(other, device, DeviceAccess::Read));
        let handle = broker.open_handle(app, device, DeviceAccess::Read).unwrap();
        assert_eq!(handle.raw(), 1);
        assert_eq!(
            broker.check_handle(app, handle, DeviceAccess::Read),
            Ok(device)
        );
        assert_eq!(
            broker.check_handle(other, handle, DeviceAccess::Read),
            Err(BrokerError::InvalidHandle)
        );
        assert_eq!(
            broker.check_handle(app, handle, DeviceAccess::Write),
            Err(BrokerError::PermissionDenied)
        );
        assert!(broker.close_handle(handle));
        assert!(!broker.close_handle(handle));
        assert_eq!(
            broker.check_handle(app, handle, DeviceAccess::Read),
            Err(BrokerError::InvalidHandle)
        );
    }

    #[test]
    fn capture_indicator_tracks_open_handles_and_revocation() {
        let mut broker = DevicePermissionBroker::new();
        let app = AppId(20);
        let mic = DeviceId(7);
        assert_eq!(
            broker.grant(app, mic, DeviceClass::AudioCapture, DeviceAccess::Capture),
            Ok(())
        );
        assert_eq!(
            broker.grant(app, mic, DeviceClass::AudioPlayback, DeviceAccess::Capture),
            Err(BrokerError::InvalidClassAccess)
        );
        assert!(!broker.capture_indicator(mic));
        let handle = broker.open_handle(app, mic, DeviceAccess::Capture).unwrap();
        assert!(broker.capture_indicator(mic));
        assert!(broker.any_capture_indicator());
        assert_eq!(
            broker.check_handle(app, handle, DeviceAccess::Capture),
            Ok(mic)
        );
        assert_eq!(broker.revoke(app, mic), 1);
        assert!(!broker.capture_indicator(mic));
        assert_eq!(broker.active_handles(), 0);
        assert_eq!(
            broker.check_handle(app, handle, DeviceAccess::Capture),
            Err(BrokerError::InvalidHandle)
        );
        assert!(!broker.can_access(app, mic, DeviceAccess::Capture));
    }

    #[test]
    fn handle_and_grant_tables_are_bounded() {
        let mut broker = DevicePermissionBroker::new();
        let app = AppId(1);
        for index in 0..MAX_GRANTS {
            let device = DeviceId(index as u32 + 1);
            assert_eq!(
                broker.grant(app, device, DeviceClass::Other, DeviceAccess::Read),
                Ok(())
            );
        }
        assert_eq!(
            broker.grant(
                app,
                DeviceId(MAX_GRANTS as u32 + 1),
                DeviceClass::Other,
                DeviceAccess::Read
            ),
            Err(BrokerError::TableFull)
        );
        for index in 0..MAX_HANDLES {
            let handle = broker
                .open_handle(app, DeviceId(index as u32 + 1), DeviceAccess::Read)
                .unwrap();
            assert_eq!(handle.raw(), index as u32 + 1);
        }
        assert_eq!(
            broker.open_handle(app, DeviceId(1), DeviceAccess::Read),
            Err(BrokerError::TableFull)
        );
    }
}
