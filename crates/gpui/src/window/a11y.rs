//! Accessibility support, provided by [AccessKit][accesskit].
//!
//! For a guide to making your app accessible, see the
//! [Accessibility chapter](https://gpui.rs/docs/app/accessibility/) of the GPUI
//! documentation.
//!
//! ## Architecture
//!
//! ```text
//!                              ┌────────────────────────────────┐   ┌─────────────────────┐
//!                           ┌─▶│ AccessKit Adapter (MacOS)      │◀─▶│ MacOS System APIs   │
//!                           │  └────────────────────────────────┘   └─────────────────────┘
//!                           │
//! ┌──────┐   ┌───────────┐  │  ┌────────────────────────────────┐   ┌─────────────────────┐
//! │ GPUI │◀─▶│ AccessKit │◀─┼─▶│ AccessKit Adapter (Windows)    │◀─▶│ Windows System APIs │
//! └──────┘   └───────────┘  │  └────────────────────────────────┘   └─────────────────────┘
//!                           │
//!                           │  ┌────────────────────────────────┐   ┌─────────────────────┐
//!                           └─▶│ AccessKit Adapter (Linux)      │◀─▶│ dbus                │
//!                              └────────────────────────────────┘   └─────────────────────┘
//! ```
//!
//! In order for GPUI apps to be usable for people using assistive technology,
//! we must do a few things:
//! - Inform the system when the UI changes meaningfully. This includes:
//!   - Reporting new/removed/changed UI elements
//!   - *Not* reporting irrelevant UI changes, e.g. an invisible `div()` being
//!     added.
//!   - Reporting the appearance and capabilities of each UI element. For example:
//!     - What does this piece of text say?
//!     - How far along is this progress bar?
//!     - Can this node be focused?
//!     - Can this node have a value directly assigned? (e.g. a slider)
//! - Allowing the system to interact with the UI by dispatching actions to
//!   nodes. Note that AccessKit has its own [`Action`] type, which is not the
//!   [`crate::Action`] trait.
//! - Activate and deactivate accessibility features when requested by the
//!   system.
//!
//! Activating and deactivating at the right time is trivial, so I won't go into
//! detail here. The other two are almost orthogonal in implementation.
//!
//! The [`A11y`] struct in this module builds the tree. The finished nodes and the
//! action listeners live in the frame's records.
//!
//! ### Reporting UI changes
//!
//! Every frame, we offer a [`TreeUpdate`] to the platform-specific adapter, which
//! takes it while it is active. A [`TreeUpdate`] is a representation of a subset of the UI tree.
//! When the adapter receives the update, it diffs it against the previous
//! update, and calls platform-specific APIs to inform screen readers about the
//! changes. Nodes may have been created, destroyed, or updated.
//!
//! Each node has an ID, and this ID *should* be stable across frames. If a
//! node's ID changes, then, from AccessKit's point of view, it is a different
//! node.
//!
//! We derive the node ID from the [`GlobalElementId`] in
//! [`GlobalElementId::accesskit_node_id`]. Nodes without [`GlobalElementId`]s
//! cannot produce an AccessKit [`NodeId`], and so are not included in the
//! accessibility tree. We try to warn when using accessibility APIs on
//! [`div()`] without setting an ID.
//!
//! This all happens in [`Drawable::prepaint`]. The [`A11y`] struct maintains a
//! stack of nodes during prepainting, which we can use to calculate the
//! [`NodeId`]s, and record parent-child relationships. Once all [`Element`]s in
//! a frame have been prepainted, we send the resulting [`TreeUpdate`] object to
//! the adapter and the screen reader can announce the changes.
//!
//! The adapter keeps the nodes it was given, so [`A11y::adapter_update`] only sends those
//! that were prepainted since the last update that it took. A removed or moved node needs
//! nothing more: the nodes that had it and have it as a child are among them. After each
//! activation the adapter starts over with an empty window and gets the whole tree.
//!
//! #### Cached views
//!
//! A finished node belongs to the [`FrameRecord`] it was prepainted in, like a
//! hitbox does. When a cached view is reused, its record keeps the nodes.
//! [`A11y::reuse_records`] checks that they are still right and reserves their ids, and
//! [`A11y::attach_reused`] connects them to the node that is open around the view. The
//! adapter has the nodes of a reused record already. The [`TreeUpdate`] is collected from
//! the other records at the end of the frame.
//!
//! #### Synthetic children
//!
//! Additionally, some nodes can register "synthetic children" using
//! [`Element::a11y_synthetic_children`]. Normally, one accesskit node is pushed
//! for every [`Element`] with a role and id. However, sometimes a single
//! element may want to produce many accesskit nodes. These extra nodes are
//! referred to as "synthetic children" of the element providing a non-default
//! [`Element::a11y_synthetic_children`] implementation.
//!
//! The user is provided a builder-style API using [`A11ySubtreeBuilder`], which
//! allows them to create push nodes that are children of the current node, as
//! well as modify the current node itself.
//!
//! GPUI calls this callback *after* prepainting (and just before popping the
//! corresponding element), since this step may need prepaint information to be
//! available. In the future, we may want to add prepaint information more
//! generally to [`Element::write_a11y_info`], but for now that's not necessary.
//!
//! ### Responding to actions
//!
//! On adapter creation, we provide a callback to the adapter, which can be used
//! to dispatch actions. This callback forwards to the [`A11yListener`]s of the
//! frame's records, which are action handlers for a [`NodeId`].
//!
//! They are added in:
//! - [`Window::on_a11y_action`], which is called by:
//! - [`Interactivity::paint`], which is called by:
//! - [`StatefulInteractiveElement::on_a11y_action`], which is a public-facing API
//!
//! They live as long as the record that was painting when they were added.
//!
//! [`NodeId`]: accesskit::NodeId
//! [`FrameRecord`]: super::frame_records::FrameRecord

pub(crate) mod debug;

#[cfg(debug_assertions)]
use crate::EntityId;
use crate::window::frame_records::{FrameRecordId, FrameRecords};
use crate::{App, Bounds, ContentMask, FocusId, HitboxId, Pixels, SharedString, Window};
#[cfg(doc)]
use crate::{Drawable, Element, GlobalElementId, Interactivity, StatefulInteractiveElement, div};
use accesskit::{Action, NodeId, TreeUpdate};
#[cfg(debug_assertions)]
use gpui_util::collections::FxHashMap;
use gpui_util::collections::FxHashSet;
use smallvec::SmallVec;
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// The fixed AccessKit node ID used for the root of every window's a11y tree.
pub(crate) const ROOT_NODE_ID: NodeId = NodeId(0);

/// A listener for an accessibility action on a specific node. It is shared so that it can
/// change the window while it runs.
pub(crate) type A11yActionListener =
    Rc<RefCell<dyn FnMut(Option<&accesskit::ActionData>, &mut Window, &mut App)>>;

/// A listener with the node and the action it is for.
#[cfg_attr(
    target_family = "wasm",
    expect(dead_code, reason = "the web platform doesn't request actions")
)]
pub(crate) struct A11yListener {
    pub(crate) node_id: NodeId,
    pub(crate) action: Action,
    pub(crate) listener: A11yActionListener,
}

/// A node with what is needed to perform the actions requested on it.
pub(crate) struct A11yNode {
    pub(crate) id: NodeId,
    node: accesskit::Node,
    /// Where the node's element is. `None` for the root and for synthetic children.
    pub(crate) placement: Option<NodePlacement>,
    /// The hitbox of the node's element, if it has one.
    pub(crate) hitbox: Option<HitboxId>,
    pub(crate) focus_id: Option<FocusId>,
    #[cfg(debug_assertions)]
    info: Option<debug::NodeDebugInfo>,
}

impl A11yNode {
    fn new(id: NodeId, node: accesskit::Node) -> Self {
        Self {
            id,
            node,
            placement: None,
            hitbox: None,
            focus_id: None,
            #[cfg(debug_assertions)]
            info: None,
        }
    }

    /// The part of the node's element that isn't clipped, if there is one.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn visible_bounds(&self) -> Option<Bounds<Pixels>> {
        self.placement
            .map(|placement| placement.bounds.intersect(&placement.content_mask.bounds))
            .filter(|bounds| !bounds.is_empty())
    }
}

/// The bounds of an element and the content mask it was prepainted under.
#[cfg_attr(
    target_family = "wasm",
    expect(dead_code, reason = "the web platform doesn't request actions")
)]
#[derive(Clone, Copy)]
pub(crate) struct NodePlacement {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) content_mask: ContentMask<Pixels>,
}

/// What prepainting a record added to the accessibility tree. Records nested in it keep
/// their own.
#[derive(Default)]
pub(crate) struct PrepaintedA11y {
    pub(crate) nodes: Vec<A11yNode>,
    /// The nodes of this record and the records nested in it whose parent is outside of it.
    outer_children: SmallVec<[NodeId; 1]>,
    /// The focused node, if it is in this record or a nested one.
    focus: Option<NodeId>,
    /// The active descendant, if it is in this record or a nested one.
    active_descendant: Option<NodeId>,
    /// The focus of the window when the record was prepainted.
    window_focus: Option<FocusId>,
    /// Whether the record can't be reused, because the focus moved while it was prepainted or
    /// a node was left out. The node's id was taken by another part of the window, which may
    /// not have it in the next frame.
    single_use: bool,
    pub(crate) listeners: Vec<A11yListener>,
    /// The frame in which the record was prepainted.
    pub(super) frame: u64,
}

impl PrepaintedA11y {
    pub(super) fn is_empty(&self) -> bool {
        let Self {
            nodes,
            outer_children,
            focus,
            active_descendant,
            window_focus: _,
            single_use,
            listeners,
            frame: _,
        } = self;
        nodes.is_empty()
            && outer_children.is_empty()
            && focus.is_none()
            && active_descendant.is_none()
            && !single_use
            && listeners.is_empty()
    }
}

/// What painting a record added for the nodes of the accessibility tree.
#[derive(Default)]
pub(crate) struct PaintedA11y {
    /// Nodes whose element is painted, with its mouse listeners. Invisible elements and their
    /// descendants have hitboxes, but no mouse listeners.
    pub(crate) nodes: Vec<NodeId>,
    pub(crate) listeners: Vec<A11yListener>,
}

impl PaintedA11y {
    pub(super) fn is_empty(&self) -> bool {
        let Self { nodes, listeners } = self;
        nodes.is_empty() && listeners.is_empty()
    }
}

/// Where the output of a record starts in the output of the frame.
#[derive(Default)]
pub(super) struct A11yRecordStart {
    nodes: usize,
    painted_nodes: usize,
    listeners: usize,
    parent_child_count: usize,
    focus: Option<NodeId>,
    active_descendant: Option<NodeId>,
    rejected_nodes: usize,
    window_focus: Option<FocusId>,
}

const BUFFER_SHRINK_DIVISOR: usize = 4;
const BUFFER_SHRINK_FRAMES: u32 = 64;
const MAX_IDLE_BUFFER_BYTES: usize = 16 * 1024;

#[derive(Debug, Default)]
struct BufferRetention {
    low_usage_frames: u32,
    peak_low_len: usize,
}

impl BufferRetention {
    fn shrink_target(&mut self, used: usize, capacity: usize, elem_size: usize) -> Option<usize> {
        let allocated_bytes = capacity.saturating_mul(elem_size);
        if allocated_bytes > MAX_IDLE_BUFFER_BYTES && used <= capacity / BUFFER_SHRINK_DIVISOR {
            self.peak_low_len = self.peak_low_len.max(used);
            self.low_usage_frames += 1;
            if self.low_usage_frames >= BUFFER_SHRINK_FRAMES {
                let target = self.peak_low_len.saturating_mul(2);
                self.low_usage_frames = 0;
                self.peak_low_len = 0;
                return (target < capacity).then_some(target);
            }
        } else {
            self.low_usage_frames = 0;
            self.peak_low_len = 0;
        }
        None
    }
}

fn shrink_vec<T>(vec: &mut Vec<T>, retention: &mut BufferRetention, used: usize) {
    debug_assert!(vec.is_empty());
    if let Some(target) = retention.shrink_target(used, vec.capacity(), size_of::<T>()) {
        vec.shrink_to(target);
    }
}

fn shrink_set<K, S>(
    set: &mut std::collections::HashSet<K, S>,
    retention: &mut BufferRetention,
    used: usize,
) where
    K: Eq + Hash,
    S: std::hash::BuildHasher,
{
    debug_assert!(set.is_empty());
    if let Some(target) = retention.shrink_target(used, set.capacity(), size_of::<K>()) {
        set.shrink_to(target);
    }
}

fn shrink_small_vec<A: smallvec::Array>(
    vec: &mut SmallVec<A>,
    retention: &mut BufferRetention,
    used: usize,
) {
    debug_assert!(vec.is_empty());
    if vec.spilled()
        && let Some(target) = retention.shrink_target(used, vec.capacity(), size_of::<A::Item>())
    {
        vec.shrink_to_fit();
        if target > vec.inline_size() {
            vec.reserve_exact(target);
        }
    }
}

#[derive(Default)]
struct A11yRetention {
    painted_nodes: BufferRetention,
    painted_nodes_peak: usize,
    listeners: BufferRetention,
    listeners_peak: usize,
}

#[derive(Default)]
struct A11yNodeBuilderRetention {
    ids_stack: BufferRetention,
    ids_stack_peak: usize,
    nodes_stack: BufferRetention,
    nodes_stack_peak: usize,
    finished_nodes: BufferRetention,
    finished_nodes_peak: usize,
    seen_ids: BufferRetention,
    transaction_ids: BufferRetention,
    transaction_ids_peak: usize,
}

/// Whether a11y features have been requested by the system. The adapter's callbacks change
/// it, on another thread on some platforms.
#[derive(Default)]
pub(crate) struct A11yActivation {
    active: AtomicBool,
    /// How often the adapter was activated. Each time it starts with a new tree.
    count: AtomicUsize,
}

impl A11yActivation {
    /// Must be called before the adapter gets the tree that it starts with.
    #[cfg(any(test, not(target_family = "wasm")))]
    pub(crate) fn activate(&self) {
        self.count.fetch_add(1, Ordering::SeqCst);
        self.active.store(true, Ordering::SeqCst);
    }

    #[cfg(any(test, not(target_family = "wasm")))]
    pub(crate) fn deactivate(&self) {
        self.active.store(false, Ordering::SeqCst);
    }
}

/// Which tree the adapter has.
#[derive(Clone, Copy)]
struct AdapterTree {
    /// The value of [`A11yActivation::count`] when it took the tree.
    activation: usize,
    /// The frame that the tree is from.
    frame: u64,
}

/// Per-window accessibility state.
///
/// Builds the AccessKit tree of each frame. The nodes, and what is needed to dispatch
/// incoming action requests back to the right elements, are kept in the frame's records.
pub(crate) struct A11y {
    /// Whether accessibility has been [forcibly disabled] for this window.
    ///
    /// [forcibly disabled]: crate::Application::new_inaccessible
    force_disabled: bool,
    /// Whether a11y features have been requested by the system.
    ///
    /// Updated by AccessKit using callbacks provided to the adapter. Can change
    /// halfway through a frame.
    activation: Arc<A11yActivation>,
    /// Whether a11y features are active for *this specific frame*.
    ///
    /// At the start of each frame, we load [`Self::activation`] (using
    /// [`Self::sync_active_flag`]) and use this to determine whether we
    /// should construct a [`TreeUpdate`] for this frame. It's important that
    /// this value is stable within a frame, because the builder API exposed by
    /// this type maintains a stack of nodes and each must be pushed and popped
    /// exactly once.
    ///
    /// At the end of the frame, we re-call [`Self::sync_active_flag`] to
    /// determine whether we should actually send the finished [`TreeUpdate`].
    active_this_frame: bool,
    /// The last tree that the adapter took.
    adapter_tree: Option<AdapterTree>,
    pub(crate) nodes: A11yNodeBuilder,
    /// The element that was last registered as focusable, which may not have a node.
    last_focusable: Option<(NodeId, FocusId)>,
    /// Whether the focus moved after a view was reused and before what it deferred was, so
    /// that the frame may report the wrong focus.
    focus_outdated: bool,
    /// The painted nodes and the listeners of the records being drawn.
    painted_nodes: Vec<NodeId>,
    listeners: Vec<A11yListener>,
    retention: A11yRetention,
    /// The window's title, used to label the root node so assistive
    /// technology can tell windows apart.
    window_title: Option<SharedString>,
    /// The focus id we most recently reported as having no accessibility node,
    /// used to log at most once per focus change rather than every frame.
    last_focus_without_node: Option<FocusId>,
    /// Retains the last tree update when debug capture is enabled (and, in debug
    /// builds, per-node provenance) so it can be dumped via
    /// [`crate::Window::debug_a11y_tree_json`].
    debug: debug::A11yDebug,
    capture_debug: bool,
    /// Maps a view's [`EntityId`] to its `Render` type name
    #[cfg(debug_assertions)]
    pub(crate) view_type_names: FxHashMap<EntityId, &'static str>,
}

/// State that a failed prepaint pass must restore before retrying.
pub(super) struct A11yCheckpoint {
    node_count: usize,
    listener_count: usize,
    parent_child_count: usize,
    stack_depth: usize,
    focus: Option<NodeId>,
    active_descendant: Option<NodeId>,
    transaction_id_count: usize,
}

impl A11y {
    pub(crate) fn new(
        activation: Arc<A11yActivation>,
        force_disabled: bool,
        window_title: Option<SharedString>,
    ) -> Self {
        Self {
            force_disabled,
            activation,
            active_this_frame: false,
            adapter_tree: None,
            nodes: A11yNodeBuilder::new(),
            last_focusable: None,
            focus_outdated: false,
            painted_nodes: Vec::new(),
            listeners: Vec::new(),
            retention: A11yRetention::default(),
            window_title,
            last_focus_without_node: None,
            debug: debug::A11yDebug::default(),
            capture_debug: debug::CAPTURE_BY_DEFAULT,
            #[cfg(debug_assertions)]
            view_type_names: FxHashMap::default(),
        }
    }

    /// Logs (once per focus change) that the focused element is not exposed to
    /// assistive technology because it has no accessibility node. When this
    /// happens, screen readers fall back to announcing the whole window instead
    /// of the focused element. The fix is to give the element both an
    /// `.id(...)` and a `.role(...)`.
    pub(crate) fn note_focus_without_node(&mut self, focus_id: FocusId, reason: &str) {
        if self.last_focus_without_node != Some(focus_id) {
            self.last_focus_without_node = Some(focus_id);
            log::info!(
                "a11y: focused element ({focus_id:?}) has no accessibility node \
                 ({reason}); assistive technology will announce the whole window \
                 instead. Give it both an `.id(...)` and a `.role(...)` to expose it."
            );
        }
    }

    /// Returns whether the title changed.
    pub(crate) fn set_window_title(&mut self, title: &str) -> bool {
        if self.window_title.as_deref() == Some(title) {
            return false;
        }
        self.window_title = Some(SharedString::new(title));
        true
    }

    /// Ensures that [`Self::is_active`] returns up to date information.
    ///
    /// See the docs for [`Self::activation`] and [`Self::active_this_frame`]
    /// for more commentary.
    pub(crate) fn sync_active_flag(&mut self) {
        self.active_this_frame = self.is_enabled() && self.activation.active.load(Ordering::SeqCst);
    }

    pub(crate) fn is_enabled(&self) -> bool {
        !self.force_disabled
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active_this_frame
    }

    pub(crate) fn push_node(
        &mut self,
        id: NodeId,
        node: accesskit::Node,
        bounds: Bounds<Pixels>,
        content_mask: ContentMask<Pixels>,
    ) -> bool {
        if !self.nodes.push(id, node) {
            return false;
        }
        if let Some(open) = self.nodes.open_node(id) {
            open.placement = Some(NodePlacement {
                bounds,
                content_mask,
            });
        }
        true
    }

    /// Records the hitbox of the element being prepainted if it has a node.
    pub(crate) fn set_hitbox_if_current(&mut self, node_id: NodeId, hitbox_id: HitboxId) {
        if let Some(node) = self.nodes.open_node(node_id) {
            node.hitbox = Some(hitbox_id);
        }
    }

    /// Records that the node's element is painted, with its mouse listeners.
    pub(crate) fn mark_hitbox_painted(&mut self, node_id: NodeId) {
        if self.nodes.has_node(node_id) {
            self.painted_nodes.push(node_id);
        }
    }

    pub(crate) fn set_focusable(&mut self, node_id: NodeId, focus_id: FocusId) {
        self.last_focusable = Some((node_id, focus_id));
        if let Some(node) = self.nodes.open_node(node_id) {
            node.focus_id = Some(focus_id);
        }
    }

    pub(crate) fn add_action_listener(
        &mut self,
        node_id: NodeId,
        action: Action,
        listener: A11yActionListener,
    ) {
        self.listeners.push(A11yListener {
            node_id,
            action,
            listener,
        });
    }

    /// Notes where the output of the record that begins now starts. Returns `None` when no
    /// tree is being built.
    pub(super) fn begin_record(&self, window_focus: Option<FocusId>) -> Option<A11yRecordStart> {
        self.is_active().then(|| A11yRecordStart {
            nodes: self.nodes.finished_nodes.len(),
            painted_nodes: self.painted_nodes.len(),
            listeners: self.listeners.len(),
            parent_child_count: self.nodes.current_child_count(),
            focus: self.nodes.focus,
            active_descendant: self.nodes.active_descendant,
            rejected_nodes: self.nodes.rejected_nodes,
            window_focus,
        })
    }

    /// Takes what was added since `start` by the record that was prepainted.
    pub(super) fn finish_prepaint(
        &mut self,
        start: A11yRecordStart,
        window_focus: Option<FocusId>,
    ) -> PrepaintedA11y {
        let nodes = &mut self.nodes;
        let retention = &mut nodes.retention;
        retention.finished_nodes_peak = retention
            .finished_nodes_peak
            .max(nodes.finished_nodes.len());
        self.retention.listeners_peak = self.retention.listeners_peak.max(self.listeners.len());
        PrepaintedA11y {
            nodes: nodes.finished_nodes.drain(start.nodes..).collect(),
            outer_children: nodes
                .nodes_stack
                .last()
                .map_or_else(SmallVec::new, |parent| {
                    SmallVec::from_slice(&parent.node.children()[start.parent_child_count..])
                }),
            focus: nodes.focus.filter(|_| nodes.focus != start.focus),
            active_descendant: nodes
                .active_descendant
                .filter(|_| nodes.active_descendant != start.active_descendant),
            window_focus,
            single_use: window_focus != start.window_focus
                || nodes.rejected_nodes != start.rejected_nodes,
            listeners: self.listeners.drain(start.listeners..).collect(),
            frame: 0,
        }
    }

    /// Takes what was added since `start` by the record that was painted.
    pub(super) fn finish_paint(&mut self, start: A11yRecordStart) -> PaintedA11y {
        self.retention.painted_nodes_peak = self
            .retention
            .painted_nodes_peak
            .max(self.painted_nodes.len());
        self.retention.listeners_peak = self.retention.listeners_peak.max(self.listeners.len());
        PaintedA11y {
            nodes: self.painted_nodes.drain(start.painted_nodes..).collect(),
            listeners: self.listeners.drain(start.listeners..).collect(),
        }
    }

    /// Whether a node around the element being prepainted is focused, which lets it set the
    /// active descendant. `None` when no tree is being built.
    pub(super) fn within_focused_node(&self) -> Option<bool> {
        self.is_active()
            .then(|| self.nodes.focus_contains_current())
    }

    /// Adds the nodes of `records` and the records nested in them to the frame, so that no
    /// other node can take their ids. Returns `false` and adds nothing if a full render could
    /// give the records other nodes.
    pub(super) fn reuse_records(
        &mut self,
        records: &FrameRecords,
        reused: &[FrameRecordId],
        window_focus: Option<FocusId>,
    ) -> bool {
        let nodes = &mut self.nodes;
        // Undo this like a transaction, so that it can also be a part of one.
        nodes.transaction_depth += 1;
        let start = nodes.transaction_ids.len();
        let reusable = reused.iter().all(|&record| {
            records.all_prepainted_a11y(record, &mut |prepainted| {
                !prepainted.single_use
                    && prepainted.window_focus == window_focus
                    && prepainted.nodes.iter().all(|node| nodes.insert_id(node.id))
            })
        });
        if !reusable {
            nodes.remove_ids(start);
        }
        nodes.end_transaction();
        reusable
    }

    /// Connects a reused record to the open node, as prepainting it again would.
    pub(super) fn attach_reused(
        &mut self,
        prepainted: &PrepaintedA11y,
        window_focus: Option<FocusId>,
    ) {
        if let Some(parent) = self.nodes.nodes_stack.last_mut() {
            for &child in &prepainted.outer_children {
                parent.node.push_child(child);
            }
        }
        if prepainted.window_focus != window_focus {
            self.focus_outdated = true;
            return;
        }
        if let Some(focus) = prepainted.focus {
            self.last_focus_without_node = None;
            self.nodes.set_focus(focus);
        }
        if let Some(active_descendant) = prepainted.active_descendant {
            self.nodes.set_active_descendant(active_descendant);
        }
    }

    /// Whether the last frame may have reported the wrong focus. Another frame corrects it.
    pub(super) fn take_focus_outdated(&mut self) -> bool {
        std::mem::take(&mut self.focus_outdated)
    }

    /// Whether the tree of a frame is being built, so that its nodes can still change.
    pub(super) fn is_building_tree(&self) -> bool {
        !self.nodes.ids_stack.is_empty()
    }

    pub(super) fn begin_transaction(&mut self) -> A11yCheckpoint {
        self.nodes.transaction_depth += 1;
        A11yCheckpoint {
            node_count: self.nodes.finished_nodes.len(),
            listener_count: self.listeners.len(),
            parent_child_count: self.nodes.current_child_count(),
            stack_depth: self.nodes.ids_stack.len(),
            focus: self.nodes.focus,
            active_descendant: self.nodes.active_descendant,
            transaction_id_count: self.nodes.transaction_ids.len(),
        }
    }

    pub(super) fn rollback(&mut self, checkpoint: A11yCheckpoint) {
        // Drawable pushes and pops in pairs. All new nodes, including
        // synthetic children, have been completed by the time prepaint returns.
        let nodes = &mut self.nodes;
        debug_assert_eq!(nodes.ids_stack.len(), checkpoint.stack_depth);
        nodes.finished_nodes.truncate(checkpoint.node_count);
        self.listeners.truncate(checkpoint.listener_count);
        nodes.remove_ids(checkpoint.transaction_id_count);

        // The nearest ancestor with a role (or the window root) is still
        // open. Keep the children it already had when the transaction began.
        if let Some(A11yNode { node: parent, .. }) = nodes.nodes_stack.last_mut()
            && parent.children().len() > checkpoint.parent_child_count
        {
            parent.set_children(parent.children()[..checkpoint.parent_child_count].to_vec());
        }

        nodes.focus = checkpoint.focus;
        nodes.active_descendant = checkpoint.active_descendant;
    }

    pub(super) fn end_transaction(&mut self) {
        self.nodes.end_transaction();
    }

    /// Report `node_id` as the currently-focused node, if it is present in the
    /// tree.
    ///
    /// Must only be called once per frame.
    pub(crate) fn set_focus(&mut self, node_id: NodeId) {
        // A focused node must have been registered as focusable just before.
        let focus_id = self
            .last_focusable
            .and_then(|(focusable, focus_id)| (focusable == node_id).then_some(focus_id));
        if focus_id.is_none() {
            if cfg!(debug_assertions) {
                panic!("set_focus called for a node that was not registered with set_focusable");
            } else {
                log::warn!(
                    "a11y: set_focus called for a node that was not registered with \
                     set_focusable ({node_id:?})"
                );
            }
        }
        if self.nodes.has_node(node_id) {
            // The focused element is properly exposed; reset the dedup so a
            // later focus on a node-less element logs again.
            self.last_focus_without_node = None;
            self.nodes.set_focus(node_id);
        } else {
            // The element registered a focus handle and an id, but never got a
            // node because it has no role.
            if let Some(focus_id) = focus_id {
                self.note_focus_without_node(focus_id, "it has an id but no role");
            }
        }
    }

    pub(crate) fn set_active_descendant(&mut self, node_id: NodeId) {
        // The active descendant must be a descendant of the focused container,
        // not the focused node itself.
        if self.nodes.node_is_focused(node_id) {
            if cfg!(debug_assertions) {
                panic!("set_active_descendant called on the focused node");
            } else {
                log::warn!("a11y: set_active_descendant called on the focused node ({node_id:?})");
            }
            return;
        }
        if self.nodes.has_node(node_id) && self.nodes.focus_is_ancestor_of_current() {
            self.nodes.set_active_descendant(node_id);
        }
    }

    /// Clear per-frame state and push the root node to start a new frame.
    ///
    /// `root_bounds` is the window's content area, in physical pixels like every other node.
    /// Without it, UI Automation reports the native window's rectangle, whose corners are on the
    /// frame. NVDA looks for a status bar at the bottom-left corner.
    pub(crate) fn begin_frame(&mut self, root_bounds: accesskit::Rect) {
        self.last_focusable = None;
        self.painted_nodes.clear();
        self.listeners.clear();
        let used_painted_nodes = std::mem::take(&mut self.retention.painted_nodes_peak);
        shrink_vec(
            &mut self.painted_nodes,
            &mut self.retention.painted_nodes,
            used_painted_nodes,
        );
        let used_listeners = std::mem::take(&mut self.retention.listeners_peak);
        shrink_vec(
            &mut self.listeners,
            &mut self.retention.listeners,
            used_listeners,
        );
        self.nodes.begin_frame(root_bounds);
    }

    /// Finalizes the tree and returns the focus to report. What was added outside of any view
    /// goes into the root of `records`.
    pub(super) fn end_frame(
        &mut self,
        records: &mut FrameRecords,
        frame: debug::FrameDebugInfo,
    ) -> NodeId {
        // A view may set the title while it renders, after the root node was pushed.
        if let Some(title) = &self.window_title
            && let Some(root) = self.nodes.nodes_stack.first_mut()
        {
            root.node.set_label(title.to_string());
        }
        let focus = self.nodes.close_root();
        let prepainted = self.finish_prepaint(A11yRecordStart::default(), None);
        records.set_prepainted_a11y(records.root(), prepainted);
        let painted = self.finish_paint(A11yRecordStart::default());
        records.set_painted_a11y(records.root(), painted);

        if self.capture_debug {
            self.debug.capture(
                &self.nodes.build_update(records, focus, None),
                self.nodes.focus,
                self.nodes.active_descendant,
                self.window_title.as_ref(),
                frame,
            );
        }
        #[cfg(debug_assertions)]
        if self.capture_debug {
            let mut node_info = FxHashMap::default();
            records.all_prepainted_a11y(records.root(), &mut |prepainted| {
                let nodes = prepainted.nodes.iter();
                node_info.extend(nodes.filter_map(|node| Some((node.id, node.info.clone()?))));
                true
            });
            self.debug.capture_node_info(node_info);
        }
        focus
    }

    /// Produces the [`TreeUpdate`] that brings the platform adapter to the finished tree. Must
    /// only be called when the adapter takes the update.
    pub(super) fn adapter_update(&mut self, records: &FrameRecords, focus: NodeId) -> TreeUpdate {
        let activation = self.activation.count.load(Ordering::SeqCst);
        let known = self
            .adapter_tree
            .filter(|tree| tree.activation == activation)
            .map(|tree| tree.frame);
        self.adapter_tree = Some(AdapterTree {
            activation,
            frame: records.frame(),
        });
        self.nodes.build_update(records, focus, known)
    }

    pub(crate) fn debug_capture_enabled(&self) -> bool {
        self.capture_debug
    }

    pub(crate) fn set_debug_capture(&mut self, enabled: bool) {
        self.capture_debug = enabled;
        if !enabled {
            self.debug = debug::A11yDebug::default();
        }
    }

    pub(crate) fn debug_tree_json(&self) -> Option<String> {
        self.debug.to_json()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Window {
    /// Returns the last accessibility tree captured for this window.
    pub fn last_a11y_tree_update(&self) -> Option<&TreeUpdate> {
        self.a11y.debug.last_tree_update.as_ref()
    }
}

/// What assistive technology can read from a node and do with it.
#[cfg(test)]
#[derive(Debug, PartialEq)]
pub(crate) struct A11yNodeSnapshot {
    pub(crate) id: NodeId,
    pub(crate) node: accesskit::Node,
    bounds: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
    /// Whether the node's element has a hitbox, and then whether it is painted.
    hitbox: Option<bool>,
    focus_id: Option<FocusId>,
    listeners: Vec<Action>,
}

#[cfg(test)]
impl Window {
    /// The focused node and all nodes of the last frame. `None` if it has no tree.
    pub(crate) fn a11y_snapshot(&self) -> Option<(NodeId, Vec<A11yNodeSnapshot>)> {
        let records = &self.rendered_frame.records;
        records.prepainted_a11y(records.root())?;
        let update = self.last_a11y_tree_update()?;
        let nodes = update.nodes.iter().map(|(id, node)| {
            let recorded = records.a11y_node(*id).unwrap();
            assert_eq!(recorded.node, *node);
            A11yNodeSnapshot {
                id: *id,
                node: node.clone(),
                bounds: recorded
                    .placement
                    .map(|placement| (placement.bounds, placement.content_mask.bounds)),
                hitbox: recorded.hitbox.map(|hitbox_id| {
                    assert!(records.find_recorded_hitbox(hitbox_id).is_some());
                    records.is_a11y_node_painted(*id)
                }),
                focus_id: recorded.focus_id,
                listeners: records
                    .a11y_listeners(*id)
                    .map(|listener| listener.action)
                    .collect(),
            }
        });
        Some((update.focus, nodes.collect()))
    }
}

/// Builder API for synthetic children. See the docs for
/// [`Element::a11y_synthetic_children`].
pub struct A11ySubtreeBuilder<'a> {
    parent_id: NodeId,
    nodes: &'a mut A11yNodeBuilder,
    /// Provenance of the real element whose `a11y_synthetic_children` is
    /// running.
    #[cfg(debug_assertions)]
    creator: debug::NodeCreator,
}

impl<'a> A11ySubtreeBuilder<'a> {
    pub(crate) fn new(parent_id: NodeId, nodes: &'a mut A11yNodeBuilder) -> Self {
        Self {
            parent_id,
            nodes,
            #[cfg(debug_assertions)]
            creator: debug::NodeCreator::default(),
        }
    }

    #[cfg(debug_assertions)]
    pub(crate) fn with_creator(mut self, creator: debug::NodeCreator) -> Self {
        self.creator = creator;
        self
    }

    /// Derive a [`NodeId`] for a synthetic child.
    ///
    /// The generated ID is based on the hash of `key`, as well as the parent's
    /// ID. This means that `key`s must be unique within the same
    /// [`Element::a11y_synthetic_children`] call, but may be duplicated across
    /// different calls.
    pub fn synthetic_node_id(&self, key: impl Hash) -> NodeId {
        let mut hasher = std::hash::DefaultHasher::default();
        self.parent_id.0.hash(&mut hasher);
        key.hash(&mut hasher);
        let hash = hasher.finish();
        NodeId(if hash == ROOT_NODE_ID.0 { 1 } else { hash })
    }

    /// Append a synthetic leaf node as a child of this element's node.
    ///
    /// Returns `false` if a node with this id is already present in the tree,
    /// in which case the node is discarded.
    pub fn push_child(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        let pushed = self.nodes.push_leaf(id, node);
        #[cfg(debug_assertions)]
        if pushed {
            self.nodes.record_node_info(
                id,
                debug::NodeDebugInfo {
                    synthetic: true,
                    view: self.creator.view,
                    element_id: self.creator.element_id.clone(),
                    source_location: self.creator.source_location,
                },
            );
        }
        pushed
    }

    /// A mutable reference to the parent node.
    pub fn parent_node(&mut self) -> &mut accesskit::Node {
        self.nodes
            .current_node_mut()
            .expect("A11ySubtreeBuilder exists only while its element's node is on the stack")
    }
}

pub(crate) struct A11yNodeBuilder {
    ids_stack: SmallVec<[NodeId; 16]>,
    nodes_stack: SmallVec<[A11yNode; 16]>,
    /// The nodes that were popped since the record being prepainted began, and before that in
    /// the records around it.
    finished_nodes: Vec<A11yNode>,
    seen_ids: FxHashSet<NodeId>,
    /// How many nodes were left out of the frame because their id was taken.
    rejected_nodes: usize,
    transaction_depth: usize,
    /// The ids added to [`Self::seen_ids`] since the outermost transaction began.
    transaction_ids: Vec<NodeId>,
    /// The node that GPUI considers focused. Note that this may be different to
    /// what is reported to accesskit - see [`Self::active_descendant`]
    focus: Option<NodeId>,
    /// If a node calls `.aria_active_descendant()`, AND an ancestor is focused,
    /// override it as the focused node. This supports the "active descendant"
    /// pattern, which allows a focused container to act as if a descendant is
    /// focused.
    active_descendant: Option<NodeId>,
    /// Deferred elements are prepainted with only the root on the stack. This
    /// records that the focused node contained the element which deferred them.
    pub(crate) focus_inherited: bool,
    retention: A11yNodeBuilderRetention,
}

impl A11yNodeBuilder {
    fn new() -> Self {
        Self {
            ids_stack: SmallVec::new(),
            nodes_stack: SmallVec::new(),
            finished_nodes: Vec::new(),
            seen_ids: FxHashSet::default(),
            rejected_nodes: 0,
            transaction_depth: 0,
            transaction_ids: Vec::new(),
            focus: None,
            active_descendant: None,
            focus_inherited: false,
            retention: A11yNodeBuilderRetention::default(),
        }
    }

    /// Records provenance for the node that was just pushed. Debug builds only.
    #[cfg(debug_assertions)]
    pub(crate) fn record_node_info(&mut self, id: NodeId, info: debug::NodeDebugInfo) {
        let node = match self.nodes_stack.last_mut() {
            Some(node) if node.id == id => Some(node),
            _ => self.finished_nodes.last_mut().filter(|node| node.id == id),
        };
        if let Some(node) = node {
            node.info = Some(info);
        }
    }

    /// Returns `false` if the frame has a node with this id already.
    fn insert_id(&mut self, id: NodeId) -> bool {
        let added = self.seen_ids.insert(id);
        if added && self.transaction_depth > 0 {
            self.transaction_ids.push(id);
        }
        added
    }

    /// Removes the ids that were added after the first `start` of the transaction.
    fn remove_ids(&mut self, start: usize) {
        for id in self.transaction_ids.drain(start..) {
            self.seen_ids.remove(&id);
        }
    }

    fn end_transaction(&mut self) {
        // A committed inner transaction can still be rolled back by its parent.
        self.transaction_depth -= 1;
        if self.transaction_depth == 0 {
            self.retention.transaction_ids_peak = self
                .retention
                .transaction_ids_peak
                .max(self.transaction_ids.len());
            self.transaction_ids.clear();
        }
    }

    #[must_use]
    fn can_push(&mut self, id: NodeId) -> bool {
        debug_assert!(!self.ids_stack.is_empty(), "node pushed before push_root");

        if id == ROOT_NODE_ID || !self.insert_id(id) {
            self.rejected_nodes += 1;
            debug_assert!(
                false,
                "Duplicate a11y node id: {id:?}. In a release build, this node would be silently discarded from the a11y tree."
            );
            return false;
        }

        true
    }

    /// Push a new node onto the stack. It becomes a child of the current
    /// top-of-stack node.
    ///
    /// Returns `true` if the node was successfully pushed.
    pub(crate) fn push(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        if !self.can_push(id) {
            return false;
        }

        if let Some(parent) = self.current_node_mut() {
            parent.push_child(id);
        }
        self.ids_stack.push(id);
        self.nodes_stack.push(A11yNode::new(id, node));
        self.retention.ids_stack_peak = self.retention.ids_stack_peak.max(self.ids_stack.len());
        self.retention.nodes_stack_peak =
            self.retention.nodes_stack_peak.max(self.nodes_stack.len());
        true
    }

    /// Add a leaf node as a child of the current top-of-stack node, without
    /// pushing it onto the stack. Semantically equivalent to a [`Self::push`]
    /// followed by a [`Self::pop`].
    ///
    /// Returns `true` if the node was successfully pushed.
    pub(crate) fn push_leaf(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        if !self.can_push(id) {
            return false;
        }

        if let Some(parent) = self.current_node_mut() {
            parent.push_child(id);
        }
        self.finished_nodes.push(A11yNode::new(id, node));
        true
    }

    pub(crate) fn current_node_mut(&mut self) -> Option<&mut accesskit::Node> {
        self.nodes_stack.last_mut().map(|open| &mut open.node)
    }

    /// The node on top of the stack if it is `id`. An element without a node has its parent's
    /// node there.
    fn open_node(&mut self, id: NodeId) -> Option<&mut A11yNode> {
        self.nodes_stack.last_mut().filter(|open| open.id == id)
    }

    /// The number of children the current node has so far.
    pub(crate) fn current_child_count(&self) -> usize {
        self.nodes_stack
            .last()
            .map_or(0, |open| open.node.children().len())
    }

    /// Puts children that were added out of element order back into it.
    /// Each group is an element's index and the range of children it added,
    /// listed in the order the elements added them.
    pub(crate) fn reorder_current_children(&mut self, groups: &mut [(usize, Range<usize>)]) {
        let Some(node) = self.current_node_mut() else {
            return;
        };
        let Some(start) = groups.first().map(|(_, range)| range.start) else {
            return;
        };
        groups.sort_unstable_by_key(|(index, _)| *index);
        let children = node.children();
        let mut ordered = children[..start].to_vec();
        for (_, range) in groups {
            ordered.extend_from_slice(&children[range.clone()]);
        }
        node.set_children(ordered);
    }

    /// Hides the node on top of the stack if it is `id`.
    pub(crate) fn hide_if_current(&mut self, id: NodeId) {
        if let Some(open) = self.open_node(id) {
            open.node.set_hidden();
        }
    }

    /// Pop the current node off the stack. It is finished and goes to the record being
    /// prepainted.
    pub(crate) fn pop(&mut self) {
        debug_assert!(self.ids_stack.len() > 1, "pop would remove the root node");
        self.finish_node();
    }

    fn finish_node(&mut self) {
        self.ids_stack.pop();
        self.finished_nodes.extend(self.nodes_stack.pop());
    }

    /// Push the root node to start a new frame.
    fn begin_frame(&mut self, root_bounds: accesskit::Rect) {
        let used_ids_stack =
            std::mem::take(&mut self.retention.ids_stack_peak).max(self.ids_stack.len());
        let used_nodes_stack =
            std::mem::take(&mut self.retention.nodes_stack_peak).max(self.nodes_stack.len());
        let used_finished_nodes = std::mem::take(&mut self.retention.finished_nodes_peak);
        let used_seen_ids = self.seen_ids.len();
        let used_transaction_ids = std::mem::take(&mut self.retention.transaction_ids_peak);
        self.finished_nodes.clear();
        self.ids_stack.clear();
        self.nodes_stack.clear();
        self.seen_ids.clear();
        self.rejected_nodes = 0;
        self.transaction_depth = 0;
        self.transaction_ids.clear();
        shrink_small_vec(
            &mut self.ids_stack,
            &mut self.retention.ids_stack,
            used_ids_stack,
        );
        shrink_small_vec(
            &mut self.nodes_stack,
            &mut self.retention.nodes_stack,
            used_nodes_stack,
        );
        shrink_set(
            &mut self.seen_ids,
            &mut self.retention.seen_ids,
            used_seen_ids,
        );
        shrink_vec(
            &mut self.finished_nodes,
            &mut self.retention.finished_nodes,
            used_finished_nodes,
        );
        shrink_vec(
            &mut self.transaction_ids,
            &mut self.retention.transaction_ids,
            used_transaction_ids,
        );
        let mut root_node = accesskit::Node::new(accesskit::Role::Window);
        root_node.set_bounds(root_bounds);

        self.ids_stack.push(ROOT_NODE_ID);
        self.nodes_stack
            .push(A11yNode::new(ROOT_NODE_ID, root_node));
        self.focus = None;
        self.active_descendant = None;
        self.focus_inherited = false;
    }

    /// Returns whether a node with the given ID has been pushed in this frame.
    pub(crate) fn has_node(&self, id: NodeId) -> bool {
        id == ROOT_NODE_ID || self.seen_ids.contains(&id)
    }

    /// Returns whether `id` is the node currently reported as focused.
    pub(crate) fn node_is_focused(&self, id: NodeId) -> bool {
        self.focus == Some(id)
    }

    pub(crate) fn focus_is_ancestor_of_current(&self) -> bool {
        let Some(focus) = self.focus else {
            return false;
        };

        // The current node is on top of the stack; everything below it is an
        // ancestor.
        let ancestor_count = self.ids_stack.len().saturating_sub(1);
        self.focus_inherited || self.ids_stack[..ancestor_count].contains(&focus)
    }

    /// Returns whether the focused node is the current node or one of its
    /// ancestors.
    pub(crate) fn focus_contains_current(&self) -> bool {
        self.focus_inherited
            || self
                .focus
                .is_some_and(|focus| self.ids_stack.contains(&focus))
    }

    pub(crate) fn set_active_descendant(&mut self, id: NodeId) {
        if self
            .active_descendant
            .is_some_and(|existing| existing != id)
        {
            if cfg!(debug_assertions) {
                panic!("active descendant claimed by multiple nodes in one frame");
            } else {
                log::warn!(
                    "a11y: multiple nodes claimed the active descendant this frame; \
                     using last-wins ({id:?})"
                );
            }
        }
        self.active_descendant = Some(id);
    }

    pub(crate) fn set_focus(&mut self, id: NodeId) {
        if self.focus.is_some() {
            if cfg!(debug_assertions) {
                panic!("set_focus called more than once in a single frame");
            } else {
                log::warn!(
                    "a11y: set_focus called more than once in a single frame; \
                     using last-wins ({id:?})"
                );
            }
        }
        self.focus = Some(id);
    }

    /// Finishes the root node. Returns the focus to report.
    fn close_root(&mut self) -> NodeId {
        // Stack should contain only the root node
        debug_assert_eq!(self.ids_stack.len(), 1);
        debug_assert_eq!(self.ids_stack[0], ROOT_NODE_ID);

        if self.ids_stack.len() != 1 {
            log::error!(
                "a11y: Stack imbalance at end of frame: expected 1 (root), got {}. \
                 Some elements may have pushed without popping.",
                self.ids_stack.len()
            );
        }

        // Pop remaining nodes (should just be the root).
        while !self.nodes_stack.is_empty() {
            self.finish_node();
        }

        match self.active_descendant {
            Some(id) if self.has_node(id) => id,
            Some(id) => {
                if cfg!(debug_assertions) {
                    panic!("active_descendant set to {id:?}, which is not in the tree");
                } else {
                    log::warn!("active_descendant set to {id:?}, which is not in the tree");
                    self.focus.unwrap_or(ROOT_NODE_ID)
                }
            }

            _ => self.focus.unwrap_or(ROOT_NODE_ID),
        }
    }

    /// Collects the nodes that were prepainted after the frame `known`, or all nodes without
    /// it. The adapter keeps the ones it is given, so it gets copies.
    fn build_update(
        &self,
        records: &FrameRecords,
        focus: NodeId,
        known: Option<u64>,
    ) -> TreeUpdate {
        let mut nodes = Vec::new();
        if known.is_none() {
            nodes.reserve_exact(self.seen_ids.len() + 1);
        }
        records.all_prepainted_a11y(records.root(), &mut |prepainted| {
            if known.is_none_or(|known| prepainted.frame > known) {
                nodes.extend(
                    prepainted
                        .nodes
                        .iter()
                        .map(|node| (node.id, node.node.clone())),
                );
            }
            true
        });
        let update = TreeUpdate {
            nodes,
            tree: Some(accesskit::TreeInfo::new(ROOT_NODE_ID)),
            tree_id: accesskit::TreeId::ROOT,
            focus,
        };

        self.repair_tree_update(update)
    }

    /// Accesskit panics on invalid [`TreeUpdate`]s. This function defensively
    /// checks invariants that accesskit panics on, and tries to fix them.
    fn repair_tree_update(&self, mut update: TreeUpdate) -> TreeUpdate {
        // Focus must point to a node in the tree.
        if !self.has_node(update.focus) {
            log::error!(
                "a11y: Focused node {:?} is not in the tree ({} nodes). \
                 Falling back to root. This is a bug in the a11y tree builder.",
                update.focus,
                update.nodes.len()
            );
            update.focus = ROOT_NODE_ID;
        }

        // Every child reference must point to a node in the tree.
        for (id, node) in &mut update.nodes {
            let has_invalid_child = node
                .children()
                .iter()
                .any(|child_id| !self.has_node(*child_id));
            if has_invalid_child {
                let children = node.children();
                let invalid_count = children
                    .iter()
                    .filter(|child_id| !self.has_node(**child_id))
                    .count();
                log::error!(
                    "a11y: Node {:?} references {} children not present in the tree. \
                     Stripping invalid child references.",
                    id,
                    invalid_count
                );
                let valid: Vec<NodeId> = children
                    .iter()
                    .copied()
                    .filter(|child_id| self.has_node(*child_id))
                    .collect();
                node.set_children(valid);
            }
        }

        update
    }
}

#[cfg(test)]
mod tests {
    // Import specific items rather than glob-importing `super`, which would pull
    // in gpui's own `test` attribute macro and shadow the standard one.
    use super::{
        A11y, A11yActionListener, A11yActivation, A11yNodeBuilder, A11ySubtreeBuilder, ROOT_NODE_ID,
    };
    use crate::window::frame_records::FrameRecords;
    use crate::{
        AnyElement, App, AppContext as _, Bounds, ContentMask, Context, Entity, FocusId,
        InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
        StatefulInteractiveElement as _, StyleRefinement, Styled as _, TestAppContext,
        VisualTestContext, Window, canvas, deferred, div, px,
    };
    use accesskit::{Action, NodeId, Role, TreeUpdate};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;

    fn test_node() -> accesskit::Node {
        accesskit::Node::new(Role::GenericContainer)
    }

    fn new_builder() -> A11yNodeBuilder {
        let mut builder = A11yNodeBuilder::new();
        builder.begin_frame(accesskit::Rect::ZERO);
        builder
    }

    fn listener() -> A11yActionListener {
        Rc::new(RefCell::new(
            |_: Option<&accesskit::ActionData>, _: &mut Window, _: &mut App| {},
        ))
    }

    /// Ends a frame that has no views.
    fn end_frame(a11y: &mut A11y) -> TreeUpdate {
        let mut records = FrameRecords::default();
        let focus = a11y.end_frame(&mut records, Default::default());
        a11y.nodes.build_update(&records, focus, None)
    }

    fn finalize(builder: A11yNodeBuilder) -> TreeUpdate {
        let mut a11y = new_a11y();
        a11y.nodes = builder;
        end_frame(&mut a11y)
    }

    fn new_a11y() -> A11y {
        let activation = Arc::new(A11yActivation::default());
        activation.activate();
        let mut a11y = A11y::new(activation, false, None);
        a11y.sync_active_flag();
        a11y.begin_frame(accesskit::Rect::ZERO);
        a11y
    }

    #[test]
    fn captured_tree_matches_each_update_as_children_change() {
        let mut a11y = new_a11y();
        for ids in [&[1, 2][..], &[3], &[2, 1, 3]] {
            a11y.begin_frame(accesskit::Rect::ZERO);
            for &id in ids {
                let mut node = test_node();
                node.set_label(format!("Item {id}"));
                assert!(a11y.nodes.push_leaf(NodeId(id), node));
            }
            a11y.nodes.set_focus(NodeId(ids[0]));
            let update = end_frame(&mut a11y);
            assert_eq!(a11y.debug.last_tree_update.as_ref(), Some(&update));
        }
    }

    #[test]
    fn disabling_debug_capture_drops_and_stops_retained_updates() {
        let mut a11y = new_a11y();
        assert!(a11y.nodes.push_leaf(NodeId(1), test_node()));
        a11y.nodes.set_focus(NodeId(1));
        end_frame(&mut a11y);
        assert!(a11y.debug.last_tree_update.is_some());

        a11y.set_debug_capture(false);
        assert_eq!(a11y.debug.last_tree_update, None);
        assert_eq!(a11y.debug_tree_json(), None);

        a11y.begin_frame(accesskit::Rect::ZERO);
        assert!(a11y.nodes.push_leaf(NodeId(2), test_node()));
        a11y.nodes.set_focus(NodeId(2));
        end_frame(&mut a11y);
        assert_eq!(a11y.debug.last_tree_update, None);
        assert_eq!(a11y.debug_tree_json(), None);

        a11y.set_debug_capture(true);
        a11y.begin_frame(accesskit::Rect::ZERO);
        assert!(a11y.nodes.push_leaf(NodeId(3), test_node()));
        a11y.nodes.set_focus(NodeId(3));
        let update = end_frame(&mut a11y);
        assert_eq!(a11y.debug.last_tree_update.as_ref(), Some(&update));
        let json = a11y.debug_tree_json().expect("captured tree json");
        assert!(json.contains("\"rendered_at\""));
    }

    #[test]
    fn reuse_is_refused_when_another_render_could_give_other_nodes() {
        let [old_focus, new_focus] = [1, 2].map(|id| Some(slotmap::KeyData::from_ffi(id).into()));
        let mut a11y = new_a11y();
        let start = a11y.begin_record(old_focus).unwrap();
        assert!(a11y.nodes.push_leaf(NodeId(1), test_node()));
        assert!(a11y.nodes.push_leaf(NodeId(2), test_node()));
        let recorded = a11y.finish_prepaint(start, old_focus);
        assert_eq!(recorded.outer_children[..], [NodeId(1), NodeId(2)]);
        let mut records = FrameRecords::default();
        let id = records.root();
        records.set_prepainted_a11y(id, recorded);

        let mut a11y = new_a11y();
        assert!(!a11y.reuse_records(&records, &[id], new_focus));
        assert!(!a11y.reuse_records(&records, &[id], None));
        // The first node is added and removed again, because the id of the second is taken.
        assert!(a11y.nodes.push_leaf(NodeId(2), test_node()));
        assert!(!a11y.reuse_records(&records, &[id], old_focus));
        assert!(!a11y.nodes.has_node(NodeId(1)));
        assert!(a11y.nodes.has_node(NodeId(2)));

        let mut a11y = new_a11y();
        assert!(a11y.reuse_records(&records, &[id], old_focus));
        assert!(a11y.nodes.has_node(NodeId(1)) && a11y.nodes.has_node(NodeId(2)));
        assert!(!a11y.reuse_records(&records, &[id], old_focus));

        // A record can't be reused if the focus moved, or a node was left out, during it.
        let mut a11y = new_a11y();
        let start = a11y.begin_record(old_focus).unwrap();
        assert!(a11y.nodes.push_leaf(NodeId(1), test_node()));
        assert!(!a11y.finish_prepaint(start, old_focus).single_use);
        let start = a11y.begin_record(old_focus).unwrap();
        assert!(a11y.nodes.push_leaf(NodeId(2), test_node()));
        assert!(a11y.finish_prepaint(start, new_focus).single_use);
        let start = a11y.begin_record(old_focus).unwrap();
        a11y.nodes.rejected_nodes += 1;
        let recorded = a11y.finish_prepaint(start, old_focus);
        assert!(!recorded.is_empty());
        let mut records = FrameRecords::default();
        let id = records.root();
        records.set_prepainted_a11y(id, recorded);
        assert!(!new_a11y().reuse_records(&records, &[id], old_focus));
    }

    #[test]
    fn accessibility_enabled_is_independent_of_activation() {
        for force_disabled in [false, true] {
            for active in [false, true] {
                let activation = Arc::new(A11yActivation::default());
                if active {
                    activation.activate();
                }
                let mut a11y = A11y::new(activation, force_disabled, None);
                a11y.sync_active_flag();

                assert_eq!(a11y.is_enabled(), !force_disabled);
                assert_eq!(a11y.is_active(), !force_disabled && active);
            }
        }
    }

    #[test]
    fn active_descendant_honored_when_container_focused() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let item = NodeId(2);

        assert!(builder.push(container, test_node()));
        builder.set_focus(container);
        assert!(builder.push(item, test_node()));

        // The item is on top of the stack; the focused container is its
        // ancestor, so the claim is honored.
        assert!(builder.focus_is_ancestor_of_current());
        builder.set_active_descendant(item);

        builder.pop(); // item
        builder.pop(); // container
        let update = finalize(builder);
        assert_eq!(update.focus, item);
    }

    #[test]
    fn active_descendant_honored_for_deep_descendant() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let group = NodeId(2);
        let item = NodeId(3);

        assert!(builder.push(container, test_node()));
        builder.set_focus(container);
        assert!(builder.push(group, test_node()));
        assert!(builder.push(item, test_node()));

        // The item is a grandchild of the focused container; depth doesn't
        // matter, the focused ancestor is still on the stack.
        assert!(builder.focus_is_ancestor_of_current());
        builder.set_active_descendant(item);

        builder.pop(); // item
        builder.pop(); // group
        builder.pop(); // container
        let update = finalize(builder);
        assert_eq!(update.focus, item);
    }

    #[test]
    fn active_descendant_ignored_when_focus_in_other_subtree() {
        let mut builder = new_builder();
        let focused_container = NodeId(1);
        let focused_leaf = NodeId(2);
        let other_container = NodeId(3);
        let other_item = NodeId(4);

        // First subtree holds real focus.
        assert!(builder.push(focused_container, test_node()));
        assert!(builder.push(focused_leaf, test_node()));
        builder.set_focus(focused_leaf);
        builder.pop(); // focused_leaf
        builder.pop(); // focused_container

        // Second subtree: its item would claim the active descendant, but the
        // focus is not on any of its ancestors, so the gate rejects it.
        assert!(builder.push(other_container, test_node()));
        assert!(builder.push(other_item, test_node()));
        assert!(!builder.focus_is_ancestor_of_current());
        builder.pop(); // other_item
        builder.pop(); // other_container

        let update = finalize(builder);
        assert_eq!(update.focus, focused_leaf);
    }

    #[test]
    fn active_descendant_ignored_when_nothing_focused() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let item = NodeId(2);

        assert!(builder.push(container, test_node()));
        assert!(builder.push(item, test_node()));

        // Nothing is focused (focus defaults to the root window node), so the
        // gate rejects the claim.
        assert!(!builder.focus_is_ancestor_of_current());
        builder.pop();
        builder.pop();

        let update = finalize(builder);
        assert_eq!(update.focus, ROOT_NODE_ID);
    }

    #[test]
    fn regular_focus_used_when_no_active_descendant() {
        let mut builder = new_builder();
        let focused = NodeId(1);

        assert!(builder.push(focused, test_node()));
        builder.set_focus(focused);
        builder.pop();

        let update = finalize(builder);
        assert_eq!(update.focus, focused);
    }

    #[test]
    fn focus_is_ancestor_excludes_self_and_non_ancestors() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let item = NodeId(2);

        assert!(builder.push(container, test_node()));
        builder.set_focus(container);

        // With the focused container itself on top, it is not its own (strict)
        // ancestor, so the gate is false.
        assert!(!builder.focus_is_ancestor_of_current());

        assert!(builder.push(item, test_node()));
        // Now the focused container is a strict ancestor of the item on top.
        assert!(builder.focus_is_ancestor_of_current());

        builder.pop();
        builder.pop();
    }

    // The double-claim guard panics only in debug builds; in release it falls
    // back to last-wins with a warning.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "active descendant claimed by multiple nodes")
    )]
    fn multiple_active_descendant_claims_panic_in_debug() {
        let mut builder = new_builder();
        builder.set_active_descendant(NodeId(1));
        builder.set_active_descendant(NodeId(2));
    }

    // Setting focus twice in one frame means two elements both claimed window
    // focus; that panics in debug and falls back to last-wins in release.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "set_focus called more than once")
    )]
    fn setting_focus_twice_panics_in_debug() {
        let mut builder = new_builder();
        builder.set_focus(NodeId(1));
        builder.set_focus(NodeId(2));
    }

    // Focusing a node that was never registered as focusable is a bug: panic in
    // debug, warn in release.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "was not registered with set_focusable")
    )]
    fn set_focus_without_set_focusable() {
        let mut a11y = new_a11y();
        let node = NodeId(1);
        assert!(a11y.nodes.push(node, test_node()));
        // set_focusable was never called for `node`.
        a11y.set_focus(node);
    }

    // The focused node cannot also be its own active descendant: panic in
    // debug, warn in release.
    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "on the focused node"))]
    fn set_active_descendant_on_focused_node() {
        let mut a11y = new_a11y();
        let node = NodeId(1);
        assert!(a11y.nodes.push(node, test_node()));
        a11y.set_focusable(node, FocusId::default());
        a11y.set_focus(node);
        a11y.set_active_descendant(node);
    }

    // Two sibling children of a focused container both claim the active
    // descendant (both pass the focus gate). The second claim is a bug: panic
    // in debug, last-wins + warn in release.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "active descendant claimed by multiple nodes")
    )]
    fn two_siblings_claiming_active_descendant() {
        let mut a11y = new_a11y();
        let container = NodeId(1);
        let first = NodeId(2);
        let second = NodeId(3);

        assert!(a11y.nodes.push(container, test_node()));
        a11y.set_focusable(container, FocusId::default());
        a11y.set_focus(container);

        assert!(a11y.nodes.push(first, test_node()));
        a11y.set_active_descendant(first);
        a11y.nodes.pop(); // first

        assert!(a11y.nodes.push(second, test_node()));
        a11y.set_active_descendant(second);
        a11y.nodes.pop(); // second

        a11y.nodes.pop(); // container
    }

    // Node A is focused; node C (a child of the unfocused node B) claims the
    // active descendant. The final tree must still report A as focused.
    #[test]
    fn active_descendant_in_unfocused_subtree_keeps_real_focus() {
        let mut a11y = new_a11y();
        let a = NodeId(1);
        let b = NodeId(2);
        let c = NodeId(3);

        assert!(a11y.nodes.push(a, test_node()));
        a11y.set_focusable(a, FocusId::default());
        a11y.set_focus(a);
        a11y.nodes.pop(); // a

        assert!(a11y.nodes.push(b, test_node()));
        assert!(a11y.nodes.push(c, test_node()));
        a11y.set_active_descendant(c);
        a11y.nodes.pop(); // c
        a11y.nodes.pop(); // b

        let update = end_frame(&mut a11y);
        assert_eq!(update.focus, a);
    }

    #[test]
    fn repair_excludes_rolled_back_ids_from_focus_and_children() {
        let mut a11y = new_a11y();
        let kept = NodeId(1);
        let removed = NodeId(2);
        assert!(a11y.nodes.push_leaf(kept, test_node()));
        let checkpoint = a11y.begin_transaction();
        assert!(a11y.nodes.push_leaf(removed, test_node()));
        a11y.rollback(checkpoint);
        a11y.end_transaction();

        a11y.nodes.set_focus(removed);
        a11y.nodes.current_node_mut().unwrap().push_child(removed);
        let update = end_frame(&mut a11y);
        assert_eq!(update.focus, ROOT_NODE_ID);
        assert_eq!(update.nodes.last().unwrap().1.children(), &[kept]);
    }

    #[test]
    fn inner_rollback_preserves_the_open_parent_and_earlier_children() {
        let mut a11y = new_a11y();
        let parent = NodeId(1);
        let first = NodeId(2);
        let retried = NodeId(3);
        let leaf = NodeId(4);

        assert!(a11y.nodes.push(parent, test_node()));
        a11y.set_focusable(parent, FocusId::default());
        a11y.set_focus(parent);
        let _outer = a11y.begin_transaction();
        assert!(a11y.nodes.push_leaf(first, test_node()));

        let inner = a11y.begin_transaction();
        assert!(a11y.nodes.push(retried, test_node()));
        a11y.set_active_descendant(retried);
        assert!(a11y.nodes.push_leaf(leaf, test_node()));
        a11y.nodes.pop();
        a11y.rollback(inner);
        a11y.end_transaction();

        assert!(!a11y.nodes.has_node(leaf));
        assert!(a11y.nodes.push(retried, test_node()));
        a11y.nodes.pop();
        a11y.end_transaction();
        a11y.nodes.pop(); // parent

        let update = end_frame(&mut a11y);
        assert_eq!(update.focus, parent);
        let (_, node) = update.nodes.iter().find(|(id, _)| *id == parent).unwrap();
        assert_eq!(node.children(), &[first, retried]);
    }

    #[test]
    fn rollback_keeps_an_earlier_active_descendant() {
        let mut a11y = new_a11y();
        let parent = NodeId(1);
        let selected = NodeId(2);
        assert!(a11y.nodes.push(parent, test_node()));
        a11y.set_focusable(parent, FocusId::default());
        a11y.set_focus(parent);
        assert!(a11y.nodes.push(selected, test_node()));
        a11y.set_active_descendant(selected);
        a11y.nodes.pop();

        let checkpoint = a11y.begin_transaction();
        assert!(a11y.nodes.push_leaf(NodeId(3), test_node()));
        a11y.rollback(checkpoint);
        a11y.end_transaction();
        a11y.nodes.pop();
        assert_eq!(end_frame(&mut a11y).focus, selected);
    }

    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "Duplicate a11y node id"))]
    fn rejected_duplicate_preserves_existing_bounds() {
        let mut a11y = new_a11y();
        let id = NodeId(1);
        let original = Bounds::default();
        assert!(a11y.push_node(id, test_node(), original, ContentMask::default()));
        a11y.nodes.pop();

        let checkpoint = a11y.begin_transaction();
        let mut moved = original;
        moved.origin.y = crate::px(30.);
        assert!(!a11y.push_node(id, test_node(), moved, ContentMask::default()));
        a11y.rollback(checkpoint);
        a11y.end_transaction();
        let node = a11y.nodes.finished_nodes.last().unwrap();
        assert_eq!(node.placement.unwrap().bounds, original);
    }

    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "Duplicate a11y node id"))]
    fn push_child_rejects_root_node_id() {
        let mut builder = new_builder();
        let parent = NodeId(1);
        assert!(builder.push(parent, test_node()));

        let mut subtree = A11ySubtreeBuilder::new(parent, &mut builder);
        let child = subtree.synthetic_node_id("child");
        assert_ne!(child, ROOT_NODE_ID);
        assert!(subtree.push_child(child, test_node()));
        assert!(!subtree.push_child(ROOT_NODE_ID, test_node()));
        builder.pop();

        let update = finalize(builder);
        assert_eq!(
            update
                .nodes
                .iter()
                .filter(|(id, _)| *id == ROOT_NODE_ID)
                .count(),
            1
        );
        assert!(
            update
                .nodes
                .iter()
                .all(|(_, node)| !node.children().contains(&ROOT_NODE_ID))
        );
        let (_, parent_node) = update.nodes.iter().find(|(id, _)| *id == parent).unwrap();
        assert_eq!(parent_node.children(), &[child]);
        let (_, root_node) = update
            .nodes
            .iter()
            .find(|(id, _)| *id == ROOT_NODE_ID)
            .unwrap();
        assert_eq!(root_node.role(), Role::Window);
        assert_eq!(root_node.children(), &[parent]);
    }

    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "Duplicate a11y node id"))]
    fn push_node_rejects_root_node_id() {
        let mut a11y = new_a11y();
        assert!(!a11y.push_node(
            ROOT_NODE_ID,
            test_node(),
            Bounds::default(),
            ContentMask::default(),
        ));
        assert!(a11y.nodes.nodes_stack[0].placement.is_none());

        let update = end_frame(&mut a11y);
        assert_eq!(update.nodes.len(), 1);
        assert_eq!(update.nodes[0].0, ROOT_NODE_ID);
        assert_eq!(update.nodes[0].1.role(), Role::Window);
        assert!(update.nodes[0].1.children().is_empty());
    }

    #[test]
    fn outer_rollback_discards_committed_inner_nodes_and_registrations() {
        let mut a11y = new_a11y();
        let item = NodeId(1);
        a11y.add_action_listener(ROOT_NODE_ID, Action::Click, listener());

        let outer = a11y.begin_transaction();
        let _inner = a11y.begin_transaction();
        assert!(a11y.push_node(item, test_node(), Bounds::default(), ContentMask::default()));
        a11y.set_focusable(item, FocusId::default());
        a11y.set_focus(item);
        a11y.nodes.pop();
        a11y.add_action_listener(ROOT_NODE_ID, Action::Focus, listener());
        a11y.add_action_listener(item, Action::Click, listener());
        a11y.end_transaction();
        assert_eq!(a11y.listeners.len(), 3);

        a11y.rollback(outer);
        a11y.end_transaction();
        assert_eq!(a11y.listeners.len(), 1);
        assert_eq!(a11y.listeners[0].action, Action::Click);
        assert!(!a11y.nodes.has_node(item));
        let update = end_frame(&mut a11y);
        assert_eq!(update.focus, ROOT_NODE_ID);
        assert_eq!(update.nodes.len(), 1);
        assert!(update.nodes[0].1.children().is_empty());
    }

    fn allocated_bytes(a11y: &A11y) -> usize {
        use super::*;
        let ids_stack = if a11y.nodes.ids_stack.spilled() {
            a11y.nodes.ids_stack.capacity() * size_of::<NodeId>()
        } else {
            0
        };
        let nodes_stack = if a11y.nodes.nodes_stack.spilled() {
            a11y.nodes.nodes_stack.capacity() * size_of::<A11yNode>()
        } else {
            0
        };

        a11y.painted_nodes.capacity() * size_of::<NodeId>()
            + a11y.listeners.capacity() * size_of::<A11yListener>()
            + a11y.nodes.finished_nodes.capacity() * size_of::<A11yNode>()
            + a11y.nodes.seen_ids.capacity() * size_of::<NodeId>()
            + a11y.nodes.transaction_ids.capacity() * size_of::<NodeId>()
            + ids_stack
            + nodes_stack
    }

    #[test]
    fn buffers_shrink_after_sustained_low_usage() {
        let mut a11y = new_a11y();
        let rect = accesskit::Rect::default();
        let button = || accesskit::Node::new(Role::Button);

        a11y.begin_frame(rect);
        let _ = a11y.begin_transaction();
        for i in 1..=2_000u64 {
            let id = NodeId(i);
            assert!(a11y.push_node(id, button(), Bounds::default(), ContentMask::default()));
            a11y.set_focusable(id, FocusId::default());
            a11y.add_action_listener(id, Action::Click, listener());
            a11y.mark_hitbox_painted(id);
        }
        for _ in 1..=2_000u64 {
            a11y.nodes.pop();
        }
        a11y.end_transaction();
        let _ = end_frame(&mut a11y);

        let peak_bytes = allocated_bytes(&a11y);
        assert!(peak_bytes > 400 * 1024, "expected large peak: {peak_bytes}");

        let draw_small_frame = |a11y: &mut A11y| {
            a11y.nodes.push_leaf(NodeId(1), button());
            let _ = end_frame(a11y);
            a11y.begin_frame(rect);
        };
        a11y.begin_frame(rect);
        for _ in 0..63 {
            draw_small_frame(&mut a11y);
            assert_eq!(allocated_bytes(&a11y), peak_bytes);
        }
        draw_small_frame(&mut a11y);

        let shrunk_bytes = allocated_bytes(&a11y);
        assert!(
            shrunk_bytes < peak_bytes / 10,
            "expected buffers to shrink from {peak_bytes}, got {shrunk_bytes}"
        );
    }

    struct FnView(Box<dyn FnMut(&mut Window, &mut Context<Self>) -> AnyElement>);

    impl Render for FnView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            (self.0)(window, cx)
        }
    }

    fn fn_view<E: IntoElement>(
        cx: &mut App,
        mut render: impl FnMut(&mut Window, &mut Context<FnView>) -> E + 'static,
    ) -> Entity<FnView> {
        cx.new(|_| {
            FnView(Box::new(move |window, cx| {
                render(window, cx).into_any_element()
            }))
        })
    }

    fn cached(view: &Entity<FnView>) -> AnyElement {
        view.clone()
            .cached(StyleRefinement::default().size(px(100.)))
            .into_any_element()
    }

    /// Opens a window with assistive technology connected.
    fn accessible_window<E: IntoElement>(
        cx: &mut TestAppContext,
        mut render: impl FnMut(&mut Window, &mut Context<FnView>) -> E + 'static,
    ) -> (Entity<FnView>, &mut VisualTestContext) {
        let (root, cx) = cx.add_window_view(|_, _| {
            FnView(Box::new(move |window, cx| {
                render(window, cx).into_any_element()
            }))
        });
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        (root, cx)
    }

    /// Draws a frame in which only `view` changed, and checks that it reports what a full
    /// render does. Returns the label of the focused node.
    fn update_view(view: &Entity<FnView>, cx: &mut VisualTestContext) -> Option<String> {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.assert_a11y_adapter_is_current();
        let reused = cx.update(|window, _| window.a11y_snapshot());
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.assert_a11y_adapter_is_current();
        let rendered = cx.update(|window, _| window.a11y_snapshot());
        assert_eq!(reused, rendered);
        let (focus, nodes) = reused.unwrap();
        let focused = nodes.into_iter().find(|node| node.id == focus).unwrap();
        focused.node.label().map(str::to_string)
    }

    fn node_id(label: &str, window: &Window) -> NodeId {
        let (_, nodes) = window.a11y_snapshot().unwrap();
        let mut found = nodes.iter().filter(|node| node.node.label() == Some(label));
        let node = found.next().unwrap_or_else(|| panic!("no node {label}"));
        assert!(found.next().is_none(), "several nodes {label}");
        node.id
    }

    fn perform(action: Action, label: &str, cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            let request = accesskit::ActionRequest {
                action,
                target_tree: accesskit::TreeId::ROOT,
                target_node: node_id(label, window),
                data: None,
            };
            window.handle_a11y_action(request, cx);
        });
    }

    #[crate::test]
    fn adapter_is_given_the_nodes_that_changed(cx: &mut TestAppContext) {
        let list = |name: &'static str, rows: Rc<Cell<usize>>, cx: &mut App| {
            fn_view(cx, move |_, _| {
                let row = |index| {
                    let label = format!("{name} {index}");
                    div().id(index).role(Role::ListItem).aria_label(label)
                };
                let rows = (0..rows.get()).map(row);
                div().id(name).role(Role::List).children(rows)
            })
        };
        let [first_rows, second_rows] = [3, 5].map(|rows| Rc::new(Cell::new(rows)));
        let first = cx.update(|cx| list("first", first_rows.clone(), cx));
        let second = cx.update(|cx| list("second", second_rows.clone(), cx));
        let show_second = Rc::new(Cell::new(true));
        let (root, cx) = accessible_window(cx, {
            let (first, second) = (first.clone(), second.clone());
            let show_second = show_second.clone();
            move |_, _| {
                let second = show_second.get().then(|| cached(&second));
                div().child(cached(&first)).children(second)
            }
        });
        let mut nodes_given = |view: &Entity<FnView>| {
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            cx.assert_a11y_adapter_is_current()
        };

        // Each list has a node itself. The root node is new in every frame.
        assert_eq!(nodes_given(&root), 1);
        assert_eq!(nodes_given(&first), 1 + 4);
        first_rows.set(1);
        assert_eq!(nodes_given(&first), 1 + 2);
        assert_eq!(nodes_given(&second), 1 + 6);
        show_second.set(false);
        assert_eq!(nodes_given(&root), 1);
        show_second.set(true);
        assert_eq!(nodes_given(&root), 1 + 6);

        // The adapter starts over when it is activated again, even between two frames.
        let whole_tree = 1 + 2 + 6;
        cx.simulate_accessibility_activation();
        assert_eq!(cx.assert_a11y_adapter_is_current(), whole_tree);
        cx.platform_window().simulate_accessibility_deactivation();
        cx.simulate_accessibility_activation();
        assert_eq!(cx.assert_a11y_adapter_is_current(), whole_tree);
        root.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(cx.assert_a11y_adapter_is_current(), 1);
    }

    #[test]
    fn adapter_catches_up_after_it_did_not_take_an_update() {
        let mut a11y = new_a11y();
        let mut records = FrameRecords::default();
        let mut views = Vec::new();
        // Each frame has another view with a node and reuses the others.
        for (id, taken, expected) in [
            (1, true, vec![0, 1]),
            (2, true, vec![0, 2]),
            (3, false, vec![]),
            (4, false, vec![]),
            (5, true, vec![0, 3, 4, 5]),
            (6, true, vec![0, 6]),
        ] {
            let old_root = records.begin_frame();
            a11y.begin_frame(accesskit::Rect::ZERO);
            assert!(a11y.reuse_records(&records, &views, None));
            for &view in &views {
                records.reuse_prepaint(view);
                a11y.attach_reused(records.prepainted_a11y(view).unwrap(), None);
            }
            let start = a11y.begin_record(None).unwrap();
            let view = records.begin_prepaint();
            assert!(a11y.nodes.push_leaf(NodeId(id), test_node()));
            records.end_record();
            records.set_prepainted_a11y(view, a11y.finish_prepaint(start, None));
            views.push(view);
            let focus = a11y.end_frame(&mut records, Default::default());
            records.finish_frame(old_root, &mut Default::default());

            if taken {
                let update = a11y.adapter_update(&records, focus);
                let mut ids: Vec<_> = update.nodes.iter().map(|(id, _)| id.0).collect();
                ids.sort();
                assert_eq!(ids, expected);
            }
        }
    }

    #[crate::test]
    fn cached_views_keep_their_nodes_and_actions(cx: &mut TestAppContext) {
        let panel_renders = Rc::new(Cell::new(0));
        let row_renders = Rc::new(Cell::new(0));
        let ticks = Rc::new(Cell::new(0));
        let events = Rc::new(RefCell::new(Vec::new()));

        let row = cx.update(|cx| {
            let renders = row_renders.clone();
            let events = events.clone();
            fn_view(cx, move |_, _| {
                renders.set(renders.get() + 1);
                let (clicks, increments) = (events.clone(), events.clone());
                div()
                    .id("row")
                    .role(Role::Button)
                    .aria_label("Row")
                    .size(px(20.))
                    .on_click(move |_, _, _| clicks.borrow_mut().push("click"))
                    .on_a11y_action(Action::Increment, move |_, _, _| {
                        increments.borrow_mut().push("increment")
                    })
            })
        });
        let input_focus = cx.update(|cx| cx.focus_handle());
        let panel = cx.update(|cx| {
            let renders = panel_renders.clone();
            let row = row.clone();
            let input_focus = input_focus.clone();
            fn_view(cx, move |_, _| {
                renders.set(renders.get() + 1);
                div()
                    .id("panel")
                    .role(Role::List)
                    .aria_label("Panel")
                    .child(
                        div()
                            .id("input")
                            .role(Role::TextInput)
                            .aria_label("Input")
                            .track_focus(&input_focus)
                            .size(px(20.)),
                    )
                    .child(cached(&row))
                    .child(div().id("last").role(Role::ListItem).aria_label("Last"))
            })
        });
        let status = cx.update(|cx| {
            let ticks = ticks.clone();
            fn_view(cx, move |_, _| {
                let label = SharedString::from(format!("{} ticks", ticks.get()));
                div().id("status").role(Role::Status).aria_label(label)
            })
        });
        let (_, cx) = accessible_window(cx, {
            let (panel, status) = (panel.clone(), status.clone());
            move |_, _| div().child(cached(&panel)).child(cached(&status))
        });

        // Only the changed view renders, however many frames the others are reused for.
        for tick in 1..=3 {
            let renders = (panel_renders.get(), row_renders.get());
            ticks.set(tick);
            status.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            assert_eq!((panel_renders.get(), row_renders.get()), renders);
            cx.update(|window, _| node_id(&format!("{tick} ticks"), window));
        }
        update_view(&status, cx);

        // The row stays between its siblings when only its parent renders.
        let renders = row_renders.get();
        panel.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(row_renders.get(), renders);
        cx.update(|window, _| {
            let (_, nodes) = window.a11y_snapshot().unwrap();
            let panel = node_id("Panel", window);
            let panel = nodes.iter().find(|node| node.id == panel).unwrap();
            let children = ["Input", "Row", "Last"].map(|label| node_id(label, window));
            assert_eq!(panel.node.children(), children);
        });

        // A reused frame dispatches actions to the elements it didn't paint.
        let renders = row_renders.get();
        perform(Action::Increment, "Row", cx);
        assert_eq!(row_renders.get(), renders);
        perform(Action::Click, "Row", cx);
        assert_eq!(*events.borrow(), ["increment", "click"]);
        perform(Action::Focus, "Input", cx);
        assert!(cx.update(|window, _| input_focus.is_focused(window)));

        // The focus stays in the reused view.
        cx.run_until_parked();
        let renders = panel_renders.get();
        status.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(panel_renders.get(), renders);
        assert_eq!(update_view(&status, cx).as_deref(), Some("Input"));
        assert_eq!(update_view(&panel, cx).as_deref(), Some("Input"));
    }

    #[crate::test]
    fn cached_view_follows_the_focused_node_around_it(cx: &mut TestAppContext) {
        let option = cx.update(|cx| {
            fn_view(cx, |_, _| {
                div()
                    .id("option")
                    .role(Role::ListBoxOption)
                    .aria_label("Option")
                    .aria_active_descendant()
            })
        });
        let list_focus = cx.update(|cx| cx.focus_handle());
        let exposed = Rc::new(Cell::new(false));
        let (root, cx) = accessible_window(cx, {
            let (list_focus, exposed) = (list_focus.clone(), exposed.clone());
            move |_, _| {
                let list = div().id("list").track_focus(&list_focus);
                let list = if exposed.get() {
                    list.role(Role::ListBox).aria_label("List")
                } else {
                    list
                };
                list.child(cached(&option))
            }
        });
        cx.update(|window, cx| window.focus(&list_focus, cx));
        cx.run_until_parked();

        // The window's focus never changes here. The list only gets and loses its node.
        assert_eq!(update_view(&root, cx), None);
        exposed.set(true);
        assert_eq!(update_view(&root, cx).as_deref(), Some("Option"));
        assert_eq!(update_view(&root, cx).as_deref(), Some("Option"));
        exposed.set(false);
        assert_eq!(update_view(&root, cx), None);
    }

    #[crate::test]
    fn cached_view_gives_up_a_focus_that_moves_during_the_draw(cx: &mut TestAppContext) {
        let [input_focus, button_focus] = cx.update(|cx| [cx.focus_handle(), cx.focus_handle()]);
        let panel = cx.update(|cx| {
            let input_focus = input_focus.clone();
            fn_view(cx, move |_, _| {
                div()
                    .id("input")
                    .role(Role::TextInput)
                    .aria_label("Input")
                    .track_focus(&input_focus)
            })
        });
        let take_focus = Rc::new(Cell::new(false));
        let (root, cx) = accessible_window(cx, {
            let take_focus = take_focus.clone();
            move |window, cx| {
                if take_focus.get() {
                    window.focus(&button_focus, cx);
                }
                div()
                    .child(
                        div()
                            .id("button")
                            .role(Role::Button)
                            .aria_label("Button")
                            .track_focus(&button_focus),
                    )
                    .child(cached(&panel))
            }
        });
        cx.update(|window, cx| window.focus(&input_focus, cx));
        cx.run_until_parked();
        assert_eq!(update_view(&root, cx).as_deref(), Some("Input"));

        take_focus.set(true);
        assert_eq!(update_view(&root, cx).as_deref(), Some("Button"));
    }

    #[crate::test]
    fn deferred_menu_follows_a_focus_that_moves_after_its_view_is_reused(cx: &mut TestAppContext) {
        let [menu_focus, button_focus] = cx.update(|cx| [cx.focus_handle(), cx.focus_handle()]);
        let panel = cx.update(|cx| {
            let menu_focus = menu_focus.clone();
            fn_view(cx, move |_, _| {
                deferred(
                    div()
                        .id("menu")
                        .role(Role::Menu)
                        .aria_label("Menu")
                        .track_focus(&menu_focus)
                        .child(
                            div()
                                .id("item")
                                .role(Role::MenuItem)
                                .aria_label("Item")
                                .aria_active_descendant(),
                        ),
                )
            })
        });
        let next_focus = Rc::new(RefCell::new(None));
        let status = cx.update(|cx| {
            let (button_focus, next_focus) = (button_focus.clone(), next_focus.clone());
            fn_view(cx, move |window, cx| {
                if let Some(focus) = next_focus.borrow_mut().take() {
                    window.focus(&focus, cx);
                }
                div()
                    .id("button")
                    .role(Role::Button)
                    .aria_label("Button")
                    .track_focus(&button_focus)
            })
        });
        // The panel is reused first, then the status moves the focus, then the menu is drawn.
        let (_, cx) = accessible_window(cx, {
            let status = status.clone();
            move |_, _| div().child(cached(&panel)).child(cached(&status))
        });
        assert_eq!(update_view(&status, cx), None);
        for _ in 0..2 {
            next_focus.replace(Some(menu_focus.clone()));
            assert_eq!(update_view(&status, cx).as_deref(), Some("Item"));
            next_focus.replace(Some(button_focus.clone()));
            assert_eq!(update_view(&status, cx).as_deref(), Some("Button"));
        }
    }

    #[crate::test]
    fn cached_view_gives_up_a_focus_that_another_element_took_back(cx: &mut TestAppContext) {
        let [input_focus, window_focus] = cx.update(|cx| [cx.focus_handle(), cx.focus_handle()]);
        let steal_focus = Rc::new(Cell::new(false));
        let panel = cx.update(|cx| {
            let steal_focus = steal_focus.clone();
            fn_view(cx, move |window, cx| {
                if steal_focus.take() {
                    window.focus(&input_focus, cx);
                }
                div()
                    .id("input")
                    .role(Role::TextInput)
                    .aria_label("Input")
                    .track_focus(&input_focus)
            })
        });
        let (root, cx) = accessible_window(cx, {
            let (panel, window_focus) = (panel.clone(), window_focus.clone());
            move |_, _| {
                let focus = window_focus.clone();
                div()
                    .track_focus(&window_focus)
                    .child(cached(&panel))
                    .child(canvas(
                        |_, _, _| {},
                        move |_, _, window, cx| window.focus(&focus, cx),
                    ))
            }
        });
        cx.update(|window, cx| window.focus(&window_focus, cx));
        cx.run_until_parked();

        steal_focus.set(true);
        panel.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(!steal_focus.get());
        assert!(cx.update(|window, _| window_focus.is_focused(window)));
        assert_eq!(update_view(&root, cx), None);
    }

    #[crate::test]
    fn listener_added_between_frames_lives_until_the_next_frame(cx: &mut TestAppContext) {
        let (root, cx) = accessible_window(cx, |_, _| {
            div().id("slider").role(Role::Slider).aria_label("Slider")
        });
        let calls = Rc::new(Cell::new(0));
        cx.update(|window, _| {
            let calls = calls.clone();
            window.on_a11y_action(
                node_id("Slider", window),
                Action::Increment,
                move |_, _, _| calls.set(calls.get() + 1),
            );
        });
        perform(Action::Increment, "Slider", cx);
        assert_eq!(calls.get(), 1);

        root.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        perform(Action::Increment, "Slider", cx);
        assert_eq!(calls.get(), 1);
    }

    #[crate::test]
    fn cached_view_keeps_the_nodes_it_deferred(cx: &mut TestAppContext) {
        let menu_focus = cx.update(|cx| cx.focus_handle());
        let panel = cx.update(|cx| {
            let menu_focus = menu_focus.clone();
            fn_view(cx, move |_, _| {
                let menu = div()
                    .id("menu")
                    .role(Role::Menu)
                    .aria_label("Menu")
                    .track_focus(&menu_focus)
                    .child(deferred(
                        div()
                            .id("submenu")
                            .role(Role::MenuItem)
                            .aria_label("Submenu")
                            .aria_active_descendant(),
                    ));
                div()
                    .id("panel")
                    .role(Role::Group)
                    .aria_label("Panel")
                    .child(deferred(menu))
            })
        });
        let status = cx.update(|cx| {
            fn_view(cx, |_, _| {
                div().id("status").role(Role::Status).aria_label("Status")
            })
        });
        let (root, cx) = accessible_window(cx, {
            let status = status.clone();
            move |_, _| div().child(cached(&panel)).child(cached(&status))
        });

        assert_eq!(update_view(&status, cx), None);
        cx.update(|window, cx| window.focus(&menu_focus, cx));
        cx.run_until_parked();
        assert_eq!(update_view(&status, cx).as_deref(), Some("Submenu"));
        assert_eq!(update_view(&root, cx).as_deref(), Some("Submenu"));
    }

    #[crate::test]
    fn cached_view_gets_nodes_only_while_assistive_technology_is_connected(
        cx: &mut TestAppContext,
    ) {
        let renders = Rc::new(Cell::new(0));
        let panel = cx.update(|cx| {
            let renders = renders.clone();
            fn_view(cx, move |_, _| {
                renders.set(renders.get() + 1);
                div().id("panel").role(Role::Group).aria_label("Panel")
            })
        });
        let (root, cx) = accessible_window(cx, move |_, _| div().child(cached(&panel)));
        let platform_window = cx.platform_window();
        // Draws before the window handles the connection, which redraws everything.
        let draw = |cx: &mut VisualTestContext| {
            let before = renders.get();
            root.update(cx, |_, cx| cx.notify());
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            renders.get() - before
        };
        assert_eq!(draw(cx), 0);

        platform_window.simulate_accessibility_deactivation();
        assert_eq!(draw(cx), 1);
        assert_eq!(cx.update(|window, _| window.a11y_snapshot()), None);
        assert_eq!(draw(cx), 0);

        platform_window.simulate_accessibility_activation();
        assert_eq!(draw(cx), 1);
        cx.update(|window, _| node_id("Panel", window));
        assert_eq!(draw(cx), 0);
        cx.update(|window, _| node_id("Panel", window));
    }

    #[crate::test]
    fn rollback_removes_the_nodes_of_a_reused_view(cx: &mut TestAppContext) {
        let renders = Rc::new(Cell::new(0));
        let focus = cx.update(|cx| cx.focus_handle());
        let panel = cx.update(|cx| {
            let (renders, focus) = (renders.clone(), focus.clone());
            fn_view(cx, move |_, _| {
                renders.set(renders.get() + 1);
                div()
                    .id("panel")
                    .role(Role::Group)
                    .aria_label("Panel")
                    .track_focus(&focus)
            })
        });
        let keep = Rc::new(Cell::new(true));
        let (root, cx) = accessible_window(cx, {
            let keep = keep.clone();
            move |_, _| {
                let (panel, keep) = (panel.clone(), keep.get());
                canvas(
                    move |bounds, window, cx| {
                        let size = bounds.size.map(crate::AvailableSpace::Definite);
                        let mut prepaint = |window: &mut Window| {
                            let mut element = cached(&panel);
                            element.prepaint_as_root(bounds.origin, size, window, cx);
                            element
                        };
                        let _ = window.transact(|window| {
                            prepaint(window);
                            Err::<(), ()>(())
                        });
                        keep.then(|| prepaint(window))
                    },
                    |_, element, window, cx| {
                        if let Some(mut element) = element {
                            element.paint(window, cx);
                        }
                    },
                )
                .size_full()
            }
        });
        cx.update(|window, cx| window.focus(&focus, cx));
        cx.run_until_parked();

        let before = renders.get();
        root.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(renders.get(), before);
        assert_eq!(update_view(&root, cx).as_deref(), Some("Panel"));

        keep.set(false);
        assert_eq!(update_view(&root, cx), None);
        let (_, nodes) = cx.update(|window, _| window.a11y_snapshot()).unwrap();
        assert_eq!(nodes.len(), 1);
    }

    // A debug build panics on the duplicate.
    #[cfg(not(debug_assertions))]
    #[crate::test]
    fn cached_view_shown_twice_has_one_node(cx: &mut TestAppContext) {
        let panel = cx.update(|cx| {
            fn_view(cx, |_, _| {
                div().id("panel").role(Role::Group).aria_label("Panel")
            })
        });
        let copies = Rc::new(Cell::new(2));
        let (root, cx) = accessible_window(cx, {
            let copies = copies.clone();
            move |_, _| {
                let copy = |_| div().absolute().top_0().left_0().child(cached(&panel));
                div().children((0..copies.get()).map(copy))
            }
        });
        // The view keeps its node when either copy was the last to be drawn.
        for count in [2, 2, 1, 1, 2, 1, 1] {
            copies.set(count);
            root.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            cx.update(|window, _| node_id("Panel", window));
        }
    }
}
