//! PCBCraft's own interface as a workspace of SolidCraft's window: the real window code of both, no
//! window. It opens a board, moves a part, undoes and saves, and SolidCraft's design stays as it is.
//!
//! PCBCraft runs as the program does, so nothing of a person may be read or written: set
//! `PCBCRAFT_RECOVERY_DIR` and `SOLIDCRAFT_SETTINGS_DIR` to empty folders and `PCBCRAFT_BOARD` to a
//! project to copy. `HOSTED_PICTURES` names a folder for pictures.
use egui::{Color32, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use pcbcraft_app::{FramePainter, host::Hosted};
use serde_json::json;
use solidcraft_ui_egui::scenario::{Harness, rect_of};
use std::path::{Path, PathBuf};
use std::time::Duration;

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SIZE: [u32; 2] = [1700, 1000];
const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const PCBCRAFT: &str = "builtin:pcbcraft";

struct Window {
    h: Harness,
    painter: FramePainter,
    primitives: Vec<egui::ClippedPrimitive>,
    time: f64,
    tree: Option<egui::accesskit::TreeUpdate>,
}

impl Window {
    fn new() -> Self {
        let mut h = Harness::new();
        // A context whose textures are all seen from the start, for the pictures.
        h.ctx = egui::Context::default();
        solidcraft_ui_egui::fonts::setup_bundled_fonts(&h.ctx);
        h.app.home.open = false;
        Self { h, painter: FramePainter::default(), primitives: Vec::new(), time: 100.0, tree: None }
    }

    fn hosted(&mut self) -> Outcome<&mut Hosted> {
        solidcraft_ui_egui::pcbcraft::hosted(&mut self.h.app).ok_or_else(|| "PCBCraft is not there".into())
    }

    /// One frame of SolidCraft's window, as its shell runs it.
    fn frame(&mut self, events: Vec<Event>) -> Outcome {
        self.time += 0.05;
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(SIZE[0] as f32, SIZE[1] as f32))),
            max_texture_side: Some(8192),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let app = &mut self.h.app;
        app.raw_input_hook(&mut raw);
        let mut output = self.h.ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx());
            app.ui(ui);
        });
        self.painter.update(std::mem::take(&mut output.textures_delta))?;
        self.primitives = self.h.ctx.tessellate(output.shapes, output.pixels_per_point);
        if let Ok(hosted) = self.hosted()
            && let Some(tree) = hosted.take_tree()
        {
            self.tree = Some(tree);
        }
        Ok(())
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) -> Outcome {
        for _ in 0..1500 {
            self.frame(Vec::new())?;
            if done(self) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(format!("timed out: {what}; shown: {:?}", self.labels()).into())
    }

    fn settle(&mut self) -> Outcome {
        for _ in 0..8 {
            self.frame(Vec::new())?;
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    fn labels(&self) -> Vec<&str> {
        self.tree.iter().flat_map(|tree| &tree.nodes).filter_map(|(_, node)| node.label()).collect()
    }

    /// The host's points for each of PCBCraft's pixels.
    fn scale(&mut self) -> Outcome<f32> {
        let host = self.h.ctx.pixels_per_point();
        Ok(self.hosted()?.context().pixels_per_point() / host)
    }

    /// A named control of PCBCraft's interface, in the window's points.
    fn find(&mut self, label: &str) -> Outcome<Rect> {
        let bounds = self.tree.iter().flat_map(|tree| &tree.nodes).find(|(_, node)| node.label() == Some(label)).and_then(|(_, node)| node.bounds());
        let bounds = bounds.ok_or_else(|| format!("no `{label}` in {:?}", self.labels()))?;
        let (host, area) = (self.h.ctx.pixels_per_point(), self.hosted()?.area());
        let at = |x: f64, y: f64| area.min + vec2(x as f32, y as f32) / host;
        Ok(Rect::from_min_max(at(bounds.x0, bounds.y0), at(bounds.x1, bounds.y1)))
    }

    fn click(&mut self, at: Pos2) -> Outcome {
        self.frame(vec![Event::PointerMoved(at)])?;
        self.frame(vec![button(at, true)])?;
        self.frame(vec![button(at, false)])?;
        self.settle()
    }

    fn click_label(&mut self, label: &str) -> Outcome {
        let at = self.find(label)?.center();
        self.click(at)
    }

    fn click_handle(&mut self, name: &str) -> Outcome {
        let at = rect_of(name).ok_or_else(|| format!("SolidCraft shows no `{name}`"))?.center();
        self.click(at)
    }

    fn drag(&mut self, from: Pos2, by: egui::Vec2) -> Outcome {
        self.frame(vec![Event::PointerMoved(from)])?;
        self.frame(vec![button(from, true)])?;
        for step in 1..=10 {
            self.frame(vec![Event::PointerMoved(from + by * (step as f32 / 10.0))])?;
        }
        self.frame(vec![button(from + by, false)])?;
        self.settle()
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> Outcome {
        let press = |pressed| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
        self.frame(vec![Event::ModifiersChanged(modifiers), press(true)])?;
        self.frame(vec![press(false), Event::ModifiersChanged(Modifiers::NONE)])?;
        self.settle()
    }

    fn picture(&self, name: &str) -> Outcome {
        let image = self.painter.paint(SIZE, Color32::BLACK, &self.primitives)?;
        if let Some(folder) = std::env::var_os("HOSTED_PICTURES") {
            std::fs::write(Path::new(&folder).join(name), image.to_png()?)?;
        }
        Ok(())
    }

    /// Every placed part with its position in nanometres.
    fn parts(&mut self) -> Vec<(String, i64, i64)> {
        let Ok(hosted) = self.hosted() else { return Vec::new() };
        let board = hosted.app().session().project().and_then(|project| project.boards().next());
        board.iter().flat_map(|board| board.footprints()).map(|part| (part.id.clone(), part.position.x_nm, part.position.y_nm)).collect()
    }

    /// Where the board canvas shows a model point, in the window's points.
    fn on_screen(&mut self, x_nm: i64, y_nm: i64) -> Outcome<Pos2> {
        let canvas = self.find("PCB canvas")?;
        let scale = self.scale()?;
        let (_, [x, y]) = self.hosted()?.app().active_camera_2d().ok_or("no camera")?;
        let per_nm = self.hosted()?.points_per_nm().ok_or("no camera")? * scale;
        Ok(canvas.center() + vec2(x, y) * scale + vec2(x_nm as f32, y_nm as f32) * per_nm)
    }

    fn workspace(&self) -> &str {
        solidcraft_ui_egui::workspace::current_workspace(&self.h.app)
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

fn needed(name: &str) -> Outcome<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).ok_or_else(|| format!("set {name} first, see the top of this file").into())
}

#[test]
fn pcbcraft_is_a_workspace_that_edits_undoes_and_saves_a_board() -> Outcome {
    needed("PCBCRAFT_RECOVERY_DIR")?;
    let settings = needed("SOLIDCRAFT_SETTINGS_DIR")?;
    let folder = settings.join("board");
    std::fs::create_dir_all(&folder)?;
    let project = folder.join("board.pc");
    std::fs::copy(needed("PCBCRAFT_BOARD")?, &project)?;

    // A design with something to undo, which PCBCraft must leave alone.
    let mut window = Window::new();
    window.settle()?;
    let made = window.h.call("engine.execute", json!({"command": "solid.box", "params": {"length": 20, "width": 20, "height": 10}}));
    assert_eq!(made["ok"], json!(true), "{made}");
    window.settle()?;
    window.picture("1-design.png")?;
    let undo = window.h.app.session.undo.len();
    assert!(undo > 0, "the design has nothing to undo");
    let theme = solidcraft_theme::Environment::current();
    let design_text = solidcraft_ui_text::locales().len();

    // The workspace menu opens it, as a person does.
    window.click_handle("ribbon:workspace")?;
    window.click_handle(&format!("workspace:menu:{PCBCRAFT}"))?;
    assert_eq!(window.workspace(), PCBCRAFT);
    {
        let hosted = window.hosted()?;
        hosted.context().enable_accesskit();
        hosted.app_mut().preferences_mut().check_updates_automatically = false;
        hosted.app_mut().set_startup_project(project.clone());
    }
    window.until("the project opens", |window| !window.parts().is_empty())?;
    window.settle()?;
    if window.find("PCB canvas").is_err() {
        window.click_label("Choose workspace")?;
        window.click_label("PCB Layout")?;
        window.until("the board shows", |window| window.find("PCB canvas").is_ok())?;
    }
    window.settle()?;
    window.picture("2-board.png")?;

    // Move a part. A press can also land on something lying over a part, so try them in turn.
    let start = window.parts();
    let canvas = window.find("PCB canvas")?;
    let mut moved = None;
    for (id, x, y) in &start {
        let from = window.on_screen(*x, *y)?;
        if !canvas.shrink(80.0).contains(from) {
            continue;
        }
        window.drag(from, vec2(60.0, 40.0))?;
        let after = window.parts();
        if after != start {
            moved = Some((id.clone(), after));
            break;
        }
        window.key(Key::Escape, Modifiers::NONE)?;
    }
    let (id, after) = moved.ok_or("no part could be dragged")?;
    println!("moved {id}");
    window.picture("3-moved.png")?;

    // Save, undo, redo: PCBCraft's, not the design's.
    let old = std::fs::read(&project)?;
    window.key(Key::S, CTRL)?;
    window.until("the board is saved", |_| std::fs::read(&project).is_ok_and(|new| new != old))?;
    window.settle()?;
    window.key(Key::Z, CTRL)?;
    assert_eq!(window.parts(), start, "undo did not put the part back");
    window.key(Key::Y, CTRL)?;
    assert_eq!(window.parts(), after, "redo did not move the part again");
    window.key(Key::Z, CTRL)?;
    assert_eq!(window.h.app.session.undo.len(), undo, "a key meant for the board changed the design");
    assert_eq!(solidcraft_theme::Environment::current(), theme, "PCBCraft changed SolidCraft's theme");
    assert_eq!(solidcraft_ui_text::locales().len(), design_text, "PCBCraft's texts stayed installed");

    // Back to the design by its menu, and in again: the board is still open, with its changes.
    window.click_handle("ribbon:workspace")?;
    window.picture("4-menu.png")?;
    window.click_handle("workspace:menu:design")?;
    assert_eq!(window.workspace(), "design");
    window.settle()?;
    window.picture("5-design-again.png")?;
    window.key(Key::Z, CTRL)?;
    assert_eq!(window.h.app.session.undo.len(), undo - 1, "the design's undo no longer works");
    assert_eq!(window.parts(), start, "the design's undo reached the board");

    // Quitting asks about the board in PCBCraft's own question; Cancel keeps both open.
    window.h.app.session.discard_unsaved();
    solidcraft_ui_egui::documents::request_quit(&mut window.h.app);
    window.settle()?;
    assert_eq!(window.workspace(), PCBCRAFT, "the board to ask about is not shown");
    assert!(!window.h.app.quit_requested, "SolidCraft closes over unsaved work");
    window.picture("6-quit.png")?;
    window.click_label("Cancel")?;
    assert!(!window.h.app.quit_requested);
    assert_eq!(window.parts(), start);
    solidcraft_ui_egui::documents::request_quit(&mut window.h.app);
    window.settle()?;
    window.click_label("Don't Save")?;
    window.until("SolidCraft closes", |window| window.h.app.quit_requested)?;
    assert!(settings.join("pcbcraft.json").is_file(), "PCBCraft's settings were not kept");
    Ok(())
}
