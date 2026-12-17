//! Strict parser for optional service TOML manifests.

use crate::ids::{
    Capability, CapabilityList, InstanceMode, ServiceClass, ServiceDefinition, ServiceId,
    ServiceIdList, ServiceOrigin, Version, parse_trigger, trigger,
};
use crate::{MAX_MANIFEST_BYTES, MAX_MANIFEST_LINES, ServiceError};

const MAX_LINE_BYTES: usize = 256;
const MAX_ARRAY_ITEMS: usize = 16;

const SEEN_ID: u16 = 1 << 0;
const SEEN_VERSION: u16 = 1 << 1;
const SEEN_CLASS: u16 = 1 << 2;
const SEEN_TRIGGERS: u16 = 1 << 3;
const SEEN_REQUIRES: u16 = 1 << 4;
const SEEN_WANTS: u16 = 1 << 5;
const SEEN_CAPABILITIES: u16 = 1 << 6;
const SEEN_AUTOSTART: u16 = 1 << 7;
const SEEN_INSTANCE: u16 = 1 << 8;

/// Parses an optional signed-official service manifest.
pub fn parse_manifest(input: &str) -> Result<ServiceDefinition, ServiceError> {
    parse_manifest_with_origin(input, ServiceOrigin::SignedOfficial)
}

/// Parses a service manifest with a caller-trusted origin.
///
/// Origin is never read from manifest text. The loader supplies it after
/// package or built-in provenance has been checked.
pub fn parse_manifest_with_origin(
    input: &str,
    origin: ServiceOrigin,
) -> Result<ServiceDefinition, ServiceError> {
    if input.is_empty() || input.len() > MAX_MANIFEST_BYTES || input.contains('\0') {
        return Err(ServiceError::InvalidManifest);
    }

    let mut id: Option<ServiceId> = None;
    let mut version: Option<Version> = None;
    let mut class: Option<ServiceClass> = None;
    let mut triggers: Option<u16> = None;
    let mut requires = ServiceIdList::empty();
    let mut wants = ServiceIdList::empty();
    let mut capabilities = CapabilityList::empty();
    let mut autostart: Option<bool> = None;
    let mut instance: Option<InstanceMode> = None;
    let mut seen = 0u16;
    let mut line_count = 0usize;

    for raw_line in input.split('\n') {
        line_count += 1;
        if line_count > MAX_MANIFEST_LINES {
            return Err(ServiceError::InvalidManifest);
        }
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.len() > MAX_LINE_BYTES {
            return Err(ServiceError::InvalidManifest);
        }
        let line = strip_comment(line)?.trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = split_assignment(line)?;
        let bit = match key {
            "id" => SEEN_ID,
            "version" => SEEN_VERSION,
            "class" => SEEN_CLASS,
            "triggers" => SEEN_TRIGGERS,
            "requires" => SEEN_REQUIRES,
            "wants" => SEEN_WANTS,
            "capabilities" => SEEN_CAPABILITIES,
            "autostart" => SEEN_AUTOSTART,
            "instance" => SEEN_INSTANCE,
            _ => return Err(ServiceError::InvalidManifest),
        };
        if seen & bit != 0 {
            return Err(ServiceError::InvalidManifest);
        }
        seen |= bit;

        match key {
            "id" => id = Some(ServiceId::parse(parse_quoted(value)?)?),
            "version" => version = Some(Version::parse(parse_quoted(value)?)?),
            "class" => {
                class = Some(match parse_quoted(value)? {
                    "critical" => ServiceClass::BuiltinCritical,
                    "optional" => ServiceClass::OptionalSystem,
                    "session" => ServiceClass::UserSession,
                    _ => return Err(ServiceError::InvalidManifest),
                });
            }
            "triggers" => {
                let mut bits = 0u16;
                let mut items = [""; MAX_ARRAY_ITEMS];
                let count = parse_array(value, &mut items)?;
                if count == 0 {
                    return Err(ServiceError::InvalidManifest);
                }
                for item in &items[..count] {
                    let bit = parse_trigger(item).ok_or(ServiceError::InvalidManifest)?;
                    if bits & bit != 0 {
                        return Err(ServiceError::InvalidManifest);
                    }
                    bits |= bit;
                }
                triggers = Some(bits);
            }
            "requires" => parse_dependency_array(value, &mut requires)?,
            "wants" => parse_dependency_array(value, &mut wants)?,
            "capabilities" => parse_capability_array(value, &mut capabilities)?,
            "autostart" => {
                autostart = Some(match value {
                    "true" => true,
                    "false" => false,
                    _ => return Err(ServiceError::InvalidManifest),
                });
            }
            "instance" => {
                instance = Some(match parse_quoted(value)? {
                    "single" => InstanceMode::SingleSystem,
                    "per-session" => InstanceMode::PerUserSession,
                    _ => return Err(ServiceError::InvalidManifest),
                });
            }
            _ => return Err(ServiceError::InvalidManifest),
        }
    }

    if seen & (SEEN_ID | SEEN_VERSION | SEEN_CLASS) != (SEEN_ID | SEEN_VERSION | SEEN_CLASS) {
        return Err(ServiceError::InvalidManifest);
    }
    let mut definition = ServiceDefinition::new(
        id.ok_or(ServiceError::InvalidManifest)?,
        version.ok_or(ServiceError::InvalidManifest)?,
        class.ok_or(ServiceError::InvalidManifest)?,
        origin,
    );
    if let Some(bits) = triggers {
        definition.triggers = bits;
    }
    if let Some(mode) = instance {
        definition.instance = mode;
    }
    definition.requires = requires;
    definition.wants = wants;
    definition.capabilities = capabilities;
    definition.autostart = match autostart {
        Some(value) => value,
        None => matches!(definition.class, ServiceClass::BuiltinCritical),
    };
    validate_definition(&definition)?;
    Ok(definition)
}

pub(crate) fn validate_definition(definition: &ServiceDefinition) -> Result<(), ServiceError> {
    if definition.triggers == 0 || definition.triggers & !trigger::ALL != 0 {
        return Err(ServiceError::InvalidTrigger);
    }
    match definition.class {
        ServiceClass::UserSession => {
            if definition.instance != InstanceMode::PerUserSession
                || !definition.has_trigger(trigger::USER_SESSION)
            {
                return Err(ServiceError::InvalidTrigger);
            }
            for dependency in definition.requires.iter() {
                if *dependency == definition.id {
                    return Err(ServiceError::DependencyCycle);
                }
            }
        }
        ServiceClass::BuiltinCritical => {
            if definition.instance != InstanceMode::SingleSystem
                || !definition.has_trigger(trigger::BOOT)
                || !definition.autostart
            {
                return Err(ServiceError::InvalidTrigger);
            }
        }
        ServiceClass::OptionalSystem => {
            if definition.instance != InstanceMode::SingleSystem
                || definition.has_trigger(trigger::USER_SESSION)
            {
                return Err(ServiceError::InvalidTrigger);
            }
            if definition.autostart && !definition.has_trigger(trigger::BOOT) {
                return Err(ServiceError::InvalidTrigger);
            }
        }
    }
    for dependency in definition.requires.iter() {
        if definition.wants.iter().any(|other| other == dependency) {
            return Err(ServiceError::DuplicateDependency);
        }
    }
    Ok(())
}

fn strip_comment(line: &str) -> Result<&str, ServiceError> {
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'"' {
            in_quotes = !in_quotes;
        } else if byte == b'#' && !in_quotes {
            return Ok(&line[..index]);
        } else if byte == b'\\' && in_quotes {
            return Err(ServiceError::InvalidManifest);
        }
        index += 1;
    }
    if in_quotes {
        return Err(ServiceError::InvalidManifest);
    }
    Ok(line)
}

fn split_assignment(line: &str) -> Result<(&str, &str), ServiceError> {
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    let mut position = None;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'"' {
            in_quotes = !in_quotes;
        } else if *byte == b'=' && !in_quotes {
            if position.is_some() {
                return Err(ServiceError::InvalidManifest);
            }
            position = Some(index);
        }
    }
    if in_quotes {
        return Err(ServiceError::InvalidManifest);
    }
    let position = position.ok_or(ServiceError::InvalidManifest)?;
    let key = line[..position].trim();
    let value = line[position + 1..].trim();
    if key.is_empty() || value.is_empty() {
        return Err(ServiceError::InvalidManifest);
    }
    Ok((key, value))
}

fn parse_quoted(value: &str) -> Result<&str, ServiceError> {
    let bytes = value.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'"' || bytes[bytes.len() - 1] != b'"' {
        return Err(ServiceError::InvalidManifest);
    }
    let inner = &value[1..value.len() - 1];
    for byte in inner.bytes() {
        if !(0x20..=0x7e).contains(&byte) || byte == b'"' || byte == b'\\' || byte == b'#' {
            return Err(ServiceError::InvalidManifest);
        }
    }
    Ok(inner)
}

fn parse_array<'a>(
    value: &'a str,
    out: &mut [&'a str; MAX_ARRAY_ITEMS],
) -> Result<usize, ServiceError> {
    let trimmed = value.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return Err(ServiceError::InvalidManifest);
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Ok(0);
    }
    let bytes = inner.as_bytes();
    let mut count = 0usize;
    let mut item_start = 0usize;
    let mut in_quotes = false;
    let mut index = 0usize;
    while index <= bytes.len() {
        if index == bytes.len() || (bytes[index] == b',' && !in_quotes) {
            let item = inner[item_start..index].trim();
            if item.is_empty() || count >= MAX_ARRAY_ITEMS {
                return Err(ServiceError::InvalidManifest);
            }
            out[count] = parse_quoted(item)?;
            count += 1;
            item_start = index + 1;
        } else if bytes[index] == b'"' {
            in_quotes = !in_quotes;
        } else if bytes[index] == b'#' || (bytes[index] == b'\\' && in_quotes) {
            return Err(ServiceError::InvalidManifest);
        }
        index += 1;
    }
    if in_quotes {
        return Err(ServiceError::InvalidManifest);
    }
    Ok(count)
}

fn parse_dependency_array(value: &str, list: &mut ServiceIdList) -> Result<(), ServiceError> {
    let mut items = [""; MAX_ARRAY_ITEMS];
    let count = parse_array(value, &mut items)?;
    for item in &items[..count] {
        list.push(ServiceId::parse(item)?)?;
    }
    Ok(())
}

fn parse_capability_array(value: &str, list: &mut CapabilityList) -> Result<(), ServiceError> {
    let mut items = [""; MAX_ARRAY_ITEMS];
    let count = parse_array(value, &mut items)?;
    for item in &items[..count] {
        let capability = Capability::parse(item).ok_or(ServiceError::UndeclaredCapability)?;
        list.push(capability)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    const VALID: &str = "# example\nid = \"org.nova.example\"\nversion = \"1.2.3\"\nclass = \"optional\"\ntriggers = [\"boot\", \"on-demand\"]\nrequires = [\"org.nova.storage\"]\nwants = [\"org.nova.audio\"]\ncapabilities = [\"network-client\", \"settings-read\"]\nautostart = true\ninstance = \"single\"\n";

    #[test]
    fn parses_a_valid_manifest() {
        let definition = parse_manifest(VALID).expect("valid manifest");
        assert_eq!(definition.id.as_str(), "org.nova.example");
        assert_eq!(definition.version, Version::new(1, 2, 3));
        assert_eq!(definition.class, ServiceClass::OptionalSystem);
        assert_eq!(definition.origin, ServiceOrigin::SignedOfficial);
        assert!(definition.has_trigger(trigger::BOOT));
        assert!(definition.has_trigger(trigger::ON_DEMAND));
        assert!(definition.autostart);
        assert_eq!(definition.requires.len(), 1);
        assert_eq!(definition.wants.len(), 1);
        assert!(definition.capabilities.contains(Capability::NetworkClient));
        assert!(definition.capabilities.contains(Capability::SettingsRead));
    }

    #[test]
    fn origin_comes_from_the_loader_not_the_manifest() {
        let definition =
            parse_manifest_with_origin(VALID, ServiceOrigin::ThirdParty).expect("manifest");
        assert_eq!(definition.origin, ServiceOrigin::ThirdParty);
    }

    #[test]
    fn rejects_malformed_and_incomplete_inputs() {
        let cases = [
            "",
            "id = \"org.nova.example\"",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"weird\"\n",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"optional\"\nextra = \"no\"\n",
            "id = \"org.nova.example\"\nid = \"org.nova.other\"\nversion = \"1.0.0\"\nclass = \"optional\"\n",
            "id = org.nova.example\nversion = \"1.0.0\"\nclass = \"optional\"\n",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"optional\"\ntriggers = []\n",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"optional\"\ntriggers = [\"boot\", \"boot\"]\n",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"optional\"\nautostart = maybe\n",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"session\"\ntriggers = [\"boot\"]\n",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"critical\"\ntriggers = [\"on-demand\"]\n",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"optional\"\nrequires = [\"org.nova.a\"]\nwants = [\"org.nova.a\"]\n",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"optional\"\nrequires = [\"org.nova.a\",]\n",
            "id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"optional\"\ncapabilities = [\"root\"]\n",
        ];
        for case in cases {
            assert!(
                parse_manifest(case).is_err(),
                "case should be rejected: {case:?}"
            );
        }
    }

    #[test]
    fn rejects_overlong_and_unknown_constructs() {
        let long = "a".repeat(MAX_MANIFEST_BYTES + 1);
        assert_eq!(parse_manifest(&long), Err(ServiceError::InvalidManifest));
        let mut lines =
            String::from("id = \"org.nova.example\"\nversion = \"1.0.0\"\nclass = \"optional\"\n");
        for _ in 0..MAX_MANIFEST_LINES {
            lines.push_str("# comment\n");
        }
        assert_eq!(parse_manifest(&lines), Err(ServiceError::InvalidManifest));
    }

    #[test]
    fn session_service_defaults_and_validation() {
        let manifest = "id = \"org.nova.session-app\"\nversion = \"0.1.0\"\nclass = \"session\"\n";
        let definition = parse_manifest(manifest).expect("session manifest");
        assert_eq!(definition.instance, InstanceMode::PerUserSession);
        assert!(definition.has_trigger(trigger::USER_SESSION));
        assert!(!definition.autostart);
    }
}
