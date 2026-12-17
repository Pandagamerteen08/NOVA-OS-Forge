//! Network packet-transport abstraction.

use crate::Result;

/// Ethernet MAC address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MacAddress(pub [u8; 6]);

impl MacAddress {
    /// Broadcast destination.
    pub const BROADCAST: Self = Self([0xff; 6]);

    /// Returns true when the address is all zeroes.
    pub fn is_zero(&self) -> bool {
        self.0 == [0; 6]
    }

    /// Returns true when the multicast bit is set.
    pub fn is_multicast(&self) -> bool {
        self.0[0] & 1 != 0
    }

    /// Returns true when this is a valid unicast interface address.
    pub fn is_valid_unicast(&self) -> bool {
        !self.is_zero() && !self.is_multicast()
    }
}

/// Information reported by a network driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetworkDeviceInfo {
    /// Interface MAC address.
    pub mac_address: MacAddress,
    /// Maximum transmission unit in bytes, at least 68 and at most 65535.
    pub mtu: u16,
    /// Physical link state.
    pub link_up: bool,
    /// Driver supports IPv4 frames.
    pub supports_ipv4: bool,
    /// Driver supports IPv6 frames.
    pub supports_ipv6: bool,
    /// Human-readable driver or model name.
    pub model: &'static str,
}

impl NetworkDeviceInfo {
    /// Validates device metadata.
    pub fn validate(&self) -> Result<()> {
        if self.mtu < 68 {
            return Err(crate::Error::InvalidArgument);
        }
        if self.model.is_empty() {
            return Err(crate::Error::InvalidArgument);
        }
        Ok(())
    }
}

/// Ethernet frame transport implemented by a NIC driver.
///
/// The driver exchanges complete Ethernet frames. ARP, IPv4, IPv6, DHCP, DNS
/// and transport state machines live in `nova-networking`, not in the driver.
pub trait PacketTransport {
    /// Returns the current link metadata.
    fn info(&self) -> Result<NetworkDeviceInfo>;

    /// Transmits one complete Ethernet frame.
    fn transmit(&mut self, frame: &[u8]) -> Result<()>;

    /// Receives one frame into `buffer`, returning its length, or `None` when
    /// no frame is pending.
    fn receive(&mut self, buffer: &mut [u8]) -> Result<Option<usize>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    #[test]
    fn mac_address_predicates_are_correct() {
        assert!(MacAddress([0x02, 0, 0, 0, 0, 1]).is_valid_unicast());
        assert!(!MacAddress([0x02, 0, 0, 0, 0, 1]).is_multicast());
        assert!(MacAddress([0x01, 0, 0x5e, 0, 0, 1]).is_multicast());
        assert!(MacAddress([0; 6]).is_zero());
        assert!(!MacAddress([0; 6]).is_valid_unicast());
        assert!(MacAddress::BROADCAST.is_multicast());
    }

    #[test]
    fn device_info_validates_mtu_and_model() {
        let info = NetworkDeviceInfo {
            mac_address: MacAddress([0x52, 0x54, 0x00, 0x12, 0x34, 0x56]),
            mtu: 1500,
            link_up: true,
            supports_ipv4: true,
            supports_ipv6: true,
            model: "virtio-net",
        };
        assert_eq!(info.validate(), Ok(()));
        assert_eq!(
            NetworkDeviceInfo { mtu: 67, ..info }.validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            NetworkDeviceInfo { model: "", ..info }.validate(),
            Err(Error::InvalidArgument)
        );
    }
}
