//! DNS message handling, bounded cache and `.local` mDNS helpers.
//!
//! Names are bounded ASCII host labels (letters, digits, `-` and `_`).
//! Internationalized names are not decoded here. Compression pointers are
//! followed with a strict backward-only rule, a pointer-jump limit and total
//! name-length bounds.

use crate::NetError;
use crate::addr::{Ipv4Addr, Ipv6Addr};

/// DNS server port.
pub const DNS_PORT: u16 = 53;
/// mDNS port.
pub const MDNS_PORT: u16 = 5353;
/// Fixed DNS header length.
pub const DNS_HEADER_LEN: usize = 12;
/// Maximum wire-format name length.
pub const DNS_MAX_NAME_WIRE: usize = 255;
/// Maximum labels in a name.
pub const DNS_MAX_LABEL_LEN: usize = 63;
/// Maximum compression pointer jumps while decoding one name.
pub const MAX_COMPRESSION_JUMPS: usize = 16;
/// Maximum questions retained in one parsed message.
pub const MAX_DNS_QUESTIONS: usize = 4;
/// Maximum answers retained in one parsed message.
pub const MAX_DNS_RECORDS: usize = 8;
/// Maximum entries in a [`DnsCache`].
pub const MAX_DNS_CACHE: usize = 16;
/// DNS record type A.
pub const DNS_TYPE_A: u16 = 1;
/// DNS record type AAAA.
pub const DNS_TYPE_AAAA: u16 = 28;
/// DNS class IN.
pub const DNS_CLASS_IN: u16 = 1;
/// DNS response flag.
pub const DNS_FLAG_RESPONSE: u16 = 0x8000;
/// DNS recursion-desired flag.
pub const DNS_FLAG_RECURSION_DESIRED: u16 = 0x0100;
/// DNS authority-answer flag.
pub const DNS_FLAG_AUTHORITATIVE: u16 = 0x0400;
/// DNS truncated flag.
pub const DNS_FLAG_TRUNCATED: u16 = 0x0200;

/// A bounded canonical DNS name stored as lowercase dot-separated labels.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct DnsName {
    bytes: [u8; 253],
    len: u8,
}

impl DnsName {
    /// Root name (`.`).
    pub const fn root() -> Self {
        Self {
            bytes: [0; 253],
            len: 0,
        }
    }

    /// Parses and canonicalizes a bounded ASCII domain name.
    pub fn parse(text: &str) -> Result<Self, NetError> {
        if text.is_empty() {
            return Err(NetError::Invalid);
        }
        if text == "." {
            return Ok(Self::root());
        }
        let trimmed = text.strip_suffix('.').unwrap_or(text);
        if trimmed.is_empty() {
            return Err(NetError::Invalid);
        }
        let mut name = Self::root();
        let mut label_len = 0usize;
        let mut label_start = true;
        for byte in trimmed.bytes() {
            if byte == b'.' {
                if label_len == 0 || label_start || label_len > DNS_MAX_LABEL_LEN {
                    return Err(NetError::Invalid);
                }
                if name.bytes[name.len as usize - 1] == b'-' {
                    return Err(NetError::Invalid);
                }
                if name.len as usize >= 253 {
                    return Err(NetError::TooLarge);
                }
                name.bytes[name.len as usize] = b'.';
                name.len += 1;
                label_len = 0;
                label_start = true;
                continue;
            }
            if !is_name_byte(byte) {
                return Err(NetError::Invalid);
            }
            if label_start && byte == b'-' {
                return Err(NetError::Invalid);
            }
            label_len += 1;
            if label_len > DNS_MAX_LABEL_LEN {
                return Err(NetError::Invalid);
            }
            if name.len as usize >= 253 {
                return Err(NetError::TooLarge);
            }
            name.bytes[name.len as usize] = byte.to_ascii_lowercase();
            name.len += 1;
            label_start = false;
        }
        if label_len == 0 || label_len > DNS_MAX_LABEL_LEN {
            return Err(NetError::Invalid);
        }
        let last = name.bytes[name.len as usize - 1];
        if last == b'-' {
            return Err(NetError::Invalid);
        }
        Ok(name)
    }

    /// Returns the canonical text or `.` for the root.
    pub fn as_str(&self) -> &str {
        if self.len == 0 {
            "."
        } else {
            core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or(".")
        }
    }

    /// Returns true for the root name.
    pub const fn is_root(&self) -> bool {
        self.len == 0
    }

    /// Returns true when the name ends in `.local` with at least one host label.
    pub fn is_mdns_local(&self) -> bool {
        let text = self.as_str();
        text.len() > ".local".len() && text.ends_with(".local")
    }

    /// Encodes the name into wire format without compression.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, NetError> {
        if self.len == 0 {
            if out.is_empty() {
                return Err(NetError::BufferTooSmall);
            }
            out[0] = 0;
            return Ok(1);
        }
        let mut written = 0usize;
        for label in self.as_str().split('.') {
            if label.is_empty() || label.len() > DNS_MAX_LABEL_LEN {
                return Err(NetError::Invalid);
            }
            if written + 1 + label.len() + 1 > out.len() {
                return Err(NetError::BufferTooSmall);
            }
            out[written] = label.len() as u8;
            written += 1;
            out[written..written + label.len()].copy_from_slice(label.as_bytes());
            written += label.len();
        }
        if written >= out.len() {
            return Err(NetError::BufferTooSmall);
        }
        out[written] = 0;
        written += 1;
        if written > DNS_MAX_NAME_WIRE {
            return Err(NetError::TooLarge);
        }
        Ok(written)
    }
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

fn decode_name(message: &[u8], start: usize) -> Result<(DnsName, usize), NetError> {
    if start >= message.len() {
        return Err(NetError::Truncated);
    }
    let mut position = start;
    let mut next_offset = None;
    let mut jumps = 0usize;
    let mut name = DnsName::root();

    loop {
        if position >= message.len() {
            return Err(NetError::Truncated);
        }
        let length = message[position];
        if length == 0 {
            position += 1;
            if next_offset.is_none() {
                next_offset = Some(position);
            }
            break;
        }
        if length & 0xc0 == 0xc0 {
            if position + 1 >= message.len() {
                return Err(NetError::Truncated);
            }
            let pointer = (usize::from(length & 0x3f) << 8) | usize::from(message[position + 1]);
            if pointer < DNS_HEADER_LEN || pointer >= message.len() || pointer >= position {
                return Err(NetError::Invalid);
            }
            jumps += 1;
            if jumps > MAX_COMPRESSION_JUMPS {
                return Err(NetError::Invalid);
            }
            if next_offset.is_none() {
                next_offset = Some(position + 2);
            }
            position = pointer;
            continue;
        }
        if length & 0xc0 != 0 {
            return Err(NetError::Invalid);
        }
        let label_len = usize::from(length);
        if label_len > DNS_MAX_LABEL_LEN {
            return Err(NetError::Invalid);
        }
        position += 1;
        let end = position.checked_add(label_len).ok_or(NetError::Invalid)?;
        if end > message.len() {
            return Err(NetError::Truncated);
        }
        if name.len > 0 {
            if name.len as usize + 1 > 253 {
                return Err(NetError::TooLarge);
            }
            name.bytes[name.len as usize] = b'.';
            name.len += 1;
        }
        if name.len as usize + label_len > 253 {
            return Err(NetError::TooLarge);
        }
        for &byte in &message[position..end] {
            if !is_name_byte(byte) {
                return Err(NetError::Invalid);
            }
            name.bytes[name.len as usize] = byte.to_ascii_lowercase();
            name.len += 1;
        }
        position = end;
    }
    Ok((name, next_offset.unwrap_or(position)))
}

/// A parsed DNS header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DnsHeader {
    /// Transaction identifier.
    pub id: u16,
    /// Header flags.
    pub flags: u16,
    /// Question count.
    pub question_count: u16,
    /// Answer record count.
    pub answer_count: u16,
}

impl DnsHeader {
    /// Returns true when the response bit is set.
    pub const fn is_response(&self) -> bool {
        self.flags & DNS_FLAG_RESPONSE != 0
    }

    /// Returns true when the truncated bit is set.
    pub const fn is_truncated(&self) -> bool {
        self.flags & DNS_FLAG_TRUNCATED != 0
    }

    /// Returns the 4-bit response code.
    pub const fn rcode(&self) -> u8 {
        (self.flags & 0x000f) as u8
    }
}

/// A DNS question.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DnsQuestion {
    /// Question name.
    pub name: DnsName,
    /// Query type.
    pub qtype: u16,
    /// Query class.
    pub qclass: u16,
}

impl DnsQuestion {
    const EMPTY: Self = Self {
        name: DnsName::root(),
        qtype: 0,
        qclass: 0,
    };
}

/// Record data retained by this bounded parser.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DnsRecordData {
    /// IPv4 address (A record).
    A(Ipv4Addr),
    /// IPv6 address (AAAA record).
    Aaaa(Ipv6Addr),
    /// Any other validated record type whose rdata is skipped.
    Other,
}

/// A parsed DNS resource record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DnsRecord {
    /// Owner name.
    pub name: DnsName,
    /// Record type.
    pub rr_type: u16,
    /// Record class.
    pub class: u16,
    /// Time to live in seconds.
    pub ttl: u32,
    /// Parsed address data or opaque marker.
    pub data: DnsRecordData,
}

impl DnsRecord {
    const EMPTY: Self = Self {
        name: DnsName::root(),
        rr_type: 0,
        class: 0,
        ttl: 0,
        data: DnsRecordData::Other,
    };
}

/// A parsed DNS message with bounded question and answer arrays.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DnsMessage {
    /// Parsed header.
    pub header: DnsHeader,
    /// Parsed questions.
    pub questions: [DnsQuestion; MAX_DNS_QUESTIONS],
    /// Number of valid questions.
    pub question_count: u8,
    /// Parsed answers.
    pub answers: [DnsRecord; MAX_DNS_RECORDS],
    /// Number of valid answers.
    pub answer_count: u8,
}

impl DnsMessage {
    /// Parses a bounded DNS message.
    pub fn parse(bytes: &[u8]) -> Result<Self, NetError> {
        if bytes.len() < DNS_HEADER_LEN {
            return Err(NetError::Truncated);
        }
        let header = DnsHeader {
            id: u16::from_be_bytes([bytes[0], bytes[1]]),
            flags: u16::from_be_bytes([bytes[2], bytes[3]]),
            question_count: u16::from_be_bytes([bytes[4], bytes[5]]),
            answer_count: u16::from_be_bytes([bytes[6], bytes[7]]),
        };
        let authority_count = u16::from_be_bytes([bytes[8], bytes[9]]);
        let additional_count = u16::from_be_bytes([bytes[10], bytes[11]]);
        if usize::from(header.question_count) > MAX_DNS_QUESTIONS
            || usize::from(header.answer_count) > MAX_DNS_RECORDS
            || usize::from(authority_count) > 32
            || usize::from(additional_count) > 32
        {
            return Err(NetError::TooLarge);
        }
        let mut message = Self {
            header,
            questions: [DnsQuestion::EMPTY; MAX_DNS_QUESTIONS],
            question_count: 0,
            answers: [DnsRecord::EMPTY; MAX_DNS_RECORDS],
            answer_count: 0,
        };
        let mut offset = DNS_HEADER_LEN;
        let mut index = 0usize;
        while index < usize::from(header.question_count) {
            let (name, next) = decode_name(bytes, offset)?;
            offset = next;
            if offset + 4 > bytes.len() {
                return Err(NetError::Truncated);
            }
            message.questions[index] = DnsQuestion {
                name,
                qtype: u16::from_be_bytes([bytes[offset], bytes[offset + 1]]),
                qclass: u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]),
            };
            offset += 4;
            index += 1;
        }
        message.question_count = header.question_count as u8;

        let mut answer_index = 0usize;
        while answer_index < usize::from(header.answer_count) {
            let (record, next) = parse_record(bytes, offset)?;
            offset = next;
            message.answers[answer_index] = record;
            answer_index += 1;
        }
        message.answer_count = header.answer_count as u8;

        let skip_records = usize::from(authority_count) + usize::from(additional_count);
        let mut skipped = 0usize;
        while skipped < skip_records {
            let (_record, next) = parse_record(bytes, offset)?;
            offset = next;
            skipped += 1;
        }
        Ok(message)
    }
}

fn parse_record(bytes: &[u8], offset: usize) -> Result<(DnsRecord, usize), NetError> {
    let (name, mut position) = decode_name(bytes, offset)?;
    if position + 10 > bytes.len() {
        return Err(NetError::Truncated);
    }
    let rr_type = u16::from_be_bytes([bytes[position], bytes[position + 1]]);
    let class = u16::from_be_bytes([bytes[position + 2], bytes[position + 3]]);
    let ttl = u32::from_be_bytes([
        bytes[position + 4],
        bytes[position + 5],
        bytes[position + 6],
        bytes[position + 7],
    ]);
    let rdlength = usize::from(u16::from_be_bytes([
        bytes[position + 8],
        bytes[position + 9],
    ]));
    position += 10;
    let end = position.checked_add(rdlength).ok_or(NetError::Invalid)?;
    if end > bytes.len() {
        return Err(NetError::Truncated);
    }
    let data = match rr_type {
        DNS_TYPE_A => {
            if rdlength != 4 {
                return Err(NetError::Invalid);
            }
            DnsRecordData::A(Ipv4Addr::new([
                bytes[position],
                bytes[position + 1],
                bytes[position + 2],
                bytes[position + 3],
            ]))
        }
        DNS_TYPE_AAAA => {
            if rdlength != 16 {
                return Err(NetError::Invalid);
            }
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&bytes[position..end]);
            DnsRecordData::Aaaa(Ipv6Addr::from_octets(octets))
        }
        _ => DnsRecordData::Other,
    };
    Ok((
        DnsRecord {
            name,
            rr_type,
            class,
            ttl,
            data,
        },
        end,
    ))
}

fn write_header(
    out: &mut [u8],
    id: u16,
    flags: u16,
    question_count: u16,
    answer_count: u16,
) -> Result<usize, NetError> {
    if out.len() < DNS_HEADER_LEN {
        return Err(NetError::BufferTooSmall);
    }
    out[0..2].copy_from_slice(&id.to_be_bytes());
    out[2..4].copy_from_slice(&flags.to_be_bytes());
    out[4..6].copy_from_slice(&question_count.to_be_bytes());
    out[6..8].copy_from_slice(&answer_count.to_be_bytes());
    out[8..12].fill(0);
    Ok(DNS_HEADER_LEN)
}

/// Builds a recursive DNS query for one name.
pub fn build_query(id: u16, name: DnsName, qtype: u16, out: &mut [u8]) -> Result<usize, NetError> {
    let mut offset = write_header(out, id, DNS_FLAG_RECURSION_DESIRED, 1, 0)?;
    let name_len = name.encode(&mut out[offset..])?;
    offset += name_len;
    if offset + 4 > out.len() {
        return Err(NetError::BufferTooSmall);
    }
    out[offset..offset + 2].copy_from_slice(&qtype.to_be_bytes());
    out[offset + 2..offset + 4].copy_from_slice(&DNS_CLASS_IN.to_be_bytes());
    offset += 4;
    Ok(offset)
}

/// Builds an mDNS query for one `.local` name. The transaction ID is zero.
pub fn build_mdns_query(name: DnsName, qtype: u16, out: &mut [u8]) -> Result<usize, NetError> {
    if !name.is_mdns_local() {
        return Err(NetError::Invalid);
    }
    let mut offset = write_header(out, 0, 0, 1, 0)?;
    let name_len = name.encode(&mut out[offset..])?;
    offset += name_len;
    if offset + 4 > out.len() {
        return Err(NetError::BufferTooSmall);
    }
    out[offset..offset + 2].copy_from_slice(&qtype.to_be_bytes());
    out[offset + 2..offset + 4].copy_from_slice(&DNS_CLASS_IN.to_be_bytes());
    offset += 4;
    Ok(offset)
}

/// Builds a DNS response with zero or one question and A/AAAA answers.
pub fn build_response(
    id: u16,
    question: Option<DnsQuestion>,
    answers: &[DnsRecord],
    out: &mut [u8],
) -> Result<usize, NetError> {
    if answers.len() > MAX_DNS_RECORDS {
        return Err(NetError::TooLarge);
    }
    let question_count = u16::from(question.is_some());
    let flags = DNS_FLAG_RESPONSE | DNS_FLAG_AUTHORITATIVE | DNS_FLAG_RECURSION_DESIRED;
    let mut offset = write_header(out, id, flags, question_count, answers.len() as u16)?;
    if let Some(question) = question {
        let name_len = question.name.encode(&mut out[offset..])?;
        offset += name_len;
        if offset + 4 > out.len() {
            return Err(NetError::BufferTooSmall);
        }
        out[offset..offset + 2].copy_from_slice(&question.qtype.to_be_bytes());
        out[offset + 2..offset + 4].copy_from_slice(&question.qclass.to_be_bytes());
        offset += 4;
    }
    for record in answers {
        let name_len = record.name.encode(&mut out[offset..])?;
        offset += name_len;
        if offset + 10 > out.len() {
            return Err(NetError::BufferTooSmall);
        }
        out[offset..offset + 2].copy_from_slice(&record.rr_type.to_be_bytes());
        out[offset + 2..offset + 4].copy_from_slice(&record.class.to_be_bytes());
        out[offset + 4..offset + 8].copy_from_slice(&record.ttl.to_be_bytes());
        let rdata_len = match record.data {
            DnsRecordData::A(address) => {
                if record.rr_type != DNS_TYPE_A {
                    return Err(NetError::Invalid);
                }
                let end = offset + 10 + 4;
                if end > out.len() {
                    return Err(NetError::BufferTooSmall);
                }
                out[offset + 8..offset + 10].copy_from_slice(&4u16.to_be_bytes());
                out[offset + 10..end].copy_from_slice(&address.octets());
                4
            }
            DnsRecordData::Aaaa(address) => {
                if record.rr_type != DNS_TYPE_AAAA {
                    return Err(NetError::Invalid);
                }
                let end = offset + 10 + 16;
                if end > out.len() {
                    return Err(NetError::BufferTooSmall);
                }
                out[offset + 8..offset + 10].copy_from_slice(&16u16.to_be_bytes());
                out[offset + 10..end].copy_from_slice(&address.octets());
                16
            }
            DnsRecordData::Other => return Err(NetError::Unsupported),
        };
        offset += 10 + rdata_len;
    }
    Ok(offset)
}

/// One cached address record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DnsCacheEntry {
    name: DnsName,
    data: DnsRecordData,
    expires_at: u64,
}

/// A fixed-capacity DNS cache with explicit expiry times in seconds.
#[derive(Clone, Copy, Debug)]
pub struct DnsCache {
    entries: [Option<DnsCacheEntry>; MAX_DNS_CACHE],
    next_victim: usize,
}

impl DnsCache {
    /// Creates an empty cache.
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_DNS_CACHE],
            next_victim: 0,
        }
    }

    /// Inserts an answer with its TTL. Zero-TTL records are ignored.
    pub fn insert_record(&mut self, record: &DnsRecord, now_seconds: u64) -> bool {
        if record.ttl == 0 || record.class != DNS_CLASS_IN {
            return false;
        }
        if !matches!(record.data, DnsRecordData::A(_) | DnsRecordData::Aaaa(_)) {
            return false;
        }
        let expires_at = now_seconds.saturating_add(u64::from(record.ttl));
        if let Some(entry) = self.entries.iter_mut().flatten().find(|entry| {
            entry.name == record.name
                && core::mem::discriminant(&entry.data) == core::mem::discriminant(&record.data)
        }) {
            entry.data = record.data;
            entry.expires_at = expires_at;
            return true;
        }
        let slot = self
            .entries
            .iter()
            .position(Option::is_none)
            .unwrap_or_else(|| {
                let victim = self.next_victim % MAX_DNS_CACHE;
                self.next_victim = (victim + 1) % MAX_DNS_CACHE;
                victim
            });
        self.entries[slot] = Some(DnsCacheEntry {
            name: record.name,
            data: record.data,
            expires_at,
        });
        true
    }

    /// Learns address records from one parsed message. Returns the number stored.
    pub fn learn_message(
        &mut self,
        message: &DnsMessage,
        now_seconds: u64,
        local_only: bool,
    ) -> Result<usize, NetError> {
        if local_only && message.header.id != 0 {
            return Err(NetError::Invalid);
        }
        let mut learned = 0usize;
        let count = usize::from(message.answer_count);
        for record in &message.answers[..count] {
            if local_only && !record.name.is_mdns_local() {
                return Err(NetError::Invalid);
            }
            if self.insert_record(record, now_seconds) {
                learned += 1;
            }
        }
        Ok(learned)
    }

    /// Parses a DNS response and caches its address answers.
    pub fn ingest_response(&mut self, bytes: &[u8], now_seconds: u64) -> Result<usize, NetError> {
        let message = DnsMessage::parse(bytes)?;
        if !message.header.is_response() || message.header.is_truncated() {
            return Err(NetError::Invalid);
        }
        self.learn_message(&message, now_seconds, false)
    }

    /// Looks up an IPv4 address, ignoring expired entries.
    pub fn lookup_a(&self, name: DnsName, now_seconds: u64) -> Option<Ipv4Addr> {
        self.entries.iter().flatten().find_map(|entry| {
            if entry.name == name && now_seconds < entry.expires_at {
                match entry.data {
                    DnsRecordData::A(address) => Some(address),
                    _ => None,
                }
            } else {
                None
            }
        })
    }

    /// Looks up an IPv6 address, ignoring expired entries.
    pub fn lookup_aaaa(&self, name: DnsName, now_seconds: u64) -> Option<Ipv6Addr> {
        self.entries.iter().flatten().find_map(|entry| {
            if entry.name == name && now_seconds < entry.expires_at {
                match entry.data {
                    DnsRecordData::Aaaa(address) => Some(address),
                    _ => None,
                }
            } else {
                None
            }
        })
    }

    /// Removes expired entries and returns how many were removed.
    pub fn purge_expired(&mut self, now_seconds: u64) -> usize {
        let mut removed = 0usize;
        for slot in &mut self.entries {
            if let Some(entry) = slot
                && now_seconds >= entry.expires_at
            {
                *slot = None;
                removed += 1;
            }
        }
        removed
    }

    /// Returns the number of occupied slots including expired entries.
    pub fn len(&self) -> usize {
        self.entries.iter().flatten().count()
    }

    /// Returns true when the cache has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(Option::is_none)
    }
}

impl Default for DnsCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Parses an mDNS response, validates its `.local` answers and caches them.
pub fn ingest_mdns_response(
    bytes: &[u8],
    now_seconds: u64,
    cache: &mut DnsCache,
) -> Result<usize, NetError> {
    let message = DnsMessage::parse(bytes)?;
    if !message.header.is_response() || message.header.is_truncated() {
        return Err(NetError::Invalid);
    }
    cache.learn_message(&message, now_seconds, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::format;

    fn name(text: &str) -> DnsName {
        DnsName::parse(text).unwrap()
    }

    #[test]
    fn name_parse_canonicalize_encode_and_root() {
        let parsed = DnsName::parse("Printer.Local.").unwrap();
        assert_eq!(parsed.as_str(), "printer.local");
        assert!(parsed.is_mdns_local());
        assert!(DnsName::root().is_root());
        assert_eq!(DnsName::root().as_str(), ".");
        assert_eq!(DnsName::parse(".").unwrap(), DnsName::root());
        let mut wire = [0u8; 32];
        let len = name("example.com").encode(&mut wire).unwrap();
        assert_eq!(
            &wire[..len],
            &[
                7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c', b'o', b'm', 0
            ]
        );
        let root_len = DnsName::root().encode(&mut wire).unwrap();
        assert_eq!(&wire[..root_len], &[0]);
        assert_eq!(
            name("printer.local").encode(&mut [0u8; 4]),
            Err(NetError::BufferTooSmall)
        );
    }

    #[test]
    fn name_rejects_malformed_text() {
        for text in [
            "",
            "..",
            ".local",
            "a..b",
            "-host.local",
            "host-.local",
            "host name.local",
            "host!.local",
            "printer.local..",
        ] {
            assert!(DnsName::parse(text).is_err(), "{text}");
        }
        let long_label = "a".repeat(64);
        assert!(DnsName::parse(&long_label).is_err());
        let long_name = "a.".repeat(128) + "local";
        assert!(DnsName::parse(&long_name).is_err());
        assert!(!name("printer.example").is_mdns_local());
        assert!(!name("local").is_mdns_local());
    }

    #[test]
    fn query_round_trip_ipv4_and_ipv6() {
        let mut out = [0u8; 128];
        let len = build_query(0x1234, name("example.com"), DNS_TYPE_A, &mut out).unwrap();
        let message = DnsMessage::parse(&out[..len]).unwrap();
        assert_eq!(message.header.id, 0x1234);
        assert!(!message.header.is_response());
        assert_eq!(message.question_count, 1);
        assert_eq!(message.questions[0].name, name("example.com"));
        assert_eq!(message.questions[0].qtype, DNS_TYPE_A);
        assert_eq!(message.questions[0].qclass, DNS_CLASS_IN);
        assert_eq!(message.answer_count, 0);

        let len = build_query(7, name("ipv6.example"), DNS_TYPE_AAAA, &mut out).unwrap();
        let parsed = DnsMessage::parse(&out[..len]).unwrap();
        assert_eq!(parsed.questions[0].qtype, DNS_TYPE_AAAA);
    }

    #[test]
    fn response_round_trip_and_cache() {
        let answers = [
            DnsRecord {
                name: name("example.com"),
                rr_type: DNS_TYPE_A,
                class: DNS_CLASS_IN,
                ttl: 60,
                data: DnsRecordData::A(Ipv4Addr::new([192, 0, 2, 10])),
            },
            DnsRecord {
                name: name("example.com"),
                rr_type: DNS_TYPE_AAAA,
                class: DNS_CLASS_IN,
                ttl: 120,
                data: DnsRecordData::Aaaa(Ipv6Addr::parse("2001:db8::10").unwrap()),
            },
        ];
        let mut out = [0u8; 256];
        let question = DnsQuestion {
            name: name("example.com"),
            qtype: DNS_TYPE_A,
            qclass: DNS_CLASS_IN,
        };
        let len = build_response(0x55aa, Some(question), &answers, &mut out).unwrap();
        let message = DnsMessage::parse(&out[..len]).unwrap();
        assert!(message.header.is_response());
        assert_eq!(message.header.id, 0x55aa);
        assert_eq!(message.answer_count, 2);
        assert_eq!(message.answers[0], answers[0]);
        assert_eq!(message.answers[1], answers[1]);

        let mut cache = DnsCache::new();
        assert_eq!(cache.ingest_response(&out[..len], 100).unwrap(), 2);
        assert_eq!(cache.len(), 2);
        assert_eq!(
            cache.lookup_a(name("example.com"), 159),
            Some(Ipv4Addr::new([192, 0, 2, 10]))
        );
        assert_eq!(cache.lookup_a(name("example.com"), 160), None);
        assert_eq!(
            cache.lookup_aaaa(name("example.com"), 219),
            Some(Ipv6Addr::parse("2001:db8::10").unwrap())
        );
        assert_eq!(cache.purge_expired(220), 2);
        assert!(cache.is_empty());
    }

    #[test]
    fn compression_pointer_is_decoded_and_invalid_pointers_rejected() {
        let mut bytes = [0u8; 128];
        // Header: id 0x1234, response, 1 question, 1 answer.
        bytes[0] = 0x12;
        bytes[1] = 0x34;
        bytes[2] = 0x81;
        bytes[3] = 0x80;
        bytes[5] = 1;
        bytes[7] = 1;
        let mut offset = 12usize;
        // Question name example.com.
        let mut wire = [0u8; 32];
        let wire_len = name("example.com").encode(&mut wire).unwrap();
        bytes[offset..offset + wire_len].copy_from_slice(&wire[..wire_len]);
        offset += wire_len;
        bytes[offset..offset + 2].copy_from_slice(&DNS_TYPE_A.to_be_bytes());
        bytes[offset + 2..offset + 4].copy_from_slice(&DNS_CLASS_IN.to_be_bytes());
        offset += 4;
        // Answer name pointer to offset 12, A record 192.0.2.1 TTL 30.
        bytes[offset] = 0xc0;
        bytes[offset + 1] = 12;
        offset += 2;
        bytes[offset..offset + 2].copy_from_slice(&DNS_TYPE_A.to_be_bytes());
        bytes[offset + 2..offset + 4].copy_from_slice(&DNS_CLASS_IN.to_be_bytes());
        bytes[offset + 4..offset + 8].copy_from_slice(&30u32.to_be_bytes());
        bytes[offset + 8..offset + 10].copy_from_slice(&4u16.to_be_bytes());
        bytes[offset + 10..offset + 14].copy_from_slice(&[192, 0, 2, 1]);
        offset += 14;
        let message = DnsMessage::parse(&bytes[..offset]).unwrap();
        assert_eq!(message.answer_count, 1);
        assert_eq!(message.answers[0].name, name("example.com"));
        assert_eq!(
            message.answers[0].data,
            DnsRecordData::A(Ipv4Addr::new([192, 0, 2, 1]))
        );

        // Forward pointer is rejected.
        let mut forward = bytes;
        forward[offset - 16] = 0xc0;
        forward[offset - 15] = (offset + 2) as u8;
        let truncated = DnsMessage::parse(&forward[..offset]);
        assert!(matches!(
            truncated,
            Err(NetError::Invalid) | Err(NetError::Truncated)
        ));

        // Pointer loop targeting itself is rejected.
        let mut looped = [0u8; 32];
        looped[..12].copy_from_slice(&bytes[..12]);
        looped[12] = 0xc0;
        looped[13] = 12;
        assert_eq!(DnsMessage::parse(&looped), Err(NetError::Invalid));
    }

    #[test]
    fn malformed_wire_names_and_headers_are_rejected() {
        assert_eq!(
            DnsMessage::parse(&[0u8; DNS_HEADER_LEN - 1]),
            Err(NetError::Truncated)
        );
        let mut bytes = [0u8; 32];
        bytes[5] = 1;
        bytes[12] = 0x40;
        assert_eq!(DnsMessage::parse(&bytes), Err(NetError::Invalid));
        let mut bytes = [0u8; 32];
        bytes[5] = 1;
        bytes[12] = 63;
        assert_eq!(DnsMessage::parse(&bytes), Err(NetError::Truncated));
        let mut bytes = [0u8; 32];
        bytes[5] = 1;
        bytes[12] = 5;
        bytes[13] = b'B';
        bytes[14] = b'!';
        assert_eq!(DnsMessage::parse(&bytes), Err(NetError::Invalid));
        let mut bytes = [0u8; 16];
        bytes[6] = 9;
        assert_eq!(DnsMessage::parse(&bytes), Err(NetError::TooLarge));
        let mut bytes = [0u8; 16];
        bytes[5] = 5;
        assert_eq!(DnsMessage::parse(&bytes), Err(NetError::TooLarge));
    }

    #[test]
    fn cache_is_bounded_and_ignores_zero_ttl_and_other_records() {
        let mut cache = DnsCache::new();
        let zero_ttl = DnsRecord {
            name: name("zero.example"),
            rr_type: DNS_TYPE_A,
            class: DNS_CLASS_IN,
            ttl: 0,
            data: DnsRecordData::A(Ipv4Addr::LOOPBACK),
        };
        assert!(!cache.insert_record(&zero_ttl, 0));
        let other = DnsRecord {
            name: name("other.example"),
            rr_type: 16,
            class: DNS_CLASS_IN,
            ttl: 60,
            data: DnsRecordData::Other,
        };
        assert!(!cache.insert_record(&other, 0));
        for index in 0..(MAX_DNS_CACHE + 4) {
            let record = DnsRecord {
                name: DnsName::parse(&format!("host{index}.example")).unwrap(),
                rr_type: DNS_TYPE_A,
                class: DNS_CLASS_IN,
                ttl: 100,
                data: DnsRecordData::A(Ipv4Addr::new([10, 0, 0, index as u8])),
            };
            cache.insert_record(&record, 0);
        }
        assert_eq!(cache.len(), MAX_DNS_CACHE);
        let newest = name(&format!("host{}.example", MAX_DNS_CACHE + 3));
        assert_eq!(
            cache.lookup_a(newest, 50),
            Some(Ipv4Addr::new([10, 0, 0, (MAX_DNS_CACHE + 3) as u8]))
        );
    }

    #[test]
    fn mdns_query_response_and_local_validation() {
        let mut out = [0u8; 256];
        let local_name = name("printer.local");
        let len = build_mdns_query(local_name, DNS_TYPE_A, &mut out).unwrap();
        let query = DnsMessage::parse(&out[..len]).unwrap();
        assert_eq!(query.header.id, 0);
        assert!(!query.header.is_response());
        assert_eq!(query.questions[0].name, local_name);
        assert_eq!(
            build_mdns_query(name("printer.example"), DNS_TYPE_A, &mut out),
            Err(NetError::Invalid)
        );

        let answer = [DnsRecord {
            name: local_name,
            rr_type: DNS_TYPE_A,
            class: DNS_CLASS_IN,
            ttl: 120,
            data: DnsRecordData::A(Ipv4Addr::new([192, 168, 1, 40])),
        }];
        let len = build_response(0, Some(query.questions[0]), &answer, &mut out).unwrap();
        let mut cache = DnsCache::new();
        assert_eq!(
            ingest_mdns_response(&out[..len], 10, &mut cache).unwrap(),
            1
        );
        assert_eq!(
            cache.lookup_a(local_name, 100),
            Some(Ipv4Addr::new([192, 168, 1, 40]))
        );

        let non_local = [DnsRecord {
            name: name("printer.example"),
            rr_type: DNS_TYPE_A,
            class: DNS_CLASS_IN,
            ttl: 120,
            data: DnsRecordData::A(Ipv4Addr::new([192, 168, 1, 41])),
        }];
        let len = build_response(0, None, &non_local, &mut out).unwrap();
        assert_eq!(
            ingest_mdns_response(&out[..len], 10, &mut cache),
            Err(NetError::Invalid)
        );

        let len = build_response(77, None, &answer, &mut out).unwrap();
        assert_eq!(
            ingest_mdns_response(&out[..len], 10, &mut cache),
            Err(NetError::Invalid)
        );
    }

    #[test]
    fn response_builder_rejects_too_many_records_and_bad_types() {
        let record = DnsRecord {
            name: name("example.com"),
            rr_type: DNS_TYPE_A,
            class: DNS_CLASS_IN,
            ttl: 60,
            data: DnsRecordData::A(Ipv4Addr::new([192, 0, 2, 1])),
        };
        let mut out = [0u8; 1024];
        let too_many = [record; MAX_DNS_RECORDS + 1];
        assert_eq!(
            build_response(1, None, &too_many, &mut out),
            Err(NetError::TooLarge)
        );
        let mismatched = DnsRecord {
            rr_type: DNS_TYPE_AAAA,
            ..record
        };
        assert_eq!(
            build_response(1, None, &[mismatched], &mut out),
            Err(NetError::Invalid)
        );
    }
}
