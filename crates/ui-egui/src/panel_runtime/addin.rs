//! Docked panels of an add-in's workspace (feature `addins`). `crate::addins` keeps their trees;
//! this controller only places and draws them.
use sha2::{Digest, Sha256};
use solidcraft_engine::panels::*;

use super::production::ADDIN_PREFIX;
use super::*;
use crate::addins::Bridge;

/// How high a bottom panel starts: a few rows, and the part stays in view in a small window.
const BOTTOM_HEIGHT: f32 = 170.0;

/// The panel kind one add-in module has in every layout.
pub(super) fn kind_for(module: &str) -> PanelResult<PanelKind> {
    let mut hash = Sha256::new();
    hash.update(b"addin\0");
    hash.update(module.as_bytes());
    let digest: String = format!("{:x}", hash.finalize()).chars().take(40).collect();
    PanelKind::new(format!("{ADDIN_PREFIX}{digest}"))
}

pub(super) fn registration(module: &str, zone: Zone) -> PanelResult<PanelSpec> {
    let min_height = solidcraft_theme::Tokens::get().control_height;
    Ok(PanelSpec {
        kind: kind_for(module)?,
        title_key: "ui.plugin_panel_badge".into(),
        icon: crate::plugin_images::GENERIC.into(),
        allowed_zones: [Zone::Left, Zone::Right, Zone::Bottom, Zone::Floating].into_iter().collect(),
        default_zone: zone,
        min_size: Size { width: 240.0, height: min_height },
        // A bottom panel spans the window and takes its height from the view.
        default_size: Size { width: crate::prefs::DEFAULT_BROWSER_WIDTH + 40.0, height: if zone == Zone::Bottom { BOTTOM_HEIGHT } else { 420.0 } },
        max_size: Size { width: MAX_LOGICAL, height: MAX_LOGICAL },
        edge_rule: EdgeRule::None,
        surface: PanelSurface::Translucent,
        features: PanelFeatures { popout: false, ..Default::default() },
        side_height_policy: SideHeightPolicy::Content,
        fixed_bottom_height: None,
        bottom_always_open: false,
        header_actions: Vec::new(),
        text_heavy: true,
    })
}

pub(super) fn binding(module: &str, bridge: &Bridge) -> ControllerBinding {
    let module = module.to_owned();
    let bridge = bridge.clone();
    ControllerBinding {
        ownership: Ownership::Application,
        create: Box::new(move |_, _| Ok(Box::new(AddinController { module: module.clone(), bridge: bridge.clone() }))),
    }
}

/// One add-in panel in a section of its own, in its zone's column.
pub(super) fn dock(layout: &mut Layout, registry: &PanelRegistry, kind: PanelKind, zone: Zone) -> PanelResult<()> {
    let instance = InstanceId::new(kind.0.clone())?;
    let mut size = registry.get(&kind)?.default_size;
    let section = SectionId::new(&instance.0)?;
    let location = SectionLocation::Dock { zone };
    // Panels docked on one side share its column, one under the other, at its width.
    let column = if !zone.side() {
        None
    } else if let Some(column) = layout.columns.iter().find(|column| column.zone == zone) {
        size.width = column.width;
        Some(column.id.clone())
    } else {
        let id = ColumnId(kind.0.clone());
        layout.columns.push(Column { id: id.clone(), zone, width: size.width });
        Some(id)
    };
    layout.instances.push(PanelInstance {
        id: instance.clone(),
        kind,
        requested_open: true,
        memory: PlacementMemory {
            section: section.clone(),
            location: location.clone(),
            section_index: layout.sections.len(),
            tab_index: 0,
            size,
            collapsed: false,
            column: column.clone(),
            column_index: 0,
            column_width: column.as_ref().map(|_| size.width),
            weight: 1.0,
            preferred_extent: None,
            extent_priority: 0,
        },
        default_extent: None,
    });
    layout.sections.push(Section {
        id: section,
        location,
        tabs: vec![instance.clone()],
        active: instance,
        size,
        collapsed: false,
        column,
        weight: 1.0,
        preferred_extent: None,
        extent_priority: 0,
    });
    Ok(())
}

struct AddinController {
    module: String,
    bridge: Bridge,
}

impl PanelController for AddinController {
    fn availability(&self, _owner: &ContentOwner, _models: &dyn PanelModels) -> Availability {
        Availability::Available
    }
    fn update(&mut self, _owner: &ContentOwner, _services: &mut ContentServices<'_>) -> PanelResult<()> {
        Ok(())
    }
    fn presentation(&self) -> PanelPresentation {
        PanelPresentation {
            title: self.bridge.title(&self.module),
            icon: crate::plugin_images::GENERIC.into(),
            status: None,
            attention: false,
            actions: Vec::new(),
            menu_heading: None,
        }
    }
    fn prepare_lifecycle(&self, _event: &LifecycleEvent) -> PanelResult<()> {
        Ok(())
    }
    fn lifecycle(&mut self, _event: &LifecycleEvent) {}
    fn render(&mut self, slot: ContentSlot, ui: &mut egui::Ui, context: &PanelContext, _services: &mut ContentServices<'_>) -> PanelResult<()> {
        if matches!(slot, ContentSlot::Body | ContentSlot::Inline) {
            let live = !context.preview_geometry;
            ui.push_id((&context.workspace.0, &self.module), |ui| self.bridge.draw(ui, &self.module, live));
        }
        Ok(())
    }
    fn action(&mut self, _owner: &ContentOwner, _action: &ControlId, _services: &mut ContentServices<'_>) -> PanelResult<()> {
        Err(error(Rule::Capability, "add-in panel has no header actions"))
    }
}
