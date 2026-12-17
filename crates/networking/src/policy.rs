//! Per-application network permission policy and bounded diagnostics.
//!
//! Network access is denied by default. Outbound grants are independent for
//! local-network and Internet scopes. Inbound connections are always denied
//! for applications in this policy model. Loopback and local IPC are separate
//! classes and are never conflated with external network access.

use crate::NetError;

/// Maximum stored application rules.
pub const MAX_APP_RULES: usize = 32;

/// The scope of an outbound network destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkScope {
    /// Link-local, on-link or private local network traffic.
    LocalNetwork,
    /// Routed Internet traffic.
    Internet,
}

/// Traffic class checked by the network policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrafficClass {
    /// Unsolicited traffic arriving from a network interface.
    Inbound,
    /// Outbound traffic in one network scope.
    Outbound(NetworkScope),
    /// Host-local loopback traffic (for example `127.0.0.1` or `::1`).
    Loopback,
    /// Local IPC between NOVA components; separate from network policy.
    LocalIpc,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct AppRule {
    app_id: u32,
    local_network: bool,
    internet: bool,
}

impl AppRule {
    const fn empty() -> Option<Self> {
        None
    }

    const fn is_empty(&self) -> bool {
        !self.local_network && !self.internet
    }
}

/// Bounded policy counters used by diagnostics.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PolicyDiagnostics {
    /// Outbound requests allowed by a grant.
    pub outbound_allowed: u64,
    /// Outbound requests denied by policy.
    pub outbound_denied: u64,
    /// Inbound attempts denied.
    pub inbound_denied: u64,
    /// Loopback checks allowed.
    pub loopback_allowed: u64,
    /// Local IPC checks allowed.
    pub local_ipc_allowed: u64,
    /// Policy rule changes (grants and revocations).
    pub rule_changes: u64,
    /// Explicit revocations performed.
    pub revocations: u64,
    /// Received packets recorded by the network service.
    pub rx_packets: u64,
    /// Transmitted packets recorded by the network service.
    pub tx_packets: u64,
    /// Received payload bytes recorded.
    pub rx_bytes: u64,
    /// Transmitted payload bytes recorded.
    pub tx_bytes: u64,
    /// Packets dropped by the stack or policy.
    pub dropped: u64,
}

/// A fixed-capacity application network policy.
#[derive(Clone, Copy, Debug)]
pub struct NetworkPolicy {
    rules: [Option<AppRule>; MAX_APP_RULES],
    diagnostics: PolicyDiagnostics,
}

impl NetworkPolicy {
    /// Creates an empty deny-all policy.
    pub const fn new() -> Self {
        Self {
            rules: [AppRule::empty(); MAX_APP_RULES],
            diagnostics: PolicyDiagnostics {
                outbound_allowed: 0,
                outbound_denied: 0,
                inbound_denied: 0,
                loopback_allowed: 0,
                local_ipc_allowed: 0,
                rule_changes: 0,
                revocations: 0,
                rx_packets: 0,
                tx_packets: 0,
                rx_bytes: 0,
                tx_bytes: 0,
                dropped: 0,
            },
        }
    }

    /// Grants outbound access for one application and scope.
    pub fn grant(&mut self, app_id: u32, scope: NetworkScope) -> Result<(), NetError> {
        if let Some(rule) = self
            .rules
            .iter_mut()
            .flatten()
            .find(|rule| rule.app_id == app_id)
        {
            match scope {
                NetworkScope::LocalNetwork => rule.local_network = true,
                NetworkScope::Internet => rule.internet = true,
            }
            self.diagnostics.rule_changes = self.diagnostics.rule_changes.saturating_add(1);
            return Ok(());
        }
        let free = self
            .rules
            .iter()
            .position(|rule| rule.is_none())
            .ok_or(NetError::TooLarge)?;
        let rule = match scope {
            NetworkScope::LocalNetwork => AppRule {
                app_id,
                local_network: true,
                internet: false,
            },
            NetworkScope::Internet => AppRule {
                app_id,
                local_network: false,
                internet: true,
            },
        };
        self.rules[free] = Some(rule);
        self.diagnostics.rule_changes = self.diagnostics.rule_changes.saturating_add(1);
        Ok(())
    }

    /// Revokes one scope for an application.
    ///
    /// Returns true when a grant was removed. When both scopes are false the
    /// rule is removed so the fixed table slot can be reused.
    pub fn revoke(&mut self, app_id: u32, scope: NetworkScope) -> bool {
        let mut removed = false;
        for slot in &mut self.rules {
            if let Some(rule) = slot
                && rule.app_id == app_id
            {
                match scope {
                    NetworkScope::LocalNetwork => {
                        removed = rule.local_network;
                        rule.local_network = false;
                    }
                    NetworkScope::Internet => {
                        removed = rule.internet;
                        rule.internet = false;
                    }
                }
                if removed {
                    self.diagnostics.rule_changes = self.diagnostics.rule_changes.saturating_add(1);
                    self.diagnostics.revocations = self.diagnostics.revocations.saturating_add(1);
                }
                if rule.is_empty() {
                    *slot = None;
                }
                break;
            }
        }
        removed
    }

    /// Removes all grants for an application.
    pub fn revoke_all(&mut self, app_id: u32) -> bool {
        let mut removed = false;
        for slot in &mut self.rules {
            if let Some(rule) = slot
                && rule.app_id == app_id
            {
                removed = true;
                *slot = None;
                break;
            }
        }
        if removed {
            self.diagnostics.rule_changes = self.diagnostics.rule_changes.saturating_add(1);
            self.diagnostics.revocations = self.diagnostics.revocations.saturating_add(1);
        }
        removed
    }

    /// Returns true when the application holds a grant for the scope.
    pub fn is_allowed(&self, app_id: u32, scope: NetworkScope) -> bool {
        self.rules
            .iter()
            .flatten()
            .find(|rule| rule.app_id == app_id)
            .map(|rule| match scope {
                NetworkScope::LocalNetwork => rule.local_network,
                NetworkScope::Internet => rule.internet,
            })
            .unwrap_or(false)
    }

    /// Authorizes and records one outbound request.
    pub fn authorize_outbound(&mut self, app_id: u32, scope: NetworkScope) -> bool {
        if self.is_allowed(app_id, scope) {
            self.diagnostics.outbound_allowed = self.diagnostics.outbound_allowed.saturating_add(1);
            true
        } else {
            self.diagnostics.outbound_denied = self.diagnostics.outbound_denied.saturating_add(1);
            false
        }
    }

    /// Denies all unsolicited inbound network traffic.
    pub fn authorize_inbound(&mut self, _app_id: u32) -> bool {
        self.diagnostics.inbound_denied = self.diagnostics.inbound_denied.saturating_add(1);
        false
    }

    /// Authorizes host-local loopback traffic, which does not use a network
    /// interface.
    pub fn authorize_loopback(&mut self) -> bool {
        self.diagnostics.loopback_allowed = self.diagnostics.loopback_allowed.saturating_add(1);
        true
    }

    /// Authorizes local IPC; this is independent of network grants.
    pub fn authorize_local_ipc(&mut self) -> bool {
        self.diagnostics.local_ipc_allowed = self.diagnostics.local_ipc_allowed.saturating_add(1);
        true
    }

    /// Checks and records one traffic class decision.
    pub fn check_traffic(&mut self, app_id: u32, class: TrafficClass) -> bool {
        match class {
            TrafficClass::Inbound => self.authorize_inbound(app_id),
            TrafficClass::Outbound(scope) => self.authorize_outbound(app_id, scope),
            TrafficClass::Loopback => self.authorize_loopback(),
            TrafficClass::LocalIpc => self.authorize_local_ipc(),
        }
    }

    /// Records one received packet and its payload length.
    pub fn record_rx(&mut self, bytes: usize) {
        self.diagnostics.rx_packets = self.diagnostics.rx_packets.saturating_add(1);
        self.diagnostics.rx_bytes = self.diagnostics.rx_bytes.saturating_add(bytes as u64);
    }

    /// Records one transmitted packet and its payload length.
    pub fn record_tx(&mut self, bytes: usize) {
        self.diagnostics.tx_packets = self.diagnostics.tx_packets.saturating_add(1);
        self.diagnostics.tx_bytes = self.diagnostics.tx_bytes.saturating_add(bytes as u64);
    }

    /// Records one dropped packet.
    pub fn record_drop(&mut self) {
        self.diagnostics.dropped = self.diagnostics.dropped.saturating_add(1);
    }

    /// Returns a snapshot of diagnostics counters.
    pub const fn diagnostics(&self) -> PolicyDiagnostics {
        self.diagnostics
    }

    /// Returns the number of stored application rules.
    pub fn rule_count(&self) -> usize {
        self.rules.iter().flatten().count()
    }
}

impl Default for NetworkPolicy {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_denies_outbound_and_inbound() {
        let mut policy = NetworkPolicy::new();
        assert!(!policy.is_allowed(1, NetworkScope::LocalNetwork));
        assert!(!policy.is_allowed(1, NetworkScope::Internet));
        assert!(!policy.authorize_outbound(1, NetworkScope::Internet));
        assert!(!policy.authorize_outbound(1, NetworkScope::LocalNetwork));
        assert!(!policy.authorize_inbound(1));
        let diagnostics = policy.diagnostics();
        assert_eq!(diagnostics.outbound_denied, 2);
        assert_eq!(diagnostics.inbound_denied, 1);
        assert_eq!(diagnostics.outbound_allowed, 0);
    }

    #[test]
    fn local_and_internet_grants_are_independent_and_revocable() {
        let mut policy = NetworkPolicy::new();
        policy.grant(42, NetworkScope::LocalNetwork).unwrap();
        assert!(policy.is_allowed(42, NetworkScope::LocalNetwork));
        assert!(!policy.is_allowed(42, NetworkScope::Internet));
        assert!(policy.authorize_outbound(42, NetworkScope::LocalNetwork));
        assert!(!policy.authorize_outbound(42, NetworkScope::Internet));

        policy.grant(42, NetworkScope::Internet).unwrap();
        assert!(policy.is_allowed(42, NetworkScope::Internet));
        assert_eq!(policy.rule_count(), 1);
        assert!(policy.revoke(42, NetworkScope::LocalNetwork));
        assert!(!policy.revoke(42, NetworkScope::LocalNetwork));
        assert!(!policy.is_allowed(42, NetworkScope::LocalNetwork));
        assert!(policy.is_allowed(42, NetworkScope::Internet));
        assert!(policy.revoke_all(42));
        assert!(!policy.revoke_all(42));
        assert_eq!(policy.rule_count(), 0);
    }

    #[test]
    fn inbound_is_always_denied_even_with_all_grants() {
        let mut policy = NetworkPolicy::new();
        policy.grant(7, NetworkScope::LocalNetwork).unwrap();
        policy.grant(7, NetworkScope::Internet).unwrap();
        assert!(!policy.check_traffic(7, TrafficClass::Inbound));
        assert!(!policy.authorize_inbound(7));
        let diagnostics = policy.diagnostics();
        assert_eq!(diagnostics.inbound_denied, 2);
        assert_eq!(diagnostics.outbound_allowed, 0);
    }

    #[test]
    fn loopback_and_local_ipc_are_separate_classes() {
        let mut policy = NetworkPolicy::new();
        assert!(policy.check_traffic(99, TrafficClass::Loopback));
        assert!(policy.check_traffic(99, TrafficClass::LocalIpc));
        assert!(!policy.check_traffic(99, TrafficClass::Outbound(NetworkScope::Internet)));
        assert!(!policy.check_traffic(99, TrafficClass::Inbound));
        let diagnostics = policy.diagnostics();
        assert_eq!(diagnostics.loopback_allowed, 1);
        assert_eq!(diagnostics.local_ipc_allowed, 1);
        assert_eq!(diagnostics.outbound_denied, 1);
        assert_eq!(diagnostics.inbound_denied, 1);
    }

    #[test]
    fn rules_are_bounded_and_revoked_slots_are_reused() {
        let mut policy = NetworkPolicy::new();
        for app in 0..MAX_APP_RULES as u32 {
            policy.grant(app, NetworkScope::Internet).unwrap();
        }
        assert_eq!(policy.rule_count(), MAX_APP_RULES);
        assert_eq!(
            policy.grant(999, NetworkScope::Internet),
            Err(NetError::TooLarge)
        );
        assert!(policy.revoke_all(0));
        assert_eq!(policy.rule_count(), MAX_APP_RULES - 1);
        policy.grant(999, NetworkScope::LocalNetwork).unwrap();
        assert_eq!(policy.rule_count(), MAX_APP_RULES);
        assert!(policy.is_allowed(999, NetworkScope::LocalNetwork));
    }

    #[test]
    fn diagnostics_counters_are_independent_and_saturating() {
        let mut policy = NetworkPolicy::new();
        policy.record_rx(64);
        policy.record_rx(128);
        policy.record_tx(32);
        policy.record_drop();
        policy.grant(5, NetworkScope::Internet).unwrap();
        assert!(policy.authorize_outbound(5, NetworkScope::Internet));
        let diagnostics = policy.diagnostics();
        assert_eq!(diagnostics.rx_packets, 2);
        assert_eq!(diagnostics.rx_bytes, 192);
        assert_eq!(diagnostics.tx_packets, 1);
        assert_eq!(diagnostics.tx_bytes, 32);
        assert_eq!(diagnostics.dropped, 1);
        assert_eq!(diagnostics.outbound_allowed, 1);
        assert_eq!(diagnostics.rule_changes, 1);
        assert_eq!(diagnostics.revocations, 0);
    }
}
