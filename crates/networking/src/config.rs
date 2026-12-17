//! Interface configuration, interface profiles, hostname policy and loopback.

use crate::NetError;
use crate::addr::{Ipv4Addr, Ipv4Prefix, MacAddr};

/// Maximum interface name length.
pub const MAX_INTERFACE_NAME_LEN: usize = 15;
/// Maximum hostname label length.
pub const MAX_HOSTNAME_LEN: usize = 63;
/// Maximum stored interface profiles.
pub const MAX_INTERFACE_PROFILES: usize = 8;
/// Minimum supported MTU (IPv6 minimum link MTU).
pub const MIN_MTU: u16 = 1280;
/// Maximum supported MTU in this model.
pub const MAX_MTU: u16 = 9000;

/// A bounded interface name rendered as ASCII.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct InterfaceName {
    bytes: [u8; MAX_INTERFACE_NAME_LEN],
    len: u8,
}

impl InterfaceName {
    /// Parses a short ASCII interface name.
    pub fn parse(text: &str) -> Result<Self, NetError> {
        let bytes = text.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_INTERFACE_NAME_LEN {
            return Err(NetError::Invalid);
        }
        let mut name = Self {
            bytes: [0; MAX_INTERFACE_NAME_LEN],
            len: bytes.len() as u8,
        };
        for (index, &byte) in bytes.iter().enumerate() {
            if !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_') {
                return Err(NetError::Invalid);
            }
            name.bytes[index] = byte;
        }
        Ok(name)
    }

    /// Returns the name text.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

/// A validated hostname for DHCP and mDNS.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Hostname {
    bytes: [u8; MAX_HOSTNAME_LEN],
    len: u8,
}

impl Hostname {
    /// Parses and canonicalizes a hostname label.
    pub fn parse(text: &str) -> Result<Self, NetError> {
        let bytes = text.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_HOSTNAME_LEN {
            return Err(NetError::Invalid);
        }
        if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
            return Err(NetError::Invalid);
        }
        let mut hostname = Self {
            bytes: [0; MAX_HOSTNAME_LEN],
            len: bytes.len() as u8,
        };
        for (index, &byte) in bytes.iter().enumerate() {
            if !(byte.is_ascii_alphanumeric() || byte == b'-') {
                return Err(NetError::Invalid);
            }
            hostname.bytes[index] = byte.to_ascii_lowercase();
        }
        if hostname.as_str() == "localhost" {
            return Err(NetError::NameNotAllowed);
        }
        Ok(hostname)
    }

    /// Returns the canonical text.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }

    /// Returns an error when the hostname appears to be derived from a MAC
    /// address, a supplied serial-like token, or a generic hardware label.
    ///
    /// The check is deliberately conservative: it rejects MAC text with or
    /// without separators, a serial token of at least four characters, and
    /// names consisting only of a long hexadecimal string.
    pub fn reject_hardware_derived(
        &self,
        mac: Option<MacAddr>,
        serial_hint: Option<&str>,
    ) -> Result<(), NetError> {
        let name = self.as_str();
        if let Some(mac) = mac {
            let octets = mac.octets();
            let mut compact = [0u8; 12];
            for (index, byte) in octets.iter().enumerate() {
                let nibble = |value: u8| -> u8 {
                    if value < 10 {
                        b'0' + value
                    } else {
                        b'a' + (value - 10)
                    }
                };
                compact[index * 2] = nibble(byte >> 4);
                compact[index * 2 + 1] = nibble(byte & 0x0f);
            }
            if let Ok(compact_text) = core::str::from_utf8(&compact)
                && name.contains(compact_text)
            {
                return Err(NetError::NameNotAllowed);
            }
            let mut colon = [0u8; 17];
            colon[2] = b':';
            colon[5] = b':';
            colon[8] = b':';
            colon[11] = b':';
            colon[14] = b':';
            for (index, byte) in octets.iter().enumerate() {
                let high = if byte >> 4 < 10 {
                    b'0' + (byte >> 4)
                } else {
                    b'a' + ((byte >> 4) - 10)
                };
                let low = if byte & 0x0f < 10 {
                    b'0' + (byte & 0x0f)
                } else {
                    b'a' + ((byte & 0x0f) - 10)
                };
                colon[index * 3] = high;
                colon[index * 3 + 1] = low;
            }
            if let Ok(mac_text) = core::str::from_utf8(&colon)
                && name.contains(mac_text)
            {
                return Err(NetError::NameNotAllowed);
            }
            let mut dash = colon;
            let mut dash_index = 0usize;
            while dash_index < dash.len() {
                if dash[dash_index] == b':' {
                    dash[dash_index] = b'-';
                }
                dash_index += 1;
            }
            if let Ok(dash_text) = core::str::from_utf8(&dash)
                && name.contains(dash_text)
            {
                return Err(NetError::NameNotAllowed);
            }
            // A short unique suffix taken from the last three MAC octets is
            // also a common hardware-derived hostname pattern.
            if let Ok(suffix) = core::str::from_utf8(&colon[9..]) {
                let suffix_compact: [u8; 6] = [
                    colon[9], colon[10], colon[12], colon[13], colon[15], colon[16],
                ];
                if let Ok(suffix_text) = core::str::from_utf8(&suffix_compact)
                    && name.len() >= 8
                    && name.ends_with(suffix_text)
                {
                    return Err(NetError::NameNotAllowed);
                }
                if name.len() >= 8 && name.ends_with(suffix) {
                    return Err(NetError::NameNotAllowed);
                }
            }
        }
        if let Some(serial) = serial_hint {
            let trimmed = serial.trim();
            if trimmed.len() >= 4 {
                let mut lower = [0u8; 64];
                let bytes = trimmed.as_bytes();
                let count = bytes.len().min(lower.len());
                for index in 0..count {
                    lower[index] = bytes[index].to_ascii_lowercase();
                }
                if let Ok(serial_text) = core::str::from_utf8(&lower[..count])
                    && !serial_text.is_empty()
                    && name.contains(serial_text)
                {
                    return Err(NetError::NameNotAllowed);
                }
            }
        }
        let hex_or_digits = name.len() >= 8 && name.bytes().all(|byte| byte.is_ascii_hexdigit());
        if hex_or_digits && name.bytes().any(|byte| byte.is_ascii_digit()) {
            return Err(NetError::NameNotAllowed);
        }
        Ok(())
    }
}

/// IPv4 configuration for an interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ipv4Configuration {
    /// Automatic configuration through DHCPv4.
    Dhcp,
    /// Static address, gateway and optional DNS servers.
    Static(StaticIpv4Config),
}

/// Validated static IPv4 configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StaticIpv4Config {
    /// Interface address and prefix.
    pub address: Ipv4Prefix,
    /// Optional default gateway.
    pub gateway: Option<Ipv4Addr>,
    /// DNS servers (at most two).
    pub dns: [Option<Ipv4Addr>; 2],
}

impl StaticIpv4Config {
    /// Validates the address, gateway and DNS entries.
    pub fn validate(&self) -> Result<(), NetError> {
        let prefix = self.address;
        if prefix.prefix_len() == 0 || prefix.prefix_len() > 30 {
            return Err(NetError::Invalid);
        }
        let address = prefix.address();
        if address.is_unspecified()
            || address.is_loopback()
            || address.is_multicast()
            || address == prefix.broadcast()
            || address == prefix.network()
        {
            return Err(NetError::Invalid);
        }
        if let Some(gateway) = self.gateway
            && (gateway == address
                || gateway == prefix.network()
                || gateway == prefix.broadcast()
                || !prefix.contains(gateway)
                || gateway.is_multicast()
                || gateway.is_unspecified())
        {
            return Err(NetError::Invalid);
        }
        for server in self.dns.iter().flatten() {
            if server.is_unspecified()
                || server.is_broadcast()
                || server.is_multicast()
                || server.is_loopback()
            {
                return Err(NetError::Invalid);
            }
        }
        Ok(())
    }
}

/// Configuration for one network interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterfaceConfig {
    /// Interface name.
    pub name: InterfaceName,
    /// Whether the interface is administratively enabled.
    pub enabled: bool,
    /// IPv4 configuration.
    pub ipv4: Ipv4Configuration,
    /// Whether IPv6 link-local and SLAAC are enabled.
    pub ipv6_enabled: bool,
    /// Interface MTU.
    pub mtu: u16,
}

impl InterfaceConfig {
    /// Validates all fields.
    pub fn validate(&self) -> Result<(), NetError> {
        if !(MIN_MTU..=MAX_MTU).contains(&self.mtu) {
            return Err(NetError::Invalid);
        }
        if let Ipv4Configuration::Static(config) = self.ipv4 {
            config.validate()?;
        }
        Ok(())
    }
}

/// A per-interface connection profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterfaceProfile {
    /// Interface configuration.
    pub config: InterfaceConfig,
    /// Higher values are preferred when selecting an automatic profile.
    pub priority: u8,
    /// Whether the profile connects automatically.
    pub auto_connect: bool,
}

impl InterfaceProfile {
    /// Validates the profile.
    pub fn validate(&self) -> Result<(), NetError> {
        self.config.validate()
    }
}

/// A bounded profile table with deterministic priority selection.
#[derive(Clone, Copy, Debug)]
pub struct ProfileTable {
    profiles: [Option<InterfaceProfile>; MAX_INTERFACE_PROFILES],
}

impl ProfileTable {
    /// Creates an empty profile table.
    pub const fn new() -> Self {
        Self {
            profiles: [None; MAX_INTERFACE_PROFILES],
        }
    }

    /// Adds or replaces a profile keyed by interface name.
    pub fn upsert(&mut self, profile: InterfaceProfile) -> Result<(), NetError> {
        profile.validate()?;
        if let Some(slot) = self
            .profiles
            .iter_mut()
            .flatten()
            .find(|existing| existing.config.name == profile.config.name)
        {
            *slot = profile;
            return Ok(());
        }
        let free = self
            .profiles
            .iter()
            .position(|entry| entry.is_none())
            .ok_or(NetError::TooLarge)?;
        self.profiles[free] = Some(profile);
        Ok(())
    }

    /// Removes a profile by interface name.
    pub fn remove(&mut self, name: InterfaceName) -> bool {
        let mut removed = false;
        for slot in &mut self.profiles {
            if let Some(profile) = slot
                && profile.config.name == name
            {
                *slot = None;
                removed = true;
            }
        }
        removed
    }

    /// Returns the profile for an interface.
    pub fn get(&self, name: InterfaceName) -> Option<InterfaceProfile> {
        self.profiles
            .iter()
            .flatten()
            .find(|profile| profile.config.name == name)
            .copied()
    }

    /// Returns the highest-priority enabled auto-connect profile.
    ///
    /// When `offline` is true no profile is selected. Ties keep the earlier
    /// inserted profile.
    pub fn select_auto(&self, offline: bool) -> Option<InterfaceProfile> {
        if offline {
            return None;
        }
        let mut best: Option<InterfaceProfile> = None;
        for profile in self.profiles.iter().flatten() {
            if !profile.auto_connect || !profile.config.enabled {
                continue;
            }
            match best {
                Some(current) if current.priority >= profile.priority => {}
                _ => best = Some(*profile),
            }
        }
        best
    }

    /// Returns the number of stored profiles.
    pub fn len(&self) -> usize {
        self.profiles.iter().flatten().count()
    }

    /// Returns true when empty.
    pub fn is_empty(&self) -> bool {
        self.profiles.iter().all(Option::is_none)
    }
}

impl Default for ProfileTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Lifecycle state of one interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InterfaceState {
    /// Administratively disabled.
    Disabled,
    /// Link down; no traffic.
    LinkDown,
    /// Link up but no usable address.
    NoAddress,
    /// DHCP discovery/request in progress.
    Configuring,
    /// A usable address is configured.
    Configured,
    /// Configuration failed and requires user action or retry.
    Failed,
}

/// Explicit connectivity summary used by settings and diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConnectivitySnapshot {
    /// True when the user selected offline mode.
    pub offline: bool,
    /// True when loopback traffic is available.
    pub loopback_available: bool,
    /// True when any interface is configured and online.
    pub has_configured_interface: bool,
    /// Number of interfaces in the failed state.
    pub failed_interfaces: u8,
}

impl ConnectivitySnapshot {
    /// Returns true when at least one interface is configured and not offline.
    pub const fn is_online(&self) -> bool {
        !self.offline && self.has_configured_interface
    }
}

/// Host loopback addresses and helper checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Loopback {
    address_v4: Ipv4Addr,
    address_v6: [u8; 16],
}

impl Loopback {
    /// Standard IPv4 loopback address `127.0.0.1`.
    pub const IPV4: Self = Self {
        address_v4: Ipv4Addr::LOOPBACK,
        address_v6: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
    };

    /// Returns the loopback IPv4 address.
    pub const fn ipv4(&self) -> Ipv4Addr {
        self.address_v4
    }

    /// Returns the loopback IPv6 octets (`::1`).
    pub const fn ipv6_octets(&self) -> [u8; 16] {
        self.address_v6
    }

    /// Returns true for an IPv4 loopback destination.
    pub const fn routes_ipv4(destination: Ipv4Addr) -> bool {
        destination.is_loopback()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::format;

    fn static_config() -> StaticIpv4Config {
        StaticIpv4Config {
            address: Ipv4Prefix::parse("192.168.1.20/24").unwrap(),
            gateway: Some(Ipv4Addr::new([192, 168, 1, 1])),
            dns: [
                Some(Ipv4Addr::new([192, 168, 1, 1])),
                Some(Ipv4Addr::new([1, 1, 1, 1])),
            ],
        }
    }

    fn profile(name: &str, priority: u8, auto_connect: bool, enabled: bool) -> InterfaceProfile {
        InterfaceProfile {
            config: InterfaceConfig {
                name: InterfaceName::parse(name).unwrap(),
                enabled,
                ipv4: Ipv4Configuration::Dhcp,
                ipv6_enabled: true,
                mtu: 1500,
            },
            priority,
            auto_connect,
        }
    }

    #[test]
    fn interface_names_and_hostnames() {
        assert_eq!(InterfaceName::parse("eth0").unwrap().as_str(), "eth0");
        assert!(InterfaceName::parse("").is_err());
        assert!(InterfaceName::parse("eth 0").is_err());
        assert!(InterfaceName::parse("a_very_long_interface_name").is_err());
        assert_eq!(Hostname::parse("Nova-PC").unwrap().as_str(), "nova-pc");
        assert!(Hostname::parse("-bad").is_err());
        assert!(Hostname::parse("bad-").is_err());
        assert!(Hostname::parse("has.dot").is_err());
        assert!(Hostname::parse("host name").is_err());
        assert_eq!(Hostname::parse("localhost"), Err(NetError::NameNotAllowed));
        assert!(Hostname::parse(&"a".repeat(64)).is_err());
    }

    #[test]
    fn hostname_policy_rejects_hardware_derived_names() {
        let mac = MacAddr::new([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
        let good = Hostname::parse("nova-workstation").unwrap();
        assert!(
            good.reject_hardware_derived(Some(mac), Some("SN12345"))
                .is_ok()
        );
        for text in [
            "hostaabbccddeeff",
            "host-aa-bb-cc-dd-ee-ff",
            "pc-aabbccddeeff",
            "node00ddeeff",
        ] {
            assert!(Hostname::parse(text).is_ok(), "{text}");
            let hostname = Hostname::parse(text).unwrap();
            assert_eq!(
                hostname.reject_hardware_derived(Some(mac), None),
                Err(NetError::NameNotAllowed),
                "{text}"
            );
        }
        let serial_name = Hostname::parse("workstation-sn12345").unwrap();
        assert_eq!(
            serial_name.reject_hardware_derived(Some(mac), Some("sn12345")),
            Err(NetError::NameNotAllowed)
        );
        let hex_only = Hostname::parse("deadbeef01").unwrap();
        assert_eq!(
            hex_only.reject_hardware_derived(None, None),
            Err(NetError::NameNotAllowed)
        );
        let all_letters = Hostname::parse("deadbeef").unwrap();
        assert!(all_letters.reject_hardware_derived(None, None).is_ok());
    }

    #[test]
    fn static_ipv4_validation_rejects_bad_values() {
        assert!(static_config().validate().is_ok());
        let mut bad = static_config();
        bad.gateway = Some(Ipv4Addr::new([10, 0, 0, 1]));
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        let mut bad = static_config();
        bad.address = Ipv4Prefix::parse("192.168.1.0/24").unwrap();
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        let mut bad = static_config();
        bad.address = Ipv4Prefix::parse("192.168.1.255/24").unwrap();
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        let mut bad = static_config();
        bad.address = Ipv4Prefix::parse("192.168.1.1/0").unwrap();
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        let mut bad = static_config();
        bad.dns[0] = Some(Ipv4Addr::BROADCAST);
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        let mut bad = static_config();
        bad.address = Ipv4Prefix::parse("127.0.0.1/8").unwrap();
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        let mut bad = static_config();
        bad.address = Ipv4Prefix::parse("192.168.1.1/31").unwrap();
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        let mut invalid_prefix = static_config();
        invalid_prefix.address = Ipv4Prefix::parse("192.168.1.1/32").unwrap();
        assert_eq!(invalid_prefix.validate(), Err(NetError::Invalid));
    }

    #[test]
    fn interface_validation_covers_mtu_and_static_config() {
        let valid = profile("eth0", 1, true, true);
        assert!(valid.validate().is_ok());
        let mut bad = valid;
        bad.config.mtu = 1000;
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        let mut bad = valid;
        bad.config.mtu = 10000;
        assert_eq!(bad.validate(), Err(NetError::Invalid));
        let mut static_bad = valid;
        static_bad.config.ipv4 = Ipv4Configuration::Static(StaticIpv4Config {
            address: Ipv4Prefix::parse("10.0.0.1/24").unwrap(),
            gateway: Some(Ipv4Addr::new([10, 0, 1, 1])),
            dns: [None, None],
        });
        assert_eq!(static_bad.validate(), Err(NetError::Invalid));
        let mut good_static = valid;
        good_static.config.ipv4 = Ipv4Configuration::Static(static_config());
        assert!(good_static.validate().is_ok());
    }

    #[test]
    fn profile_table_selects_priority_and_honors_offline() {
        let mut table = ProfileTable::new();
        assert!(table.is_empty());
        table.upsert(profile("eth0", 10, true, true)).unwrap();
        table.upsert(profile("eth1", 50, true, true)).unwrap();
        table.upsert(profile("eth2", 100, true, false)).unwrap();
        table.upsert(profile("eth3", 200, false, true)).unwrap();
        assert_eq!(table.len(), 4);
        let selected = table.select_auto(false).unwrap();
        assert_eq!(selected.config.name.as_str(), "eth1");
        assert!(table.select_auto(true).is_none());
        // Replacement is keyed by name and does not grow the table.
        table.upsert(profile("eth0", 200, true, true)).unwrap();
        assert_eq!(table.len(), 4);
        assert_eq!(
            table.select_auto(false).unwrap().config.name.as_str(),
            "eth0"
        );
        assert!(table.remove(InterfaceName::parse("eth0").unwrap()));
        assert!(!table.remove(InterfaceName::parse("eth0").unwrap()));
        assert_ne!(
            table.select_auto(false).unwrap().config.name.as_str(),
            "eth0"
        );
    }

    #[test]
    fn profile_table_is_bounded() {
        let mut table = ProfileTable::new();
        for index in 0..MAX_INTERFACE_PROFILES {
            table
                .upsert(profile(&format!("eth{index}"), 1, true, true))
                .unwrap();
        }
        assert_eq!(
            table.upsert(profile("eth-overflow", 1, true, true)),
            Err(NetError::TooLarge)
        );
    }

    #[test]
    fn loopback_and_connectivity_snapshot() {
        assert_eq!(Loopback::IPV4.ipv4(), Ipv4Addr::LOOPBACK);
        assert_eq!(Loopback::IPV4.ipv6_octets()[15], 1);
        assert!(Loopback::routes_ipv4(Ipv4Addr::new([127, 2, 3, 4])));
        assert!(!Loopback::routes_ipv4(Ipv4Addr::new([10, 0, 0, 1])));
        let offline = ConnectivitySnapshot {
            offline: true,
            loopback_available: true,
            has_configured_interface: true,
            failed_interfaces: 0,
        };
        assert!(!offline.is_online());
        let online = ConnectivitySnapshot {
            offline: false,
            loopback_available: true,
            has_configured_interface: true,
            failed_interfaces: 0,
        };
        assert!(online.is_online());
    }
}
