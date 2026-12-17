//! Installation profiles, component dependencies and driver choices.

use crate::InstallError;

/// Number of installable components.
pub const MAX_COMPONENTS: usize = 15;
/// Number of profiles, including Custom.
pub const PROFILE_COUNT: usize = 9;

/// Installable component identities. `bit()` is stable and used in fixed masks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Component {
    Startup,
    ServiceManager,
    Storage,
    Security,
    DeviceManager,
    Network,
    Audio,
    Accessibility,
    Settings,
    Files,
    PackageManager,
    SystemMonitor,
    Help,
    Terminal,
    DeveloperTools,
}

impl Component {
    /// Components in stable bit order.
    pub const ALL: [Component; MAX_COMPONENTS] = [
        Self::Startup,
        Self::ServiceManager,
        Self::Storage,
        Self::Security,
        Self::DeviceManager,
        Self::Network,
        Self::Audio,
        Self::Accessibility,
        Self::Settings,
        Self::Files,
        Self::PackageManager,
        Self::SystemMonitor,
        Self::Help,
        Self::Terminal,
        Self::DeveloperTools,
    ];

    /// Stable bit for `mask`.
    pub const fn bit(self) -> u64 {
        1u64 << (self as u32)
    }

    /// Component index.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Component name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Startup => "Startup experience",
            Self::ServiceManager => "Service manager",
            Self::Storage => "Storage service and NovaFS",
            Self::Security => "Security and accounts policy",
            Self::DeviceManager => "Device manager",
            Self::Network => "Network service",
            Self::Audio => "Audio service",
            Self::Accessibility => "Accessibility services",
            Self::Settings => "Settings and configuration",
            Self::Files => "Files utility",
            Self::PackageManager => "Package Manager",
            Self::SystemMonitor => "System Monitor",
            Self::Help => "Offline Help",
            Self::Terminal => "Terminal",
            Self::DeveloperTools => "Developer tools",
        }
    }
}

/// Protected core components. These cannot be deselected by any profile.
pub const CORE_MASK: u64 = Component::Startup.bit()
    | Component::ServiceManager.bit()
    | Component::Storage.bit()
    | Component::Security.bit()
    | Component::DeviceManager.bit()
    | Component::Settings.bit();

/// Metadata for one component.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ComponentInfo {
    pub component: Component,
    pub name: &'static str,
    pub description: &'static str,
    pub estimated_bytes: u64,
    pub requires: u64,
}

impl ComponentInfo {
    /// True when the component belongs to the protected core.
    pub const fn is_core(&self) -> bool {
        (CORE_MASK & self.component.bit()) != 0
    }
}

/// Returns metadata for a component.
pub const fn component_info(component: Component) -> ComponentInfo {
    let requires = match component {
        Component::Startup => Component::ServiceManager.bit(),
        Component::ServiceManager => 0,
        Component::Storage => Component::DeviceManager.bit(),
        Component::Security => Component::ServiceManager.bit(),
        Component::DeviceManager => Component::ServiceManager.bit(),
        Component::Network => Component::DeviceManager.bit() | Component::Security.bit(),
        Component::Audio => Component::DeviceManager.bit(),
        Component::Accessibility => Component::ServiceManager.bit(),
        Component::Settings => 0,
        Component::Files => Component::Storage.bit() | Component::Settings.bit(),
        Component::PackageManager => Component::Storage.bit() | Component::Security.bit(),
        Component::SystemMonitor => Component::ServiceManager.bit() | Component::Settings.bit(),
        Component::Help => Component::Settings.bit(),
        Component::Terminal => Component::ServiceManager.bit(),
        Component::DeveloperTools => Component::PackageManager.bit() | Component::Terminal.bit(),
    };
    ComponentInfo {
        component,
        name: component.name(),
        description: component_description(component),
        estimated_bytes: estimated_bytes(component),
        requires,
    }
}

const fn component_description(component: Component) -> &'static str {
    match component {
        Component::Startup => "Graphical startup, progress and recovery screens",
        Component::ServiceManager => "Signed service lifecycle, health and recovery",
        Component::Storage => "Native NovaFS storage service and file operations",
        Component::Security => "Accounts, permissions and local security policy",
        Component::DeviceManager => "Device discovery, matching and driver lifecycle",
        Component::Network => "Wired networking, DHCP/DNS and firewall policy",
        Component::Audio => "HDA audio routing, mixing and startup chime",
        Component::Accessibility => "Screen reader, keyboard access and captions",
        Component::Settings => "Typed layered settings backend and utility",
        Component::Files => "File manager for storage and removable volumes",
        Component::PackageManager => "Signed package installation and rollback",
        Component::SystemMonitor => "System, service and hardware information",
        Component::Help => "Offline help and shortcut reference",
        Component::Terminal => "NOVA command-line utility",
        Component::DeveloperTools => "Host format and developer utilities",
    }
}

const fn estimated_bytes(component: Component) -> u64 {
    match component {
        Component::Startup => 2 * 1024 * 1024,
        Component::ServiceManager => 3 * 1024 * 1024,
        Component::Storage => 8 * 1024 * 1024,
        Component::Security => 4 * 1024 * 1024,
        Component::DeviceManager => 4 * 1024 * 1024,
        Component::Network => 6 * 1024 * 1024,
        Component::Audio => 4 * 1024 * 1024,
        Component::Accessibility => 6 * 1024 * 1024,
        Component::Settings => 4 * 1024 * 1024,
        Component::Files => 5 * 1024 * 1024,
        Component::PackageManager => 5 * 1024 * 1024,
        Component::SystemMonitor => 3 * 1024 * 1024,
        Component::Help => 2 * 1024 * 1024,
        Component::Terminal => 2 * 1024 * 1024,
        Component::DeveloperTools => 8 * 1024 * 1024,
    }
}

/// Installation profile selected in the installer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Everyday,
    Gaming,
    School,
    Work,
    Creative,
    Development,
    Privacy,
    Accessibility,
    Custom,
}

impl Profile {
    /// All profiles in menu order.
    pub const ALL: [Profile; PROFILE_COUNT] = [
        Self::Everyday,
        Self::Gaming,
        Self::School,
        Self::Work,
        Self::Creative,
        Self::Development,
        Self::Privacy,
        Self::Accessibility,
        Self::Custom,
    ];

    /// Profile name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Everyday => "Everyday",
            Self::Gaming => "Gaming",
            Self::School => "School",
            Self::Work => "Work",
            Self::Creative => "Creative",
            Self::Development => "Development",
            Self::Privacy => "Privacy",
            Self::Accessibility => "Accessibility",
            Self::Custom => "Custom",
        }
    }
}

/// Human-readable profile description. Profiles are reversible configuration
/// bundles; they never silently add third-party software.
pub const fn profile_description(profile: Profile) -> &'static str {
    match profile {
        Profile::Everyday => "Balanced core system with Terminal, Files, settings and audio.",
        Profile::Gaming => "Core system with networking, audio and system monitoring.",
        Profile::School => "Core system with Files, Help and accessibility tools.",
        Profile::Work => "Core system with Files, Package Manager and networking.",
        Profile::Creative => "Core system with Files, audio and package management.",
        Profile::Development => "Core system plus Terminal, Package Manager and developer tools.",
        Profile::Privacy => "Core system with local-only defaults and no telemetry.",
        Profile::Accessibility => "Core system plus accessibility services and tools.",
        Profile::Custom => "Choose optional components; protected core stays installed.",
    }
}

const BASE_MASK: u64 = CORE_MASK
    | Component::Accessibility.bit()
    | Component::Audio.bit()
    | Component::Files.bit()
    | Component::PackageManager.bit()
    | Component::SystemMonitor.bit()
    | Component::Help.bit()
    | Component::Terminal.bit();

/// Returns the default component bitmask for a profile.
pub const fn profile_components(profile: Profile) -> u64 {
    match profile {
        Profile::Everyday => BASE_MASK | Component::Network.bit(),
        Profile::Gaming => BASE_MASK | Component::Network.bit() | Component::Audio.bit(),
        Profile::School => BASE_MASK,
        Profile::Work => BASE_MASK | Component::Network.bit(),
        Profile::Creative => BASE_MASK | Component::Audio.bit(),
        Profile::Development => {
            BASE_MASK | Component::Network.bit() | Component::DeveloperTools.bit()
        }
        Profile::Privacy => {
            CORE_MASK
                | Component::Accessibility.bit()
                | Component::Files.bit()
                | Component::Help.bit()
        }
        Profile::Accessibility => BASE_MASK | Component::Accessibility.bit(),
        Profile::Custom => CORE_MASK,
    }
}

/// Returns all component bits required directly or transitively by `mask`.
const fn with_dependencies(mut mask: u64) -> u64 {
    // The dependency graph is acyclic and at most three levels deep, so a
    // fixed number of passes reaches the closure without allocation.
    let mut pass = 0;
    while pass < MAX_COMPONENTS {
        let mut needed = 0u64;
        let mut index = 0;
        while index < MAX_COMPONENTS {
            let component = Component::ALL[index];
            if (mask & component.bit()) != 0 {
                needed |= component_info(component).requires;
            }
            index += 1;
        }
        let next = mask | needed;
        if next == mask {
            return mask;
        }
        mask = next;
        pass += 1;
    }
    mask
}

/// Mutable component selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    mask: u64,
}

impl Selection {
    /// Empty selection (invalid until core components are added).
    pub const fn empty() -> Self {
        Self { mask: 0 }
    }

    /// Selection for one profile.
    pub const fn for_profile(profile: Profile) -> Self {
        Self {
            mask: profile_components(profile),
        }
    }

    /// Raw component mask.
    pub const fn mask(&self) -> u64 {
        self.mask
    }

    /// True when the component is selected.
    pub const fn contains(&self, component: Component) -> bool {
        (self.mask & component.bit()) != 0
    }

    /// Selects a component. Dependencies are not added automatically; call
    /// [`Self::resolve_dependencies`] or validate afterwards.
    pub fn select(&mut self, component: Component) {
        self.mask |= component.bit();
    }

    /// Attempts to deselect a component. Protected core components fail.
    pub fn deselect(&mut self, component: Component) -> Result<(), InstallError> {
        if (CORE_MASK & component.bit()) != 0 {
            return Err(InstallError::CoreComponent);
        }
        self.mask &= !component.bit();
        Ok(())
    }

    /// Adds all transitive dependencies of selected components.
    pub fn resolve_dependencies(&mut self) {
        self.mask = with_dependencies(self.mask);
    }

    /// Estimated total install size in bytes.
    pub fn total_bytes(&self) -> u64 {
        let mut total = 0u64;
        for component in Component::ALL {
            if self.contains(component) {
                total = total.saturating_add(component_info(component).estimated_bytes);
            }
        }
        total
    }

    /// Count of selected components.
    pub fn count(&self) -> usize {
        Component::ALL
            .iter()
            .filter(|component| self.contains(**component))
            .count()
    }
}

/// Validates a selection: all core components, dependencies and valid bits.
pub fn validate_selection(selection: &Selection) -> Result<(), InstallError> {
    if selection.mask & !((1u64 << MAX_COMPONENTS) - 1) != 0 {
        return Err(InstallError::InvalidArgument);
    }
    if selection.mask & CORE_MASK != CORE_MASK {
        return Err(InstallError::CoreComponent);
    }
    for component in Component::ALL {
        if selection.contains(component)
            && selection.mask & component_info(component).requires
                != component_info(component).requires
        {
            return Err(InstallError::MissingDependency);
        }
    }
    Ok(())
}

/// Driver selection policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverChoice {
    /// Install validated drivers matching detected hardware.
    ValidatedAuto,
    /// Include signed experimental drivers opted in by the user.
    ExperimentalOptIn,
    /// Hardware has no usable driver and installation cannot use it.
    Unsupported,
}

/// Validates a driver choice against detected support and explicit opt-in.
pub const fn validate_driver_choice(
    choice: DriverChoice,
    hardware_supported: bool,
    experimental_opted_in: bool,
) -> Result<(), InstallError> {
    match choice {
        DriverChoice::ValidatedAuto => {
            if hardware_supported {
                Ok(())
            } else {
                Err(InstallError::Unsupported)
            }
        }
        DriverChoice::ExperimentalOptIn => {
            if hardware_supported && experimental_opted_in {
                Ok(())
            } else if !experimental_opted_in {
                Err(InstallError::InvalidArgument)
            } else {
                Err(InstallError::Unsupported)
            }
        }
        DriverChoice::Unsupported => Err(InstallError::Unsupported),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_validates_and_contains_core() {
        for profile in Profile::ALL {
            let mut selection = Selection::for_profile(profile);
            selection.resolve_dependencies();
            assert_eq!(validate_selection(&selection), Ok(()), "{}", profile.name());
            assert!(selection.mask() & CORE_MASK == CORE_MASK);
            assert!(!selection.mask() & !((1u64 << MAX_COMPONENTS) - 1) != 0);
            assert!(selection.total_bytes() > 0);
            assert!(!profile_description(profile).is_empty());
        }
    }

    #[test]
    fn core_components_cannot_be_deselected() {
        let mut selection = Selection::for_profile(Profile::Everyday);
        for component in Component::ALL {
            if (CORE_MASK & component.bit()) != 0 {
                assert_eq!(
                    selection.deselect(component),
                    Err(InstallError::CoreComponent)
                );
                assert!(selection.contains(component));
            }
        }
    }

    #[test]
    fn missing_dependencies_are_rejected_then_resolved() {
        let mut selection = Selection::for_profile(Profile::Custom);
        assert_eq!(validate_selection(&selection), Ok(()));
        selection.select(Component::DeveloperTools);
        assert_eq!(
            validate_selection(&selection),
            Err(InstallError::MissingDependency)
        );
        selection.resolve_dependencies();
        assert_eq!(validate_selection(&selection), Ok(()));
        assert!(selection.contains(Component::Terminal));
        assert!(selection.contains(Component::PackageManager));
    }

    #[test]
    fn deselecting_a_dependency_breaks_validation() {
        let mut selection = Selection::for_profile(Profile::Development);
        selection.deselect(Component::Terminal).unwrap();
        assert_eq!(
            validate_selection(&selection),
            Err(InstallError::MissingDependency)
        );
        selection.resolve_dependencies();
        assert!(selection.contains(Component::Terminal));
        selection.deselect(Component::Network).unwrap();
        assert_eq!(validate_selection(&selection), Ok(()));
    }

    #[test]
    fn custom_starts_with_only_core() {
        let selection = Selection::for_profile(Profile::Custom);
        assert_eq!(selection.mask(), CORE_MASK);
        assert_eq!(validate_selection(&selection), Ok(()));
        assert!(!selection.contains(Component::DeveloperTools));
        assert_eq!(selection.count(), 6);
    }

    #[test]
    fn invalid_high_bits_are_rejected() {
        let selection = Selection { mask: u64::MAX };
        assert_eq!(
            validate_selection(&selection),
            Err(InstallError::InvalidArgument)
        );
    }

    #[test]
    fn driver_choice_requires_support_and_opt_in() {
        assert_eq!(
            validate_driver_choice(DriverChoice::ValidatedAuto, true, false),
            Ok(())
        );
        assert_eq!(
            validate_driver_choice(DriverChoice::ValidatedAuto, false, false),
            Err(InstallError::Unsupported)
        );
        assert_eq!(
            validate_driver_choice(DriverChoice::ExperimentalOptIn, true, false),
            Err(InstallError::InvalidArgument)
        );
        assert_eq!(
            validate_driver_choice(DriverChoice::ExperimentalOptIn, true, true),
            Ok(())
        );
        assert_eq!(
            validate_driver_choice(DriverChoice::ExperimentalOptIn, false, true),
            Err(InstallError::Unsupported)
        );
        assert_eq!(
            validate_driver_choice(DriverChoice::Unsupported, true, true),
            Err(InstallError::Unsupported)
        );
    }
}
