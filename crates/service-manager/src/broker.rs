//! Capability broker scoped by service identity and version.

use crate::ids::{Capability, CapabilityList, ServiceId, ServiceOrigin, Version};
use crate::{MAX_GRANTS, ServiceError};

/// Maximum services registered with one capability broker.
pub const MAX_BROKER_SERVICES: usize = 24;

/// Endpoint metadata returned after a capability request is authorized.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BrokeredEndpoint {
    pub id: ServiceId,
    pub version: Version,
    pub origin: ServiceOrigin,
    capabilities: CapabilityList,
}

impl BrokeredEndpoint {
    /// Returns true when the target declares this capability.
    pub fn declares(&self, capability: Capability) -> bool {
        self.capabilities.contains(capability)
    }

    /// Iterates over declared capabilities.
    pub fn capabilities(&self) -> impl Iterator<Item = Capability> + '_ {
        self.capabilities.iter()
    }
}

/// Explicit capability grant between two service identity/version pairs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CapabilityGrant {
    pub consumer: ServiceId,
    pub consumer_version: Version,
    pub target: ServiceId,
    pub target_version: Version,
    pub capability: Capability,
    pub expires_at_ms: Option<u64>,
}

/// Bounded service registry and explicit capability-grant table.
#[derive(Clone, Copy)]
pub struct CapabilityBroker {
    services: [Option<BrokeredEndpoint>; MAX_BROKER_SERVICES],
    service_len: u8,
    grants: [Option<CapabilityGrant>; MAX_GRANTS],
    grant_len: u8,
}

impl CapabilityBroker {
    /// Creates an empty broker.
    pub const fn new() -> Self {
        Self {
            services: [None; MAX_BROKER_SERVICES],
            service_len: 0,
            grants: [None; MAX_GRANTS],
            grant_len: 0,
        }
    }

    /// Registers a service endpoint with its declared capabilities.
    pub fn register_endpoint(
        &mut self,
        id: ServiceId,
        version: Version,
        origin: ServiceOrigin,
        capabilities: CapabilityList,
    ) -> Result<(), ServiceError> {
        if self.find_service(&id).is_some() {
            return Err(ServiceError::DuplicateService);
        }
        let len = self.service_len as usize;
        if len >= MAX_BROKER_SERVICES {
            return Err(ServiceError::Capacity);
        }
        self.services[len] = Some(BrokeredEndpoint {
            id,
            version,
            origin,
            capabilities,
        });
        self.service_len += 1;
        Ok(())
    }

    /// Creates a time-unlimited explicit grant.
    pub fn grant(
        &mut self,
        consumer: ServiceId,
        consumer_version: Version,
        target: ServiceId,
        target_version: Version,
        capability: Capability,
    ) -> Result<(), ServiceError> {
        self.grant_until(
            consumer,
            consumer_version,
            target,
            target_version,
            capability,
            None,
        )
    }

    /// Creates an explicit grant with an optional expiry time.
    #[allow(clippy::too_many_arguments)]
    pub fn grant_until(
        &mut self,
        consumer: ServiceId,
        consumer_version: Version,
        target: ServiceId,
        target_version: Version,
        capability: Capability,
        expires_at_ms: Option<u64>,
    ) -> Result<(), ServiceError> {
        let target_endpoint = self
            .find_service(&target)
            .ok_or(ServiceError::UnknownService)?;
        if target_endpoint.version != target_version {
            return Err(ServiceError::UnknownService);
        }
        if !target_endpoint.capabilities.contains(capability) {
            return Err(ServiceError::UndeclaredCapability);
        }
        let consumer_endpoint = self
            .find_service(&consumer)
            .ok_or(ServiceError::UnknownService)?;
        if consumer_endpoint.version != consumer_version {
            return Err(ServiceError::UnknownService);
        }
        if consumer_endpoint.origin == ServiceOrigin::ThirdParty && capability.is_privileged() {
            return Err(ServiceError::Unprivileged);
        }

        if let Some(existing) = self.grants[..self.grant_len as usize]
            .iter_mut()
            .flatten()
            .find(|grant| {
                grant.consumer == consumer
                    && grant.consumer_version == consumer_version
                    && grant.target == target
                    && grant.target_version == target_version
                    && grant.capability == capability
            })
        {
            existing.expires_at_ms = expires_at_ms;
            return Ok(());
        }

        let len = self.grant_len as usize;
        if len >= MAX_GRANTS {
            return Err(ServiceError::Capacity);
        }
        self.grants[len] = Some(CapabilityGrant {
            consumer,
            consumer_version,
            target,
            target_version,
            capability,
            expires_at_ms,
        });
        self.grant_len += 1;
        Ok(())
    }

    /// Revokes every exact grant for the given consumer and target capability.
    pub fn revoke(
        &mut self,
        consumer: &ServiceId,
        target: &ServiceId,
        capability: Capability,
    ) -> bool {
        let mut removed = false;
        let mut index = 0usize;
        while index < self.grant_len as usize {
            let matches = self.grants[index].is_some_and(|grant| {
                grant.consumer == *consumer
                    && grant.target == *target
                    && grant.capability == capability
            });
            if matches {
                removed = true;
                let mut shift = index;
                while shift + 1 < self.grant_len as usize {
                    self.grants[shift] = self.grants[shift + 1];
                    shift += 1;
                }
                self.grants[self.grant_len as usize - 1] = None;
                self.grant_len -= 1;
            } else {
                index += 1;
            }
        }
        removed
    }

    /// Authorizes a capability request using an explicit grant.
    ///
    /// The returned endpoint proves the target declared the capability and the
    /// exact consumer/target version pair has a live grant.
    pub fn authorize(
        &self,
        consumer: ServiceId,
        consumer_version: Version,
        target: ServiceId,
        target_version: Version,
        capability: Capability,
        now_ms: u64,
    ) -> Result<BrokeredEndpoint, ServiceError> {
        let target_endpoint = self.match_service(&target, target_version)?;
        let consumer_endpoint = self.match_service(&consumer, consumer_version)?;
        if !target_endpoint.capabilities.contains(capability) {
            return Err(ServiceError::UndeclaredCapability);
        }
        if consumer_endpoint.origin == ServiceOrigin::ThirdParty && capability.is_privileged() {
            return Err(ServiceError::Unprivileged);
        }

        let mut found = None;
        for grant in self.grants[..self.grant_len as usize].iter().flatten() {
            if grant.consumer == consumer
                && grant.consumer_version == consumer_version
                && grant.target == target
                && grant.target_version == target_version
                && grant.capability == capability
            {
                found = Some(*grant);
                break;
            }
        }
        let grant = found.ok_or(ServiceError::CapabilityDenied)?;
        if grant.expires_at_ms.is_some_and(|expires| now_ms >= expires) {
            return Err(ServiceError::GrantExpired);
        }
        Ok(target_endpoint)
    }

    /// Returns the number of registered services.
    pub const fn service_count(&self) -> usize {
        self.service_len as usize
    }

    /// Returns the number of stored grants.
    pub const fn grant_count(&self) -> usize {
        self.grant_len as usize
    }

    /// Returns true when an endpoint for `id` is registered.
    pub fn has_endpoint(&self, id: &ServiceId) -> bool {
        self.find_service(id).is_some()
    }

    /// Revokes every grant where `id` is either the consumer or the target.
    /// Returns the number of removed grants.
    pub fn revoke_service(&mut self, id: &ServiceId) -> usize {
        let mut removed = 0usize;
        let mut index = 0usize;
        while index < self.grant_len as usize {
            let matches = self.grants[index]
                .is_some_and(|grant| grant.consumer == *id || grant.target == *id);
            if matches {
                removed += 1;
                let mut shift = index;
                while shift + 1 < self.grant_len as usize {
                    self.grants[shift] = self.grants[shift + 1];
                    shift += 1;
                }
                self.grants[self.grant_len as usize - 1] = None;
                self.grant_len -= 1;
            } else {
                index += 1;
            }
        }
        removed
    }

    /// Removes one service endpoint and all grants that reference it.
    /// Returns true when the endpoint existed.
    pub fn unregister_endpoint(&mut self, id: &ServiceId) -> bool {
        let Some(index) = self.services[..self.service_len as usize]
            .iter()
            .position(|entry| entry.is_some_and(|endpoint| endpoint.id == *id))
        else {
            return false;
        };
        let mut shift = index;
        while shift + 1 < self.service_len as usize {
            self.services[shift] = self.services[shift + 1];
            shift += 1;
        }
        self.services[self.service_len as usize - 1] = None;
        self.service_len -= 1;
        self.revoke_service(id);
        true
    }

    fn find_service(&self, id: &ServiceId) -> Option<BrokeredEndpoint> {
        self.services[..self.service_len as usize]
            .iter()
            .flatten()
            .find(|endpoint| endpoint.id == *id)
            .copied()
    }

    fn match_service(
        &self,
        id: &ServiceId,
        version: Version,
    ) -> Result<BrokeredEndpoint, ServiceError> {
        match self.find_service(id) {
            Some(endpoint) if endpoint.version == version => Ok(endpoint),
            Some(_) => Err(ServiceError::CapabilityDenied),
            None => Err(ServiceError::UnknownService),
        }
    }
}

impl Default for CapabilityBroker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> ServiceId {
        ServiceId::parse(text).unwrap()
    }

    fn v(major: u16) -> Version {
        Version::new(major, 0, 0)
    }

    fn caps(items: &[Capability]) -> CapabilityList {
        let mut list = CapabilityList::empty();
        for item in items {
            list.push(*item).unwrap();
        }
        list
    }

    fn broker() -> CapabilityBroker {
        let mut broker = CapabilityBroker::new();
        broker
            .register_endpoint(
                id("org.nova.storage"),
                v(1),
                ServiceOrigin::Builtin,
                caps(&[Capability::StorageRead, Capability::StorageWrite]),
            )
            .unwrap();
        broker
            .register_endpoint(
                id("org.nova.app"),
                v(1),
                ServiceOrigin::SignedOfficial,
                caps(&[Capability::NetworkClient]),
            )
            .unwrap();
        broker
            .register_endpoint(
                id("org.third.party"),
                v(1),
                ServiceOrigin::ThirdParty,
                caps(&[Capability::NetworkClient]),
            )
            .unwrap();
        broker
    }

    #[test]
    fn explicit_grant_authorizes_matching_versions() {
        let mut broker = broker();
        broker
            .grant(
                id("org.nova.app"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
            )
            .unwrap();
        let endpoint = broker
            .authorize(
                id("org.nova.app"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
                100,
            )
            .unwrap();
        assert_eq!(endpoint.id, id("org.nova.storage"));
        assert!(endpoint.declares(Capability::StorageRead));
        assert_eq!(broker.grant_count(), 1);
        assert_eq!(broker.service_count(), 3);
    }

    #[test]
    fn ungranted_undeclared_and_version_mismatch_are_denied() {
        let mut broker = broker();
        assert_eq!(
            broker.authorize(
                id("org.nova.app"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
                0
            ),
            Err(ServiceError::CapabilityDenied)
        );
        assert_eq!(
            broker.grant(
                id("org.nova.app"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::AudioOutput
            ),
            Err(ServiceError::UndeclaredCapability)
        );
        broker
            .grant(
                id("org.nova.app"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
            )
            .unwrap();
        assert_eq!(
            broker.authorize(
                id("org.nova.app"),
                v(2),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
                0
            ),
            Err(ServiceError::CapabilityDenied)
        );
        assert_eq!(
            broker.authorize(
                id("org.nova.app"),
                v(1),
                id("org.nova.storage"),
                v(2),
                Capability::StorageRead,
                0
            ),
            Err(ServiceError::CapabilityDenied)
        );
    }

    #[test]
    fn third_party_cannot_obtain_privileged_capabilities() {
        let mut broker = broker();
        assert_eq!(
            broker.grant(
                id("org.third.party"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageWrite
            ),
            Err(ServiceError::Unprivileged)
        );
        broker
            .grant(
                id("org.third.party"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
            )
            .unwrap();
        assert_eq!(
            broker.authorize(
                id("org.third.party"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
                0
            ),
            Ok(BrokeredEndpoint {
                id: id("org.nova.storage"),
                version: v(1),
                origin: ServiceOrigin::Builtin,
                capabilities: caps(&[Capability::StorageRead, Capability::StorageWrite]),
            })
        );
    }

    #[test]
    fn expiry_and_revocation_are_enforced() {
        let mut broker = broker();
        broker
            .grant_until(
                id("org.nova.app"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
                Some(500),
            )
            .unwrap();
        assert!(
            broker
                .authorize(
                    id("org.nova.app"),
                    v(1),
                    id("org.nova.storage"),
                    v(1),
                    Capability::StorageRead,
                    499
                )
                .is_ok()
        );
        assert_eq!(
            broker.authorize(
                id("org.nova.app"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
                500
            ),
            Err(ServiceError::GrantExpired)
        );
        assert!(broker.revoke(
            &id("org.nova.app"),
            &id("org.nova.storage"),
            Capability::StorageRead
        ));
        assert_eq!(broker.grant_count(), 0);
        assert_eq!(
            broker.authorize(
                id("org.nova.app"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
                0
            ),
            Err(ServiceError::CapabilityDenied)
        );
        assert!(!broker.revoke(
            &id("org.nova.app"),
            &id("org.nova.storage"),
            Capability::StorageRead
        ));
    }

    #[test]
    fn duplicate_registration_and_capacity_are_bounded() {
        let mut broker = broker();
        assert_eq!(
            broker.register_endpoint(
                id("org.nova.storage"),
                v(2),
                ServiceOrigin::Builtin,
                CapabilityList::empty()
            ),
            Err(ServiceError::DuplicateService)
        );
        assert_eq!(
            broker.grant(
                id("org.nova.app"),
                v(1),
                id("org.nova.unknown"),
                v(1),
                Capability::StorageRead
            ),
            Err(ServiceError::UnknownService)
        );
        assert_eq!(
            broker.authorize(
                id("org.nova.unknown"),
                v(1),
                id("org.nova.storage"),
                v(1),
                Capability::StorageRead,
                0
            ),
            Err(ServiceError::UnknownService)
        );
    }
}
