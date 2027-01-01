//! PCBCraft's own interface as a workspace of SolidCraft's window: the real window code of both, no
//! window. A design keeps its board: it is edited, saved and opened with the design, and its part of the model
//! follows it. A project file in a tab of its own is edited and saved, and the design stays as it is.
//!
//! PCBCraft runs as the program does, so nothing of a person may be read or written: set
//! `PCBCRAFT_RECOVERY_DIR` and `SOLIDCRAFT_SETTINGS_DIR` to empty folders and `PCBCRAFT_BOARD` to a
//! project to copy. `HOSTED_PICTURES` names a folder for pictures.
use egui::{Color32, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use pcbcraft_app::{FramePainter, board_snapshot::Image, host::Hosted};
use serde_json::json;
use solidcraft_ui_egui::scenario::{Harness, handle_at, rect_of};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SIZE: [u32; 2] = [1700, 1000];
const SIZE_3D: [u32; 2] = [1600, 1000];
const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const PCBCRAFT: &str = "builtin:pcbcraft";
const PCBCRAFT_LOGO: &[u8] = include_bytes!("../src/pcbcraft/logo.png");
/// A place in the logo's green board and one in its gold board, in parts of its side.
const PCBCRAFT_COLOURS: [(f32, f32); 2] = [(0.5, 0.3), (0.3, 0.55)];

struct Window {
    h: Harness,
    painter: FramePainter,
    /// Every texture the painter was given.
    textures: HashSet<egui::TextureId>,
    primitives: Vec<egui::ClippedPrimitive>,
    time: f64,
    tree: Option<egui::accesskit::TreeUpdate>,
}

impl Window {
    fn new() -> Self {
        // What another test left unsaved would be offered in a tab.
        if let Some(settings) = std::env::var_os("SOLIDCRAFT_SETTINGS_DIR") {
            let _ = std::fs::remove_dir_all(Path::new(&settings).join("pcbcraft/recovery"));
        }
        Self::again()
    }

    /// As after an earlier run.
    fn again() -> Self {
        // In its one context from the first frame on: a texture's number means another picture in another one.
        let mut h = Harness::new_to_paint();
        h.app.home.open = false;
        Self { h, painter: FramePainter::default(), textures: HashSet::new(), primitives: Vec::new(), time: 100.0, tree: None }
    }

    fn hosted(&mut self) -> Outcome<&mut Hosted> {
        solidcraft_ui_egui::pcbcraft::hosted(&mut self.h.app).ok_or_else(|| "PCBCraft is not there".into())
    }

    /// One frame of SolidCraft's window, as its shell runs it.
    fn frame(&mut self, events: Vec<Event>) -> Outcome {
        // The harness runs frames of its own, so the clock may be further on. It never goes back.
        self.time = self.time.max(self.h.ctx.input(|i| i.time)) + 0.05;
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
        // First those of the frames the harness ran since.
        let mut deltas = self.h.take_textures();
        deltas.push(std::mem::take(&mut output.textures_delta));
        for delta in deltas {
            self.textures.extend(delta.set.keys());
            self.painter.update(delta)?;
        }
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

    /// Presses `name` and stops before the frame in which PCBCraft would do what it was asked: Save As opens the
    /// system's dialog there.
    fn press_handle(&mut self, name: &str) -> Outcome {
        let at = place_of(name)?;
        self.frame(vec![Event::PointerMoved(at)])?;
        self.frame(vec![button(at, true)])?;
        self.frame(vec![button(at, false)])
    }

    fn click_handle(&mut self, name: &str) -> Outcome {
        let at = place_of(name)?;
        self.click(at)
    }

    /// Picks a row of the menu of the tab at `index`.
    fn tab_menu(&mut self, index: usize, row: &str) -> Outcome {
        let at = rect_of(&format!("tab:design:{index}")).ok_or("no such tab")?.left_center() + vec2(24.0, 0.0);
        let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(at)])?;
        self.frame(vec![press(true)])?;
        self.frame(vec![press(false)])?;
        self.settle()?;
        self.click_handle(&format!("tab_menu:{row}"))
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

    /// After something only a design has was started over a board: PCBCraft is in view and a message, which can be
    /// closed, says why it was not done. Not for Save As (`refused` is false), which the board has too.
    fn says_why_not(&mut self, refused: bool) -> Outcome {
        if !refused {
            return Ok(());
        }
        self.settle()?;
        if self.workspace() != PCBCRAFT {
            return Err(format!("`{}` is in view", self.workspace()).into());
        }
        if self.h.app.status.is_none() {
            return Err("no message says why it was not done".into());
        }
        if rect_of("toast").is_none() {
            return Err(format!("the message is not shown, start page open: {}, {:?}", self.h.app.home.open, self.h.app.status).into());
        }
        self.picture("refused.png")?;
        self.click_handle("toast:status:close")?;
        if self.h.app.status.is_some() { Err("the message cannot be closed over a board".into()) } else { Ok(()) }
    }

    /// The window as it was painted last. Nothing in it may use a texture the painter never got: that would
    /// be a white square here and not in the program.
    fn picture(&self, name: &str) -> Outcome<Image> {
        for primitive in &self.primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive
                && matches!(mesh.texture_id, egui::TextureId::Managed(_))
                && !self.textures.contains(&mesh.texture_id)
            {
                return Err(format!("{name}: {:?} at {:?} was never given to the painter", mesh.texture_id, mesh.calc_bounds()).into());
            }
        }
        let image = self.painter.paint(SIZE, Color32::BLACK, &self.primitives)?;
        if let Some(folder) = std::env::var_os("HOSTED_PICTURES") {
            std::fs::write(Path::new(&folder).join(name), image.to_png()?)?;
        }
        Ok(image)
    }

    /// The design's bodies as the 3D view draws them, seen from where the window looks. [`Self::picture`]
    /// leaves the 3D view empty: the graphics card draws it, and [`FramePainter`] does not use one.
    fn model_picture(&mut self, folder: &Path, name: &str) -> Outcome {
        solidcraft_engine::capture::install(std::sync::Arc::new(|scene, cam, width, height| {
            let (rgba, renderer) = solidcraft_gpu::env::headless_rgba(scene, cam, width, height)?;
            Ok(solidcraft_engine::capture::Picture { rgba, renderer })
        }));
        let path = std::env::var_os("HOSTED_PICTURES").map_or_else(|| folder.to_owned(), PathBuf::from).join(name);
        let asked = json!({"path": path.to_string_lossy(), "width": SIZE_3D[0], "height": SIZE_3D[1], "fit": true, "grid": false, "axes": false});
        let drawn = self.h.call("ui.render", asked);
        assert_eq!(drawn["ok"], json!(true), "{drawn}");
        let image = Image::from_png(&std::fs::read(&path)?)?;
        let ground = image.pixel(0, 0).ok_or("no picture")?;
        let apart = |pixel: [u8; 4]| pixel.iter().zip(ground).any(|(a, b)| a.abs_diff(b) > 40);
        let model =
            (0..SIZE_3D[1]).flat_map(|y| (0..SIZE_3D[0]).map(move |x| (x, y))).filter(|(x, y)| image.pixel(*x, *y).is_some_and(apart)).count();
        assert!(model > 20_000, "the picture shows no model: {model} pixels differ from its background");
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

    /// Opens the board of the design from the workspace menu, as a person does.
    fn open_workspace(&mut self) -> Outcome {
        self.click_handle("ribbon:workspace")?;
        self.click_handle(&format!("workspace:menu:{PCBCRAFT}"))?;
        assert_eq!(self.workspace(), PCBCRAFT, "{:?}", self.h.app.status);
        let hosted = self.hosted()?;
        hosted.context().enable_accesskit();
        hosted.app_mut().preferences_mut().check_updates_automatically = false;
        self.settle()
    }

    /// Opens `project` in a tab of its own.
    fn open_board(&mut self, project: &Path) -> Outcome {
        self.agent("pcbcraft.own_tab", json!({}))??;
        assert_eq!(self.workspace(), PCBCRAFT);
        let hosted = self.hosted()?;
        hosted.context().enable_accesskit();
        hosted.app_mut().preferences_mut().check_updates_automatically = false;
        hosted.app_mut().set_startup_project(project.to_owned());
        self.until("the project opens", |window| !window.parts().is_empty())?;
        self.settle()?;
        self.show_board()
    }

    fn show_board(&mut self) -> Outcome {
        if self.find("PCB canvas").is_err() {
            self.click_label("Choose workspace")?;
            self.click_label("PCB Layout")?;
            self.until("the board shows", |window| window.find("PCB canvas").is_ok())?;
        }
        self.settle()
    }

    /// Drags a part a little; where the parts are then. A press can also land on something lying over a part, so
    /// it tries them in turn.
    fn move_a_part(&mut self) -> Outcome<Vec<(String, i64, i64)>> {
        let start = self.parts();
        let canvas = self.find("PCB canvas")?;
        for (_, x, y) in &start {
            let from = self.on_screen(*x, *y)?;
            if !canvas.shrink(80.0).contains(from) {
                continue;
            }
            self.drag(from, vec2(60.0, 40.0))?;
            let after = self.parts();
            if after != start {
                return Ok(after);
            }
            self.key(Key::Escape, Modifiers::NONE)?;
        }
        Err("no part could be dragged".into())
    }

    /// A design with a box, saved at `path`, and one more box that is not saved.
    fn make_design(&mut self, path: &Path) -> Outcome {
        self.settle()?;
        self.box_of(20)?;
        let saved = self.h.call("engine.execute", json!({"command": "file.save", "params": {"path": path.to_string_lossy()}}));
        assert_eq!(saved["ok"], json!(true), "{saved}");
        self.box_of(8)?;
        assert!(self.h.app.session.is_dirty());
        self.settle()
    }

    fn box_of(&mut self, size: u32) -> Outcome {
        let made = self.h.call("engine.execute", json!({"command": "solid.box", "params": {"length": size, "width": size, "height": size}}));
        assert_eq!(made["ok"], json!(true), "{made}");
        Ok(())
    }

    /// Runs `command` as an agent does, through SolidCraft's own server, while the window goes on.
    fn agent(&mut self, command: &str, params: serde_json::Value) -> Outcome<Result<serde_json::Value, String>> {
        let (answer, _) = self.h.call_queued("engine.execute", json!({"command": command, "params": params}));
        let refused = || answer["error"].as_str().unwrap_or_default().to_owned();
        Ok(if answer["ok"] == true { Ok(answer["result"].clone()) } else { Err(refused()) })
    }

    fn workspace(&self) -> &str {
        solidcraft_ui_egui::workspace::current_workspace(&self.h.app)
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// Where SolidCraft shows the control `name`. Some say only where to click.
fn place_of(name: &str) -> Outcome<Pos2> {
    rect_of(name).map(|rect| rect.center()).or_else(|| handle_at(name)).ok_or_else(|| format!("SolidCraft shows no `{name}`").into())
}

/// The control `name` shows `logo` itself: the colours it has at `places` are there, each on several pixels.
/// A plain square or another program's picture fails.
fn shows_logo(image: &Image, name: &str, logo: &[u8], places: &[(f32, f32)]) -> Outcome {
    let area = rect_of(name).ok_or_else(|| format!("SolidCraft shows no `{name}`"))?;
    let logo = Image::from_png(logo)?;
    for (x, y) in places {
        let wanted = logo.pixel((x * logo.width() as f32) as u32, (y * logo.height() as f32) as u32).ok_or("outside the logo")?;
        let like = |pixel: [u8; 4]| pixel.iter().zip(wanted).take(3).all(|(a, b)| a.abs_diff(b) <= 24);
        let columns = area.left() as u32..area.right() as u32;
        let found = (area.top() as u32..area.bottom() as u32)
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .filter(|(x, y)| image.pixel(*x, *y).is_some_and(like))
            .count();
        assert!(found >= 4, "`{name}` does not show its logo: {found} pixels are like {wanted:?}");
    }
    Ok(())
}

/// What an installed PCBCraft may own here: its recovery folder, and its folder in the user's local data.
fn of_an_installed_pcbcraft() -> Outcome<(Vec<std::ffi::OsString>, bool)> {
    let mut entries = Vec::new();
    if let Ok(folder) = std::fs::read_dir(needed("PCBCRAFT_RECOVERY_DIR")?) {
        for entry in folder {
            entries.push(entry?.file_name());
        }
    }
    entries.sort();
    let local = std::env::var_os("LOCALAPPDATA").is_some_and(|folder| PathBuf::from(folder).join("PCBcraft").exists());
    Ok((entries, local))
}

fn needed(name: &str) -> Outcome<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).ok_or_else(|| format!("set {name} first, see the top of this file").into())
}

#[test]
fn pcbcraft_is_a_workspace_that_edits_undoes_and_saves_a_board() -> Outcome {
    let installed = of_an_installed_pcbcraft()?;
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

    window.open_board(&project)?;
    let picture = window.picture("2-board.png")?;
    shows_logo(&picture, "ribbon:workspace", PCBCRAFT_LOGO, &PCBCRAFT_COLOURS)?;
    shows_logo(&picture, "tab:design:1", PCBCRAFT_LOGO, &PCBCRAFT_COLOURS[..1])?;

    let start = window.parts();
    let after = window.move_a_part()?;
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
    assert!(settings.join("pcbcraft/recovery").is_dir(), "no recovery and history beside SolidCraft's settings");
    assert_eq!(of_an_installed_pcbcraft()?, installed, "the folders of an installed PCBCraft were written to");
    Ok(())
}

/// A folder of this test with a copy of the board.
fn board_in(name: &str) -> Outcome<(PathBuf, PathBuf)> {
    needed("PCBCRAFT_RECOVERY_DIR")?;
    let folder = needed("SOLIDCRAFT_SETTINGS_DIR")?.join(name);
    std::fs::create_dir_all(&folder)?;
    let project = folder.join("board.pc");
    std::fs::copy(needed("PCBCRAFT_BOARD")?, &project)?;
    Ok((folder, project))
}

/// A design that is still being rebuilt is replaced when that is done, and a board drawn on it would go with it.
#[test]
fn a_design_being_rebuilt_has_no_board_yet() -> Outcome {
    let (folder, _) = board_in("rebuilt")?;
    let mut window = Window::new();
    window.make_design(&folder.join("design.sc"))?;
    window.h.app.session.provisional = true;
    window.click_handle("ribbon:workspace")?;
    window.click_handle(&format!("workspace:menu:{PCBCRAFT}"))?;
    assert_eq!(window.workspace(), "design");
    let status = format!("{:?}", window.h.app.status);
    assert!(status.contains("rebuilt"), "{status}");
    window.h.app.session.provisional = false;
    window.open_workspace()
}

/// A save of the design that waits for its board's part stays the design's, though a project file's tab comes to
/// the front before the part is done.
#[test]
fn a_save_that_waits_is_the_designs_whatever_tab_is_in_front() -> Outcome {
    let (folder, project) = board_in("late-save")?;
    let (_, inside) = board_in("late-save-inside")?;
    let design = folder.join("design.sc");
    let mut window = Window::new();
    window.make_design(&design)?;
    window.open_board(&project)?;
    window.hosted()?.apply("project.rename", &json!({"name": "Not saved"}))?;
    window.settle()?;
    window.click_handle("tab:design:0")?;
    window.open_workspace()?;
    let open = json!({"command": "file.open", "params": {"path": inside.to_string_lossy()}, "inspect": false});
    window.agent("pcbcraft.execute", open)??;
    window.until("the board is there", |window| !window.parts().is_empty())?;

    let (design_file, project_file) = (std::fs::read(&design)?, std::fs::read(&project)?);
    solidcraft_ui_egui::toolbar::save(&mut window.h.app);
    assert_eq!(std::fs::read(&design)?, design_file, "the save does not wait for the part");
    window.agent("pcbcraft.own_tab", json!({}))??;
    assert_eq!(window.workspace(), PCBCRAFT);
    assert!(window.h.app.session.is_dirty(), "the save was done before the tab came to the front");
    window.until("the design is saved", |window| !window.h.app.session.is_dirty())?;
    window.settle()?;
    assert_eq!(window.workspace(), PCBCRAFT, "the tab in front changed");
    assert!(std::fs::read(&design)? != design_file, "the design was not written");
    assert_eq!(std::fs::read(&project)?, project_file, "the project file was written");
    assert!(window.hosted()?.unsaved(), "the project counts as saved");
    Ok(())
}

/// File > Open gives PCBCraft's file to PCBCraft, Save All saves it with the designs, and after a run that ended
/// without a word its last change is offered again.
#[test]
fn a_project_file_opens_in_its_own_tab_and_comes_back_after_a_crash() -> Outcome {
    let (_, project) = board_in("left-over")?;
    let mut window = Window::new();
    window.h.app.open_chosen_file(&project.to_string_lossy());
    window.until("the project opens", |window| !window.parts().is_empty())?;
    assert_eq!(window.workspace(), PCBCRAFT);

    let before = std::fs::read(&project)?;
    window.hosted()?.apply("project.rename", &json!({"name": "Saved with all"}))?;
    window.settle()?;
    solidcraft_ui_egui::toolbar::save_all(&mut window.h.app);
    window.until("Save All", |window| window.hosted().is_ok_and(|hosted| !hosted.has_work()))?;
    assert!(std::fs::read(&project)? != before, "Save All left the board out");

    window.hosted()?.apply("project.rename", &json!({"name": "Last change"}))?;
    for _ in 0..50 {
        window.frame(Vec::new())?;
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(window);

    let mut window = Window::again();
    window.until("its tab is there again", |_| place_of("tab:design:1").is_ok())?;
    window.agent("pcbcraft.own_tab", json!({}))??;
    window.hosted()?.context().enable_accesskit();
    window.until("PCBCraft offers it", |window| window.labels().contains(&"Recover"))?;
    window.click_label("Recover")?;
    window.until("the last change is there", |window| {
        window.hosted().is_ok_and(|hosted| hosted.app().session().project().is_some_and(|project| project.name == "Last change"))
    })
}

/// Save, Undo, Redo and the File menu are the tab's in front, by button, key and menu row. The other
/// document keeps its file, its history and its unsaved mark each time.
#[test]
fn the_bar_acts_on_the_tab_in_front_only() -> Outcome {
    let (folder, project) = board_in("tabs")?;
    let design = folder.join("design.solidcraft");
    let mut window = Window::new();
    window.make_design(&design)?;
    let design_file = std::fs::read(&design)?;
    let steps = |window: &Window| (window.h.app.session.undo.len(), window.h.app.session.redo.len(), window.h.app.session.is_dirty());
    let before = steps(&window);
    assert!(before.0 >= 2 && before.2);

    window.open_board(&project)?;
    let start = window.parts();
    let moved = window.move_a_part()?;
    assert!(window.hosted()?.unsaved());
    let board_file = std::fs::read(&project)?;

    // The board in front, by button. The keys work on after a click on the bar.
    window.click_handle("appbar:undo")?;
    assert_eq!(window.parts(), start, "the button did not undo the board");
    window.key(Key::Y, CTRL)?;
    assert_eq!(window.parts(), moved, "after a click on the bar the keys went nowhere");
    window.click_handle("appbar:undo")?;
    window.click_handle("appbar:redo")?;
    assert_eq!(window.parts(), moved);
    window.click_handle("appbar:save")?;
    window.until("the board is saved", |_| std::fs::read(&project).is_ok_and(|new| new != board_file))?;
    window.until("the board counts as saved", |window| window.hosted().is_ok_and(|hosted| !hosted.unsaved()))?;
    assert_eq!(steps(&window), before, "a button meant for the board changed the design");
    assert_eq!(std::fs::read(&design)?, design_file, "the board's Save wrote the design");

    // The File menu lists the board's rows, and Save there is the board's as well.
    let moved = window.move_a_part()?;
    let board_file = std::fs::read(&project)?;
    window.click_handle("appbar:file")?;
    window.picture("tabs-1-file.png")?;
    for design_row in ["menu:file.menu.insert", "menu:revert", "menu:new_drawing"] {
        assert!(rect_of(design_row).is_none(), "the board's File menu shows the design's `{design_row}`");
    }
    assert!(rect_of("menu:pcbcraft:file:quit").is_none() && rect_of("menu:quit").is_some());
    window.click_handle("menu:pcbcraft:file:save")?;
    window.until("the board is saved again", |_| std::fs::read(&project).is_ok_and(|new| new != board_file))?;
    window.until("the board counts as saved", |window| window.hosted().is_ok_and(|hosted| !hosted.unsaved()))?;

    // A command meant for the design does nothing while it is behind the board.
    for command in ["solid.box", "ui.toggle_visibility", "ui.dialog_ok", "timeline.delete", "edit.repeat"] {
        window.h.app.start(command);
    }
    window.h.app.start("edit.undo");
    window.settle()?;
    assert_ne!(window.parts(), moved, "Undo is the board's");
    assert_eq!(steps(&window), before, "a command reached the design behind the board");
    window.click_handle("appbar:redo")?;
    let board_file = std::fs::read(&project)?;

    // The design in front.
    window.click_handle("tab:design:0")?;
    assert_eq!(window.workspace(), "design");
    window.picture("tabs-2-design.png")?;
    window.click_handle("appbar:undo")?;
    assert_eq!(window.h.app.session.undo.len(), before.0 - 1);
    window.key(Key::Y, CTRL)?;
    assert_eq!(steps(&window), before);
    assert_eq!(window.parts(), moved, "the design's Undo reached the board");
    window.click_handle("appbar:save")?;
    window.until("the design is saved", |window| !window.h.app.session.is_dirty())?;
    assert_ne!(std::fs::read(&design)?, design_file);
    assert_eq!(std::fs::read(&project)?, board_file, "the design's Save wrote the board");

    // Save from the menu of the tab that is not in front: that tab's document, and it comes to the front.
    window.box_of(5)?;
    let design_file = std::fs::read(&design)?;
    window.click_handle("tab:design:1")?;
    assert_eq!(window.workspace(), PCBCRAFT);
    window.move_a_part()?;
    window.tab_menu(0, "ui.saveTab")?;
    window.until("the design is saved from its tab", |_| std::fs::read(&design).is_ok_and(|new| new != design_file))?;
    // The file is written beside the window, which hears of it a frame later and takes no edit until then.
    window.until("the design's save ends", |window| !window.h.app.session.is_dirty())?;
    assert_eq!(window.workspace(), "design");
    assert_eq!(std::fs::read(&project)?, board_file, "the design's tab saved the board");
    let design_file = std::fs::read(&design)?;
    window.box_of(6)?;
    window.tab_menu(1, "ui.saveTab")?;
    window.until("the board is saved from its tab", |_| std::fs::read(&project).is_ok_and(|new| new != board_file))?;
    assert_eq!(window.workspace(), PCBCRAFT);
    assert_eq!(std::fs::read(&design)?, design_file, "the board's tab saved the design");
    assert!(window.h.app.session.is_dirty());

    // Close All Tabs, cancelled at the design: both stay, though the board has nothing to ask about.
    assert!(!window.hosted()?.unsaved());
    window.tab_menu(0, "ui.closeAllTabs")?;
    assert_eq!(window.workspace(), "design", "the question about the design is behind the board");
    window.h.step(&json!({"click": {"handle": "dialog:Cancel"}}))?;
    window.settle()?;
    assert!(window.hosted().is_ok() && window.h.app.session.is_dirty(), "a cancelled close closed a tab");

    // Closing the board asks in PCBCraft's dialog, about the board only.
    window.click_handle("tab:design:1")?;
    window.move_a_part()?;
    let board_file = std::fs::read(&project)?;
    window.tab_menu(1, "ui.closeTab")?;
    window.picture("tabs-3-close.png")?;
    window.click_label("Cancel")?;
    assert_eq!(window.workspace(), PCBCRAFT);
    assert!(window.hosted()?.unsaved());
    window.tab_menu(1, "ui.closeTab")?;
    window.click_label("Don't Save")?;
    window.until("the board's tab closes", |window| window.hosted().is_err())?;
    window.settle()?;
    assert_eq!(window.workspace(), "design");
    assert!(rect_of("tab:design:1").is_none());
    assert_eq!(std::fs::read(&project)?, board_file);
    assert!(window.h.app.session.is_dirty(), "closing the board touched the design");
    Ok(())
}

/// One bar, two equal workspace buttons side by side, and SolidCraft's colours in PCBCraft, also after they change.
#[test]
fn pcbcraft_looks_like_a_part_of_the_window() -> Outcome {
    let (_, project) = board_in("look")?;
    let mut window = Window::new();
    window.settle()?;
    window.open_board(&project)?;
    for own in ["Home", "Save Project", "Quit"] {
        assert!(window.find(own).is_err(), "PCBCraft still draws its own `{own}`");
    }
    for docked in [false, true] {
        window.h.app.ui.layout = if docked { solidcraft_ui_kit::LayoutMode::Docked } else { solidcraft_ui_kit::LayoutMode::Floating };
        window.settle()?;
        let ours = rect_of("ribbon:workspace").ok_or("no workspace button")?;
        let theirs = rect_of("pcbcraft:workspace").ok_or("PCBCraft shows no workspace button")?;
        assert!((ours.size() - theirs.size()).length() < 0.1, "{ours:?} and {theirs:?}");
        assert!((ours.width() - 104.0).abs() < 0.1 && (ours.top() - theirs.top()).abs() < 0.1);
        let gap = theirs.left() - ours.right();
        assert!((-0.1..=8.1).contains(&gap), "{gap} points between the buttons");
        window.picture(if docked { "look-docked.png" } else { "look-floating.png" })?;
    }
    // The button that lies over PCBCraft takes its own clicks.
    window.click_handle("ribbon:workspace")?;
    let picture = window.picture("look-menu.png")?;
    shows_logo(&picture, &format!("workspace:menu:{PCBCRAFT}"), PCBCRAFT_LOGO, &PCBCRAFT_COLOURS)?;
    if rect_of("workspace:menu:builtin:fieldcraft").is_some() {
        let logo = include_bytes!("../../fieldcraft/logo.png");
        shows_logo(&picture, "workspace:menu:builtin:fieldcraft", logo, &[(0.25, 0.45), (0.12, 0.5)])?;
    }
    window.click_handle("workspace:menu:design")?;
    assert_eq!(window.workspace(), "design");
    window.click_handle("tab:design:1")?;

    for dark in [false, true] {
        window.h.app.preferences.theme = if dark { "dark" } else { "light" }.to_owned();
        window.h.app.ui.dark = dark;
        window.settle()?;
        assert_eq!(solidcraft_theme::is_dark(), dark, "SolidCraft's theme did not change");
        let fill = window.hosted()?.context().global_style().visuals.panel_fill;
        assert_eq!(fill, window.h.ctx.global_style().visuals.panel_fill, "PCBCraft keeps colours of its own");
        let picture = window.picture(if dark { "look-dark.png" } else { "look-light.png" })?;
        shows_logo(&picture, "ribbon:workspace", PCBCRAFT_LOGO, &PCBCRAFT_COLOURS)?;
    }
    Ok(())
}

/// An agent reaches PCBCraft through SolidCraft's server alone, with the design in front.
#[test]
fn an_agent_edits_a_board_and_puts_it_into_the_design() -> Outcome {
    let (folder, project) = board_in("agent")?;
    let mut window = Window::new();
    window.make_design(&folder.join("design.solidcraft"))?;
    let steps = window.h.app.session.undo.len();
    assert_eq!(window.agent("pcbcraft.status", json!({}))??["started"], false);
    let found = window.agent("pcbcraft.list_commands", json!({"filter": "undo"}))??;
    assert!(found.to_string().contains("edit.undo"), "{found}");
    assert_eq!(window.workspace(), "design", "a tool showed PCBCraft");

    window.open_board(&project)?;
    let status = window.agent("pcbcraft.status", json!({}))??;
    assert_eq!((&status["of"], &status["project"]["has_board"]), (&json!("project_file"), &json!(true)), "{status}");
    let name = window.hosted()?.app().session().project().ok_or("no project")?.name.clone();
    let rename = |to: &str| json!({"command": "project.rename", "params": {"name": to}, "inspect": false});
    window.agent("pcbcraft.execute", rename("By an agent"))??;
    assert_eq!(window.agent("pcbcraft.status", json!({}))??["project"]["name"], "By an agent");
    assert_eq!(window.h.app.session.undo.len(), steps, "the board's edit reached the design");
    window.agent("pcbcraft.execute", json!({"command": "edit.undo", "inspect": false}))??;
    assert_eq!(window.hosted()?.app().session().project().ok_or("no project")?.name, name);
    let refused = window.agent("pcbcraft.execute", json!({"command": "no.such_command"}))?.unwrap_err();
    assert!(refused.starts_with("pcbcraft.execute: ") && refused.contains('['), "{refused}");
    let archive = json!({"command": "file.archive_folder", "params": {"path": folder.join("a.pc").to_string_lossy(), "trash_source": true}});
    let refused = window.agent("pcbcraft.execute", archive)?.unwrap_err();
    assert!(refused.contains("Trash") && !folder.join("a.pc").exists(), "{refused}");

    // A board without a finished thickness is refused, not guessed, and the refusal says how to state it.
    let refused = window.agent("pcbcraft.to_design", json!({}))?.unwrap_err();
    assert!(refused.contains("thickness") && refused.contains("pcb.set_board_setup"), "{refused}");
    assert_eq!(window.h.app.session.undo.len(), steps);
    let found = window.agent("pcbcraft.inspect_project", json!({}))??;
    let mut setup = found["project"]["board"]["setup"].clone();
    assert!(setup["stackup"].is_object(), "no board setup: {setup}");
    setup["stackup"]["finished_thickness_nm"] = json!(1_600_000);
    let stated = json!({"setup": setup, "expected_revision": found["revision"]});
    window.agent("pcbcraft.execute", json!({"command": "pcb.set_board_setup", "params": stated, "inspect": false}))??;

    // Then the board and its parts are in the design, as one undo step.
    let bodies = window.h.app.session.model.state().bodies.len();
    let inserted = window.agent("pcbcraft.to_design", json!({}))??;
    assert_eq!(inserted["board"]["thickness_nm"], 1_600_000, "{inserted}");
    assert_eq!(window.h.app.session.undo.len(), steps + 1, "one undo step");
    let now = window.h.app.session.model.state().bodies.len();
    assert!(now > bodies + 1, "{now} bodies after {bodies}: {inserted}");
    // With the design in front the same tools are about the design's own board, which is another one.
    window.click_handle("tab:design:0")?;
    window.agent("pcbcraft.execute", rename("Of the design"))??;
    let status = window.agent("pcbcraft.status", json!({}))??;
    assert_eq!((&status["of"], &status["project"]["name"]), (&json!("design"), &json!("Of the design")), "{status}");
    assert_eq!(window.agent("pcbcraft.boards", json!({}))??["boards"][0]["name"], "Of the design");
    assert_eq!(window.workspace(), "design");
    window.settle()?;
    window.picture("agent-board-in-design.png")?;
    window.model_picture(&folder, "agent-board-in-3d.png")
}

/// PCB Workspace on a design: the board is the design's own. It is in the same tab, is saved and opened with the
/// design, never goes with the design's Undo, and its part of the model follows it in one component.
#[test]
fn a_design_keeps_its_board_and_shows_it_in_the_model() -> Outcome {
    let (folder, project) = board_in("in-design")?;
    let design = folder.join("design.sc");
    let mut window = Window::new();
    window.make_design(&design)?;
    let saved = window.h.call("engine.execute", json!({"command": "file.save", "params": {}}));
    assert_eq!(saved["ok"], json!(true), "{saved}");
    let bodies = |window: &Window| window.h.app.session.model.state().bodies.len();
    let kept = |window: &Window| window.h.app.session.doc.plugin_data.keys().filter(|key| key.ends_with(".pc")).count();
    let components = |window: &Window| window.h.app.session.doc.components.iter().map(|component| component.id).collect::<Vec<_>>();
    let (own_bodies, own_components) = (bodies(&window), components(&window));

    // Looking at an empty board changes nothing, and no second tab opens.
    window.open_workspace()?;
    window.picture("in-design-1-new.png")?;
    assert!(rect_of("tab:design:1").is_none(), "the board has a tab of its own");
    assert!(!window.h.app.session.is_dirty() && kept(&window) == 0);

    // A board from a project file becomes the design's; the file is not written any more.
    let file = std::fs::read(&project)?;
    let open = json!({"command": "file.open", "params": {"path": project.to_string_lossy()}, "inspect": false});
    window.agent("pcbcraft.execute", open)??;
    window.until("the board is there", |window| !window.parts().is_empty())?;
    window.show_board()?;
    let found = window.agent("pcbcraft.inspect_project", json!({}))??;
    let mut setup = found["project"]["board"]["setup"].clone();
    setup["stackup"]["finished_thickness_nm"] = json!(1_600_000);
    let stated = json!({"setup": setup, "expected_revision": found["revision"]});
    window.agent("pcbcraft.execute", json!({"command": "pcb.set_board_setup", "params": stated, "inspect": false}))??;
    let start = window.parts();
    let steps = window.h.app.session.undo.len();
    let moved = window.move_a_part()?;
    window.key(Key::Z, CTRL)?;
    assert_eq!(window.parts(), start, "Undo is the board's");
    window.key(Key::Y, CTRL)?;
    assert_eq!((window.parts(), window.h.app.session.undo.len()), (moved.clone(), steps));
    assert!(window.h.app.session.is_dirty(), "the design does not count as changed");
    window.click_handle("appbar:file")?;
    window.picture("in-design-2-file.png")?;
    assert!(rect_of("menu:save").is_some() && rect_of("menu:pcbcraft:host:menu").is_some());
    window.key(Key::Escape, Modifiers::NONE)?;

    // Save is the design's: with the board, and with its part of the model as it is now.
    window.key(Key::S, CTRL)?;
    window.until("the design is saved", |window| !window.h.app.session.is_dirty() && bodies(window) > own_bodies)?;
    assert_eq!((window.workspace(), kept(&window)), (PCBCRAFT, 1));
    assert_eq!(std::fs::read(&project)?, file, "the project file was written");
    let with_board = components(&window);
    assert_eq!(with_board.len(), own_components.len() + 1, "one component for the board");
    assert!(window.h.app.session.doc.links.is_empty(), "the model keeps a link to a file that is gone");

    // Changed and left: the same component follows, as one undo step. The design's Undo leaves the board alone.
    let steps = window.h.app.session.undo.len();
    let moved = window.move_a_part()?;
    window.click_handle("ribbon:workspace")?;
    window.click_handle("workspace:menu:design")?;
    window.until("the model follows the board", |window| window.h.app.session.undo.len() == steps + 1)?;
    assert_eq!(components(&window), with_board);
    window.settle()?;
    window.picture("in-design-3-model.png")?;
    window.model_picture(&folder, "in-design-4-3d.png")?;
    window.key(Key::Z, CTRL)?;
    assert_eq!(window.h.app.session.undo.len(), steps, "{:?}", window.h.app.status);
    window.open_workspace()?;
    assert_eq!(window.parts(), moved, "the design's Undo reached the board");

    // Closing with changes asks about the design, and Cancel keeps both.
    let moved = window.move_a_part()?;
    solidcraft_ui_egui::documents::close(&mut window.h.app, 0, false);
    window.settle()?;
    assert_eq!(window.workspace(), "design", "the question is behind the board");
    window.h.step(&json!({"click": {"handle": "dialog:Cancel"}}))?;
    window.until("the model follows the board again", |window| window.h.app.session.undo.len() > steps)?;
    window.key(Key::S, CTRL)?;
    window.until("the design is saved again", |window| !window.h.app.session.is_dirty())?;

    // Opened again, elsewhere.
    let mut again = Window::new();
    again.settle()?;
    let opened = again.h.call("engine.execute", json!({"command": "doc.open", "params": {"path": design.to_string_lossy()}}));
    assert_eq!(opened["ok"], json!(true), "{opened}");
    again.settle()?;
    assert_eq!(components(&again), with_board);
    again.open_workspace()?;
    assert_eq!(again.parts(), moved, "the board was not saved with the design");
    assert!(!again.h.app.session.is_dirty(), "opening the board changed the design");
    Ok(())
}

/// Board in front, then the start page over it: each way to save or export from there. None writes or asks
/// about the design, and Save saves the board.
#[test]
fn nothing_on_the_start_page_saves_the_design_behind_a_board() -> Outcome {
    use solidcraft_ui_egui::toolbar::{self, FileAction};
    type Way = fn(&mut Window) -> Outcome;
    let (folder, project) = board_in("start-page")?;
    let design = folder.join("design.solidcraft");
    let mut window = Window::new();
    window.make_design(&design)?;
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = asked.clone();
    window.h.app.services.pick_save = Some(Box::new(move |_, _| {
        count.set(count.get() + 1);
        Box::pin(std::future::ready(None))
    }));
    let design_file = std::fs::read(&design)?;
    let steps = window.h.app.session.undo.len();
    window.open_board(&project)?;

    let saves: [(&str, Way); 5] = [
        ("the page's key", |window| window.key(Key::S, CTRL)),
        ("the page's row", |window| window.click_handle("home:save")),
        ("the File action", |window| {
            FileAction::Save.run(&mut window.h.app);
            window.settle()
        }),
        ("the save itself", |window| {
            toolbar::save(&mut window.h.app);
            window.settle()
        }),
        ("the command", |window| {
            window.h.app.start("file.save");
            window.settle()
        }),
    ];
    for (way, save) in saves {
        window.move_a_part()?;
        let board_file = std::fs::read(&project)?;
        window.h.app.home.open = true;
        window.settle()?;
        save(&mut window)?;
        window.until(way, |_| std::fs::read(&project).is_ok_and(|new| new != board_file))?;
        window.until(way, |window| window.hosted().is_ok_and(|hosted| !hosted.unsaved()))?;
        assert_eq!(window.workspace(), PCBCRAFT, "{way}: the saved board is not in view");
        assert_eq!(std::fs::read(&design)?, design_file, "{way} wrote the design");
        assert!(window.h.app.session.is_dirty(), "{way}: the design counts as saved");
    }

    // Save As and exports: the system's dialog may not open for the design. For the board it is not waited for.
    // The page keeps the section it showed for the design, with its export tiles.
    window.click_handle("tab:design:0")?;
    window.h.app.home.open = true;
    window.settle()?;
    window.click_handle("home:export")?;
    window.click_handle("tab:design:1")?;
    let others: [(&str, Way); 10] = [
        ("an export tile", |window| window.click_handle("home:export:step")),
        ("the JSON tile", |window| window.click_handle("home:export:json")),
        ("Save As by key", |window| {
            let modifiers = Modifiers { shift: true, ..CTRL };
            window.frame(vec![
                Event::ModifiersChanged(modifiers),
                Event::Key { key: Key::S, physical_key: Some(Key::S), pressed: true, repeat: false, modifiers },
            ])
        }),
        ("Save As by row", |window| window.press_handle("home:save_as")),
        ("Save As by action", |window| {
            FileAction::SaveAs.run(&mut window.h.app);
            Ok(())
        }),
        ("an export", |window| {
            FileAction::Export("step").run(&mut window.h.app);
            Ok(())
        }),
        ("a JSON copy", |window| {
            FileAction::SaveJson.run(&mut window.h.app);
            Ok(())
        }),
        ("a mesh", |window| {
            window.h.app.start("file.save_mesh");
            Ok(())
        }),
        ("an export command", |window| {
            window.h.app.start("file.export_step");
            Ok(())
        }),
        ("Revert", |window| {
            solidcraft_ui_egui::documents::revert(&mut window.h.app);
            Ok(())
        }),
    ];
    // One run tells about every way, so a wrong one does not hide those after it.
    let mut wrong = Vec::new();
    for (way, run) in others {
        window.h.app.home.open = true;
        window.h.app.status = None;
        window.h.app.dialog = None;
        asked.set(0);
        window.settle()?;
        let ran = run(&mut window);
        window.hosted()?.forget();
        if let Err(why) = ran.and_then(|()| window.says_why_not(!way.starts_with("Save As"))) {
            wrong.push(format!("{way}: {why}"));
        }
        window.key(Key::Escape, Modifiers::NONE)?;
        let kept = (window.h.app.session.undo.len(), window.h.app.session.is_dirty()) == (steps, true);
        for (is_wrong, what) in [
            (asked.get() != 0, "asked where to write the design"),
            (window.h.app.dialog.is_some(), "opened a dialog of the design"),
            (std::fs::read(&design)? != design_file, "wrote the design"),
            (!kept, "changed the design"),
        ] {
            if is_wrong {
                wrong.push(format!("{way}: {what}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} things are wrong:\n{}", wrong.len(), wrong.join("\n"));

    // From a design's tab the page is the design's again.
    window.click_handle("tab:design:0")?;
    let board_file = std::fs::read(&project)?;
    window.h.app.home.open = true;
    window.settle()?;
    window.key(Key::S, CTRL)?;
    window.until("the design is saved", |window| !window.h.app.session.is_dirty())?;
    assert_ne!(std::fs::read(&design)?, design_file);
    assert_eq!(std::fs::read(&project)?, board_file, "the design's Save wrote the board");
    Ok(())
}

/// Turned off or with a tool open in the design, PCBCraft still shows its question, and Cancel keeps everything.
#[test]
fn the_question_about_a_board_is_always_shown() -> Outcome {
    let (_, project) = board_in("question")?;
    let mut window = Window::new();
    window.settle()?;
    window.box_of(12)?;
    window.h.app.session.discard_unsaved();
    window.open_board(&project)?;
    window.move_a_part()?;
    let board_file = std::fs::read(&project)?;

    // Quit from the design, with a tool open there.
    window.click_handle("tab:design:0")?;
    window.h.app.start("solid.fillet");
    window.settle()?;
    assert!(window.h.app.dialog.is_some(), "no tool is open");
    solidcraft_ui_egui::documents::request_quit(&mut window.h.app);
    window.settle()?;
    assert_eq!(window.workspace(), PCBCRAFT);
    window.picture("question-1-tool.png")?;
    window.click_label("Cancel")?;
    assert!(!window.h.app.quit_requested && window.hosted()?.unsaved());
    window.click_handle("tab:design:0")?;
    assert!(window.h.app.dialog.is_some(), "the open tool was lost");
    window.key(Key::Escape, Modifiers::NONE)?;

    // Turned off in Preferences, with the design in front and with the board in front.
    for front in ["tab:design:0", "tab:design:1"] {
        window.click_handle(front)?;
        window.h.app.preferences.built_in_tools.insert(PCBCRAFT.to_owned(), false);
        window.settle()?;
        assert_eq!(window.workspace(), PCBCRAFT, "{front}: the question is not in view");
        window.click_label("Cancel")?;
        assert!(window.hosted()?.unsaved(), "{front}: the changes are gone");
        assert_eq!(window.h.app.preferences.built_in_tools.get(PCBCRAFT), Some(&true), "{front}: off, with a board open");
    }
    // Off and quitting at once.
    window.h.app.preferences.built_in_tools.insert(PCBCRAFT.to_owned(), false);
    solidcraft_ui_egui::documents::request_quit(&mut window.h.app);
    window.settle()?;
    assert_eq!(window.workspace(), PCBCRAFT);
    window.click_label("Don't Save")?;
    window.until("SolidCraft closes", |window| window.h.app.quit_requested)?;
    assert_eq!(std::fs::read(&project)?, board_file);
    Ok(())
}
