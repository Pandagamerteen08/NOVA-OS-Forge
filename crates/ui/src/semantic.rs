//! Deterministic semantic accessibility tree with focus traversal and traps.

use crate::UiError;
use crate::geometry::{Point, Rect};

/// Maximum number of semantic nodes in one tree.
pub const MAX_SEMANTIC_NODES: usize = 32;

pub const ACTION_FOCUS: u16 = 1 << 0;
pub const ACTION_ACTIVATE: u16 = 1 << 1;
pub const ACTION_SET_VALUE: u16 = 1 << 2;
pub const ACTION_SCROLL: u16 = 1 << 3;
pub const ACTION_CLOSE: u16 = 1 << 4;

pub const STATE_DISABLED: u16 = 1 << 0;
pub const STATE_FOCUSED: u16 = 1 << 1;
pub const STATE_SELECTED: u16 = 1 << 2;
pub const STATE_CHECKED: u16 = 1 << 3;
pub const STATE_EXPANDED: u16 = 1 << 4;
pub const STATE_REQUIRED: u16 = 1 << 5;
pub const STATE_INVALID: u16 = 1 << 6;
pub const STATE_READ_ONLY: u16 = 1 << 7;

/// Bounded state flags for one semantic node.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NodeState(pub u16);

impl NodeState {
    pub const EMPTY: Self = Self(0);
    pub const fn contains(self, flag: u16) -> bool {
        self.0 & flag == flag
    }

    pub fn set(&mut self, flag: u16, enabled: bool) {
        if enabled {
            self.0 |= flag;
        } else {
            self.0 &= !flag;
        }
    }
}

/// Semantic role exposed to accessibility clients.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Window,
    Dialog,
    Panel,
    Heading,
    Label,
    Button,
    List,
    ListItem,
    TextField,
    Checkbox,
    Progress,
    Status,
    Image,
}

impl Role {
    pub const fn is_focusable(self) -> bool {
        matches!(
            self,
            Self::Button | Self::ListItem | Self::TextField | Self::Checkbox
        )
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Dialog => "dialog",
            Self::Panel => "panel",
            Self::Heading => "heading",
            Self::Label => "label",
            Self::Button => "button",
            Self::List => "list",
            Self::ListItem => "listitem",
            Self::TextField => "textfield",
            Self::Checkbox => "checkbox",
            Self::Progress => "progress",
            Self::Status => "status",
            Self::Image => "image",
        }
    }
}

/// One node in the semantic tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SemanticNode {
    pub id: u16,
    pub parent: Option<u16>,
    pub role: Role,
    pub name: &'static str,
    pub description: &'static str,
    pub value: Option<&'static str>,
    pub state: NodeState,
    pub actions: u16,
    pub bounds: Rect,
}

impl SemanticNode {
    pub const EMPTY: Self = Self {
        id: 0,
        parent: None,
        role: Role::Panel,
        name: "",
        description: "",
        value: None,
        state: NodeState::EMPTY,
        actions: 0,
        bounds: Rect::empty(),
    };

    pub const fn is_disabled(&self) -> bool {
        self.state.contains(STATE_DISABLED)
    }
}

/// Deterministic focus order for the current tree and dialog state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TabOrder {
    pub entries: [u16; MAX_SEMANTIC_NODES],
    pub len: usize,
}

impl TabOrder {
    const fn empty() -> Self {
        Self {
            entries: [0; MAX_SEMANTIC_NODES],
            len: 0,
        }
    }

    pub fn as_slice(&self) -> &[u16] {
        &self.entries[..self.len]
    }
}

/// Snapshot of the accessibility state for a screen-reader service.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccessibilitySnapshot {
    pub focused: Option<u16>,
    pub dialog_root: Option<u16>,
    pub node_count: usize,
    pub tab_order: TabOrder,
}

/// Fixed-capacity semantic tree with deterministic keyboard focus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SemanticTree {
    nodes: [SemanticNode; MAX_SEMANTIC_NODES],
    len: usize,
    focused: Option<u16>,
    dialog_root: Option<u16>,
    dialog_return_focus: Option<u16>,
}

impl Default for SemanticTree {
    fn default() -> Self {
        Self::new()
    }
}

impl SemanticTree {
    pub const fn new() -> Self {
        Self {
            nodes: [SemanticNode::EMPTY; MAX_SEMANTIC_NODES],
            len: 0,
            focused: None,
            dialog_root: None,
            dialog_return_focus: None,
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn focused(&self) -> Option<u16> {
        self.focused
    }

    pub const fn dialog_root(&self) -> Option<u16> {
        self.dialog_root
    }

    /// Adds a node with sequential ID and a parent that already exists.
    pub fn add_node(
        &mut self,
        parent: Option<u16>,
        role: Role,
        name: &'static str,
        description: &'static str,
        bounds: Rect,
        actions: u16,
    ) -> Result<u16, UiError> {
        if self.len >= MAX_SEMANTIC_NODES {
            return Err(UiError::Capacity);
        }
        if let Some(parent_id) = parent
            && usize::from(parent_id) >= self.len
        {
            return Err(UiError::NotFound);
        }
        let id = u16::try_from(self.len).map_err(|_| UiError::Capacity)?;
        self.nodes[self.len] = SemanticNode {
            id,
            parent,
            role,
            name,
            description,
            value: None,
            state: NodeState::EMPTY,
            actions,
            bounds,
        };
        self.len += 1;
        Ok(id)
    }

    pub fn node(&self, id: u16) -> Option<&SemanticNode> {
        self.nodes
            .get(usize::from(id))
            .filter(|_| usize::from(id) < self.len)
    }

    pub fn node_mut(&mut self, id: u16) -> Option<&mut SemanticNode> {
        self.nodes
            .get_mut(usize::from(id))
            .filter(|_| usize::from(id) < self.len)
    }

    pub fn set_state(&mut self, id: u16, flag: u16, enabled: bool) -> Result<(), UiError> {
        let node = self.node_mut(id).ok_or(UiError::NotFound)?;
        node.state.set(flag, enabled);
        Ok(())
    }

    pub fn set_value(&mut self, id: u16, value: Option<&'static str>) -> Result<(), UiError> {
        let node = self.node_mut(id).ok_or(UiError::NotFound)?;
        node.value = value;
        Ok(())
    }

    pub fn set_bounds(&mut self, id: u16, bounds: Rect) -> Result<(), UiError> {
        let node = self.node_mut(id).ok_or(UiError::NotFound)?;
        node.bounds = bounds;
        Ok(())
    }

    fn collect_subtree(
        &self,
        id: u16,
        order: &mut TabOrder,
        include_disabled: bool,
    ) -> Result<(), UiError> {
        let node = self.node(id).ok_or(UiError::NotFound)?;
        let eligible = node.role.is_focusable() && (include_disabled || !node.is_disabled());
        if eligible {
            if order.len >= MAX_SEMANTIC_NODES {
                return Err(UiError::Capacity);
            }
            order.entries[order.len] = id;
            order.len += 1;
        }
        for child_id in 0..self.len {
            let child_id = child_id as u16;
            if self.nodes[child_id as usize].parent == Some(id) {
                self.collect_subtree(child_id, order, include_disabled)?;
            }
        }
        Ok(())
    }

    fn all_roots_focusable(&self, include_disabled: bool) -> Result<TabOrder, UiError> {
        let mut order = TabOrder::empty();
        for id in 0..self.len {
            let id = id as u16;
            if self.nodes[id as usize].parent.is_none() {
                if self.dialog_root == Some(id) {
                    continue;
                }
                self.collect_subtree(id, &mut order, include_disabled)?;
            }
        }
        Ok(order)
    }

    fn focus_candidates(&self) -> Result<TabOrder, UiError> {
        if let Some(dialog_root) = self.dialog_root {
            let mut order = TabOrder::empty();
            self.collect_subtree(dialog_root, &mut order, false)?;
            Ok(order)
        } else {
            self.all_roots_focusable(false)
        }
    }

    fn is_descendant_of(&self, node_id: u16, ancestor: u16) -> bool {
        let mut current = Some(node_id);
        while let Some(id) = current {
            if id == ancestor {
                return true;
            }
            current = self.node(id).and_then(|node| node.parent);
        }
        false
    }

    /// Returns focusable nodes in deterministic depth-first order. A modal
    /// dialog limits the order to its own subtree.
    pub fn focus_order(&self) -> Result<TabOrder, UiError> {
        self.focus_candidates()
    }

    /// Focuses a node. Disabled nodes, non-focusable roles and nodes outside a
    /// modal dialog are rejected.
    pub fn set_focus(&mut self, id: u16) -> Result<(), UiError> {
        let node = *self.node(id).ok_or(UiError::NotFound)?;
        if node.is_disabled() {
            return Err(UiError::Disabled);
        }
        if !node.role.is_focusable() {
            return Err(UiError::NotFocusable);
        }
        if let Some(dialog_root) = self.dialog_root
            && !self.is_descendant_of(id, dialog_root)
        {
            return Err(UiError::FocusTrapped);
        }
        self.focused = Some(id);
        Ok(())
    }

    fn apply_focus(&mut self, next: Option<u16>) {
        self.focused = next;
        for id in 0..self.len {
            let focused = self.focused == Some(id as u16);
            self.nodes[id].state.set(STATE_FOCUSED, focused);
        }
    }

    /// Moves focus to the next focusable node with wraparound.
    pub fn focus_next(&mut self) -> Result<Option<u16>, UiError> {
        let order = self.focus_candidates()?;
        if order.len == 0 {
            self.apply_focus(None);
            return Ok(None);
        }
        let next = match self.focused {
            Some(current) => match order.as_slice().iter().position(|&id| id == current) {
                Some(index) => order.entries[(index + 1) % order.len],
                None => order.entries[0],
            },
            None => order.entries[0],
        };
        self.apply_focus(Some(next));
        Ok(Some(next))
    }

    /// Moves focus to the previous focusable node with wraparound.
    pub fn focus_previous(&mut self) -> Result<Option<u16>, UiError> {
        let order = self.focus_candidates()?;
        if order.len == 0 {
            self.apply_focus(None);
            return Ok(None);
        }
        let previous = match self.focused {
            Some(current) => match order.as_slice().iter().position(|&id| id == current) {
                Some(index) => order.entries[(index + order.len - 1) % order.len],
                None => order.entries[order.len - 1],
            },
            None => order.entries[order.len - 1],
        };
        self.apply_focus(Some(previous));
        Ok(Some(previous))
    }

    /// Opens a modal dialog, saves focus and focuses its first control.
    pub fn open_dialog(&mut self, dialog_id: u16) -> Result<Option<u16>, UiError> {
        let node = *self.node(dialog_id).ok_or(UiError::NotFound)?;
        if node.role != Role::Dialog {
            return Err(UiError::InvalidArgument);
        }
        if self.dialog_root.is_some() {
            return Err(UiError::InvalidArgument);
        }
        self.dialog_return_focus = self.focused;
        self.dialog_root = Some(dialog_id);
        let order = self.focus_candidates()?;
        let first = order.as_slice().first().copied();
        self.apply_focus(first);
        Ok(first)
    }

    /// Closes the modal dialog and restores prior focus when possible.
    pub fn close_dialog(&mut self) -> Result<Option<u16>, UiError> {
        if self.dialog_root.is_none() {
            return Err(UiError::NoDialog);
        }
        self.dialog_root = None;
        let previous = self.dialog_return_focus.take();
        let restored = previous.filter(|&id| {
            self.node(id)
                .is_some_and(|node| node.role.is_focusable() && !node.is_disabled())
        });
        let next = if restored.is_some() {
            restored
        } else {
            self.all_roots_focusable(false)?.as_slice().first().copied()
        };
        self.apply_focus(next);
        Ok(next)
    }

    /// Activates the focused node when it exposes the activate action.
    pub fn activate(&self, id: u16) -> Result<(), UiError> {
        let node = self.node(id).ok_or(UiError::NotFound)?;
        if node.is_disabled() {
            return Err(UiError::Disabled);
        }
        if self.focused != Some(id) || !node.role.is_focusable() {
            return Err(UiError::NotFocusable);
        }
        if node.actions & ACTION_ACTIVATE == 0 {
            return Err(UiError::InvalidArgument);
        }
        Ok(())
    }

    /// Performs an accessibility action on a node.
    pub fn perform_action(&mut self, id: u16, action: u16) -> Result<(), UiError> {
        let node = *self.node(id).ok_or(UiError::NotFound)?;
        if node.is_disabled() {
            return Err(UiError::Disabled);
        }
        if node.actions & action == 0 {
            return Err(UiError::InvalidArgument);
        }
        if action & ACTION_FOCUS != 0 {
            self.set_focus(id)
        } else {
            self.activate(id)
        }
    }

    /// Returns the topmost focusable node under a pointer position.
    pub fn hit_test(&self, point: Point) -> Option<u16> {
        for id in (0..self.len).rev() {
            let node = &self.nodes[id];
            if node.role.is_focusable() && !node.is_disabled() && node.bounds.contains(point) {
                return Some(id as u16);
            }
        }
        None
    }

    pub fn snapshot(&self) -> Result<AccessibilitySnapshot, UiError> {
        Ok(AccessibilitySnapshot {
            focused: self.focused,
            dialog_root: self.dialog_root,
            node_count: self.len,
            tab_order: self.focus_order()?,
        })
    }

    /// Checks basic internal invariants for tests and diagnostics.
    pub fn check_integrity(&self) -> Result<(), UiError> {
        for (index, node) in self.nodes.iter().take(self.len).enumerate() {
            if usize::from(node.id) != index {
                return Err(UiError::InvalidArgument);
            }
            if let Some(parent) = node.parent
                && (usize::from(parent) >= index)
            {
                return Err(UiError::InvalidArgument);
            }
        }
        if let Some(focused) = self.focused {
            let node = self.node(focused).ok_or(UiError::InvalidArgument)?;
            if !node.role.is_focusable() || node.is_disabled() {
                return Err(UiError::InvalidArgument);
            }
        }
        Ok(())
    }

    /// Exports a compact UTF-8 text snapshot into a caller buffer.
    pub fn export_text(&self, out: &mut [u8]) -> Result<usize, UiError> {
        let mut writer = TextWriter { out, len: 0 };
        for index in 0..self.len {
            let node = &self.nodes[index];
            writer.write_decimal(u32::from(node.id))?;
            writer.write(b":")?;
            writer.write(node.role.name().as_bytes())?;
            writer.write(b" name=\"")?;
            writer.write(node.name.as_bytes())?;
            writer.write(b"\"")?;
            if !node.description.is_empty() {
                writer.write(b" description=\"")?;
                writer.write(node.description.as_bytes())?;
                writer.write(b"\"")?;
            }
            if let Some(value) = node.value {
                writer.write(b" value=\"")?;
                writer.write(value.as_bytes())?;
                writer.write(b"\"")?;
            }
            if self.focused == Some(node.id) {
                writer.write(b" focused")?;
            }
            if node.is_disabled() {
                writer.write(b" disabled")?;
            }
            if node.state.contains(STATE_SELECTED) {
                writer.write(b" selected")?;
            }
            if node.state.contains(STATE_CHECKED) {
                writer.write(b" checked")?;
            }
            if self.dialog_root == Some(node.id) {
                writer.write(b" modal")?;
            }
            writer.write(b"\n")?;
        }
        Ok(writer.len)
    }
}

struct TextWriter<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl TextWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), UiError> {
        let end = self
            .len
            .checked_add(bytes.len())
            .ok_or(UiError::BufferTooSmall)?;
        if end > self.out.len() {
            return Err(UiError::BufferTooSmall);
        }
        self.out[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }

    fn write_decimal(&mut self, mut value: u32) -> Result<(), UiError> {
        let mut digits = [0u8; 10];
        let mut index = digits.len();
        if value == 0 {
            index -= 1;
            digits[index] = b'0';
        } else {
            while value > 0 && index > 0 {
                index -= 1;
                digits[index] = b'0' + (value % 10) as u8;
                value /= 10;
            }
        }
        self.write(&digits[index..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree_with_controls() -> (SemanticTree, u16, u16, u16, u16) {
        let mut tree = SemanticTree::new();
        let window = tree
            .add_node(
                None,
                Role::Window,
                "NOVA OS",
                "",
                Rect::new(0, 0, 800, 600),
                0,
            )
            .unwrap();
        let heading = tree
            .add_node(
                Some(window),
                Role::Heading,
                "Welcome",
                "",
                Rect::new(10, 10, 200, 30),
                0,
            )
            .unwrap();
        let name = tree
            .add_node(
                Some(window),
                Role::TextField,
                "Name",
                "",
                Rect::new(10, 50, 200, 30),
                ACTION_FOCUS | ACTION_SET_VALUE,
            )
            .unwrap();
        let cancel = tree
            .add_node(
                Some(window),
                Role::Button,
                "Cancel",
                "",
                Rect::new(10, 90, 100, 30),
                ACTION_FOCUS | ACTION_ACTIVATE,
            )
            .unwrap();
        let next = tree
            .add_node(
                Some(window),
                Role::Button,
                "Next",
                "",
                Rect::new(120, 90, 100, 30),
                ACTION_FOCUS | ACTION_ACTIVATE,
            )
            .unwrap();
        let _ = heading;
        (tree, window, name, cancel, next)
    }

    #[test]
    fn focus_traversal_is_deterministic_and_skips_non_focusable_nodes() {
        let (mut tree, _, name, cancel, next) = tree_with_controls();
        assert_eq!(tree.focus_next(), Ok(Some(name)));
        assert_eq!(tree.focus_next(), Ok(Some(cancel)));
        assert_eq!(tree.focus_next(), Ok(Some(next)));
        assert_eq!(tree.focus_next(), Ok(Some(name)));
        assert_eq!(tree.focus_previous(), Ok(Some(next)));
        assert_eq!(tree.focused(), Some(next));
        assert!(tree.node(next).unwrap().state.contains(STATE_FOCUSED));
        assert!(!tree.node(name).unwrap().state.contains(STATE_FOCUSED));
        assert_eq!(tree.check_integrity(), Ok(()));
    }

    #[test]
    fn disabled_nodes_are_skipped_and_reject_focus() {
        let (mut tree, _, name, cancel, next) = tree_with_controls();
        tree.set_state(cancel, STATE_DISABLED, true).unwrap();
        assert_eq!(tree.set_focus(cancel), Err(UiError::Disabled));
        assert_eq!(tree.focus_next(), Ok(Some(name)));
        assert_eq!(tree.focus_next(), Ok(Some(next)));
        assert_eq!(tree.focus_previous(), Ok(Some(name)));
        assert_eq!(tree.activate(cancel), Err(UiError::Disabled));
    }

    #[test]
    fn activation_requires_focus_and_the_activate_action() {
        let (mut tree, _, name, _cancel, next) = tree_with_controls();
        assert_eq!(tree.activate(next), Err(UiError::NotFocusable));
        tree.set_focus(next).unwrap();
        assert_eq!(tree.activate(next), Ok(()));
        tree.set_focus(name).unwrap();
        assert_eq!(tree.activate(name), Err(UiError::InvalidArgument));
    }

    #[test]
    fn modal_dialog_traps_focus_and_restores_it_on_close() {
        let (mut tree, window, name, cancel, next) = tree_with_controls();
        tree.set_focus(name).unwrap();
        let dialog = tree
            .add_node(
                Some(window),
                Role::Dialog,
                "Confirm",
                "This action removes the volume.",
                Rect::new(100, 100, 300, 150),
                0,
            )
            .unwrap();
        let dialog_cancel = tree
            .add_node(
                Some(dialog),
                Role::Button,
                "Keep",
                "",
                Rect::new(120, 200, 80, 30),
                ACTION_FOCUS | ACTION_ACTIVATE,
            )
            .unwrap();
        let dialog_confirm = tree
            .add_node(
                Some(dialog),
                Role::Button,
                "Remove",
                "",
                Rect::new(220, 200, 80, 30),
                ACTION_FOCUS | ACTION_ACTIVATE,
            )
            .unwrap();

        assert_eq!(tree.open_dialog(dialog), Ok(Some(dialog_cancel)));
        assert_eq!(tree.focused(), Some(dialog_cancel));
        assert_eq!(tree.set_focus(name), Err(UiError::FocusTrapped));
        assert_eq!(tree.set_focus(cancel), Err(UiError::FocusTrapped));
        assert_eq!(tree.focus_next(), Ok(Some(dialog_confirm)));
        assert_eq!(tree.focus_next(), Ok(Some(dialog_cancel)));
        assert_eq!(tree.focus_previous(), Ok(Some(dialog_confirm)));
        assert_eq!(
            tree.focus_order().unwrap().as_slice(),
            &[dialog_cancel, dialog_confirm]
        );

        assert_eq!(tree.close_dialog(), Ok(Some(name)));
        assert_eq!(tree.focused(), Some(name));
        assert_eq!(tree.focus_next(), Ok(Some(cancel)));
        assert_eq!(tree.focus_next(), Ok(Some(next)));
    }

    #[test]
    fn dialog_requires_the_dialog_role_and_only_one_is_open() {
        let (mut tree, window, _, _, _) = tree_with_controls();
        assert_eq!(tree.open_dialog(window), Err(UiError::InvalidArgument));
        assert_eq!(tree.close_dialog(), Err(UiError::NoDialog));
        let dialog = tree
            .add_node(
                Some(window),
                Role::Dialog,
                "Info",
                "",
                Rect::new(0, 0, 10, 10),
                0,
            )
            .unwrap();
        assert_eq!(tree.open_dialog(dialog), Ok(None));
        assert_eq!(tree.open_dialog(dialog), Err(UiError::InvalidArgument));
        assert!(tree.close_dialog().is_ok());
    }

    #[test]
    fn pointer_hit_test_returns_topmost_focusable_control() {
        let (tree, _, name, cancel, _next) = tree_with_controls();
        assert_eq!(tree.hit_test(Point::new(15, 55)), Some(name));
        assert_eq!(tree.hit_test(Point::new(50, 100)), Some(cancel));
        assert_eq!(tree.hit_test(Point::new(500, 500)), None);
    }

    #[test]
    fn semantic_export_contains_role_names_and_states() {
        let (mut tree, _, name, _cancel, _next) = tree_with_controls();
        tree.set_focus(name).unwrap();
        tree.set_value(name, Some("Ada")).unwrap();
        tree.set_state(name, STATE_REQUIRED, true).unwrap();
        let mut buffer = [0u8; 512];
        let written = tree.export_text(&mut buffer).unwrap();
        let text = core::str::from_utf8(&buffer[..written]).unwrap();
        assert!(text.contains("0:window name=\"NOVA OS\""));
        assert!(text.contains("2:textfield name=\"Name\" value=\"Ada\" focused"));
        assert!(text.contains("3:button name=\"Cancel\""));
        let mut tiny = [0u8; 8];
        assert_eq!(tree.export_text(&mut tiny), Err(UiError::BufferTooSmall));
    }

    #[test]
    fn capacity_and_missing_parent_are_reported() {
        let mut tree = SemanticTree::new();
        assert_eq!(
            tree.add_node(Some(0), Role::Label, "bad", "", Rect::empty(), 0),
            Err(UiError::NotFound)
        );
        for index in 0..MAX_SEMANTIC_NODES {
            let id = tree
                .add_node(None, Role::Label, "label", "", Rect::empty(), 0)
                .unwrap();
            assert_eq!(usize::from(id), index);
        }
        assert_eq!(
            tree.add_node(None, Role::Label, "overflow", "", Rect::empty(), 0),
            Err(UiError::Capacity)
        );
    }

    #[test]
    fn non_focusable_role_reports_not_focusable() {
        let (mut tree, window, _, _, _) = tree_with_controls();
        assert_eq!(tree.set_focus(window), Err(UiError::NotFocusable));
    }
}
