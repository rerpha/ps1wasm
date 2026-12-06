//! Wires the page (static/index.html) to the app: one function per area.

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use ps1wasm_core::pad::MemCard;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{DragEvent, Element, HtmlCanvasElement, HtmlDialogElement, HtmlSelectElement, KeyboardEvent};

use crate::app::*;
use crate::dom::*;
use crate::idb;
use crate::logic::{self, KeyMap, Loaded};

type Files = Vec<(String, Vec<u8>)>;

// ---------------------------------------------------------------------- helpers

/// `f(&mut App)` whenever element `id` fires `ev`.
fn on_app(app: &Shared, id: &str, ev: &str, f: impl Fn(&mut App) + 'static) {
    let app = app.clone();
    on_id(id, ev, move |_| f(&mut app.borrow_mut()));
}

/// Start the async action `f(app)` whenever element `id` fires `ev`.
fn on_app_async<Fut: Future<Output = ()> + 'static>(app: &Shared, id: &str, ev: &str, f: impl Fn(Shared) -> Fut + 'static) {
    let app = app.clone();
    on_id(id, ev, move |_| spawn_local(f(app.clone())));
}

/// File picker `id`: read the chosen files, clear the picker, call `f`.
fn on_files(app: &Shared, id: &str, f: impl Fn(&Shared, Files) + 'static) {
    let app = app.clone();
    let f = Rc::new(f);
    let inp = input(id);
    on(&inp.clone(), "change", move |_| {
        let (app, inp, f) = (app.clone(), inp.clone(), f.clone());
        spawn_local(async move {
            let files = read_list(inp.files()).await;
            inp.set_value("");
            f(&app, files);
        });
    });
}

fn select_value(id: &str) -> String {
    el(id).dyn_into::<HtmlSelectElement>().unwrap().value()
}

fn settings_dialog() -> HtmlDialogElement {
    el("settings").dyn_into().unwrap()
}

fn body_class(class: &str, on: Option<bool>) -> bool {
    let list = document().body().unwrap().class_list();
    match on {
        Some(v) => list.toggle_with_force(class, v).unwrap_or(v),
        None => list.toggle(class).unwrap_or(false),
    }
}

// ---------------------------------------------------------------------- entry

#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&info.to_string().into());
        toast(&format!("Emulator crashed: {}", info), "bad");
    }));

    let canvas: HtmlCanvasElement = el("screen").dyn_into().unwrap();
    let app: Shared = Rc::new(RefCell::new(App::new(canvas)));

    restore(&app);
    start_card(&app);
    toolbar(&app);
    settings(&app);
    memory_cards(&app);
    touch_controls(&app);
    keyboard(&app);
    pointer(&app);
    window_events(&app);
    frame_loop(app);
}

/// Saved settings into the UI, the remembered BIOS, and the IndexedDB handle.
fn restore(app: &Shared) {
    let s = app.borrow().settings.clone();
    input("opt-smooth").set_checked(s.smooth);
    input("opt-remember").set_checked(s.remember);
    input("volume").set_value(&s.volume.to_string());
    el("opt-aspect").dyn_into::<HtmlSelectElement>().unwrap().set_value(if s.stretch { "stretch" } else { "4:3" });
    let pad = if s.device != "pad" { s.device.as_str() } else if s.dualshock { "dualshock" } else { "digital" };
    el("opt-pad").dyn_into::<HtmlSelectElement>().unwrap().set_value(pad);
    el("opt-players").dyn_into::<HtmlSelectElement>().unwrap().set_value(&s.players.to_string());
    set_class("screen-wrap", "smooth", s.smooth);
    set_class("screen-wrap", "stretch", s.stretch);
    App::render_help(app);

    if let Some(st) = storage() {
        if let (Ok(Some(b64)), name) = (st.get_item(K_BIOS), st.get_item(K_BIOS_NAME).ok().flatten()) {
            if let Some(data) = logic::b64_decode(&b64) {
                let name = name.unwrap_or_else(|| "BIOS".into());
                app.borrow_mut().set_bios(&format!("{} (remembered)", name), data, false);
            }
        }
    }
    app.borrow_mut().update_start_buttons();

    let app = app.clone();
    spawn_local(async move {
        match idb::open().await {
            Ok(db) => {
                if let Some(t) = idb::get_string(&db, "last/title").await.filter(|t| !t.is_empty()) {
                    set_text("continue-name", &t);
                    show("continue", true);
                }
                app.borrow_mut().db = Some(db);
            }
            Err(_) => web_sys::console::warn_1(&"IndexedDB unavailable: no save states".into()),
        }
    });
}

/// Demo buttons: (button id, (name, file under dist/) pairs, how to play).
/// The demos are standalone programs (see demos/); a disc demo boots
/// through the bundled OpenBIOS.
type Demo = (&'static str, &'static [(&'static str, &'static str)], &'static str);
const DEMOS: &[Demo] = &[
    (
        "cd-btn",
        &[("Spindle.cue", "demos/spindle.cue"), ("spindle.bin", "demos/spindle.bin")],
        "Spindle: X play/pause, L1/R1 tracks, ◀ ▶ seek, L2/R2 volume, ○ output mode, △ visualiser",
    ),
    ("dream-btn", &[("Keeper's Dream", "demos/keepers-dream.exe")], "Keeper's Dream: six scenes pushing every part of the PS1, with music. X skips to the next scene, △ hides the counters"),
    (
        "ns-btn",
        &[("Night Signal.cue", "demos/night-signal.cue"), ("night-signal.bin", "demos/night-signal.bin")],
        "Night Signal: tune the radio with ◀ ▶ or the left stick, △ opens the keeper's log, X confirms",
    ),
    ("sea-btn", &[("Albatross", "demos/albatross.exe")], "Albatross: X ahead, Square astern, steer with ◀ ▶; △ fishes at a spot. Stay near the light"),
    ("dive-btn", &[("The Descent", "demos/descent.exe")], "The Descent: look around with the d-pad or stick, hold X to sink faster, Square photographs, O toggles the lamp"),
    ("post-btn", &[("Last Post", "demos/last-post.exe")], "Last Post: bank with ◀ ▶, climb with ▲ ▼, X throttles; fly through the rings to deliver the mail"),
    ("city-btn", &[("Neon Coast", "demos/neon-coast.exe")], "Neon Coast: Start to play — X gas, Square brake, O handbrake, Triangle camera, Select fast-forwards time"),
    ("synth-btn", &[("Sound Lab", "demos/sound-lab.exe")], "Sound Lab: switch on Analog, then play with the left stick; right stick pans and adds reverb"),
    ("mdec-btn", &[("Picture Show", "demos/picture-show.exe")], "Picture Show: X switches video / 24-bit gallery; in the gallery ◀ ▶ pick a picture, □ compares 15-bit"),
    ("demo-btn", &[("Controller demo", "test-files/controller.exe")], "Controller demo: every button lights up — try the keys, a gamepad or the touch controls"),
];

async fn run_demo(app: Shared, files: &'static [(&'static str, &'static str)], how: &'static str) {
    // a demo always starts afresh (never a disc swap into a running game)
    app.borrow_mut().running = false;
    let disc = files.len() > 1;
    if disc {
        match fetch_bytes("openbios/openbios.bin").await {
            Some(data) => {
                if !app.borrow_mut().set_bios("openbios.bin (bundled, MIT licence)", data, false) {
                    return;
                }
            }
            None => return toast("This demo needs OpenBIOS, which isn't included in this build", "bad"),
        }
        toast("Loading the disc…", "");
    }
    let mut loaded = vec![];
    for &(name, url) in files {
        match fetch_bytes(url).await {
            Some(data) => loaded.push((name.to_string(), data)),
            None => return toast(&format!("{} isn't included in this build", url), "bad"),
        }
    }
    handle_files(&app, loaded, false);
    toast(how, "");
}

fn start_card(app: &Shared) {
    on_files(app, "bios-input", |app, files| handle_files(app, files, true));
    on_id("game-input", "change", |_| set_text("game-status", "Reading files…"));
    on_files(app, "game-input", |app, files| handle_files(app, files, false));
    on_app(app, "start-btn", "click", |a| a.boot(true));
    on_app(app, "bios-only-btn", "click", |a| {
        a.game = None;
        a.boot(false);
    });
    on_app_async(app, "openbios-btn", "click", |app| async move {
        match fetch_bytes("openbios/openbios.bin").await {
            Some(data) => {
                if app.borrow_mut().set_bios("openbios.bin (bundled, MIT licence)", data, true) {
                    toast("OpenBIOS ready — homebrew works; commercial games may not", "ok");
                    maybe_autostart(&app);
                }
            }
            None => toast("OpenBIOS isn't included in this build", "bad"),
        }
    });
    for &(id, files, how) in DEMOS {
        on_app_async(app, id, "click", move |app| run_demo(app, files, how));
    }
    on_app_async(app, "continue-btn", "click", |app| async move {
        let Some(db) = app.borrow().db.clone() else { return };
        toast("Loading saved game…", "");
        let names = idb::get_string(&db, "last/names").await.unwrap_or_default();
        let mut files = vec![];
        for n in names.lines() {
            match idb::get_bytes(&db, &format!("last/file/{}", n)).await {
                Some(d) => files.push((n.to_string(), d)),
                None => return toast("Saved game files are incomplete; please load it again", "bad"),
            }
        }
        app.borrow_mut().settings.remember = false; // already stored
        handle_files(&app, files, false);
        app.borrow_mut().settings.remember = input("opt-remember").checked();
    });
    on_app_async(app, "continue-forget", "click", |app| async move {
        // take the handle first: a borrow held across .await would collide
        // with the frame loop ("RefCell already borrowed")
        let db = app.borrow().db.clone();
        if let Some(db) = db {
            forget_game(&db).await;
        }
        show("continue", false);
        toast("Forgot the saved game", "");
    });
}

fn toolbar(app: &Shared) {
    on_app(app, "btn-disc", "click", |a| a.next_pbp_disc());
    on_app(app, "btn-pause", "click", |a| {
        let p = !a.paused;
        a.set_paused(p);
    });
    on_app(app, "btn-reset", "click", |a| {
        if !a.running {
            return;
        }
        a.save_cards(true);
        if matches!(a.game, Some((Loaded::Exe(..), _))) {
            a.boot(true);
        } else {
            a.psx.reset();
            a.apply_pad_type();
            a.set_paused(false);
            toast("Reset", "");
        }
    });
    on_app(app, "btn-eject", "click", |a| a.eject());
    on_app_async(app, "btn-save", "click", save_state);
    on_app_async(app, "btn-load", "click", load_state);
    on_app(app, "btn-analog", "click", |a| {
        let locked = a.psx.bus.sio.ports[0].pad.locked;
        let on = a.psx.bus.sio.ports[0].pad.toggle_analog();
        toast(if locked { "Analog mode is locked by the game" } else if on { "Analog mode on" } else { "Analog mode off" }, "");
    });
    on_app(app, "volume", "input", |a| {
        a.settings.volume = input("volume").value().parse().unwrap_or(80);
        a.apply_volume();
        a.settings.save();
    });
    on_id("btn-full", "click", |_| {
        let _ = el("screen-wrap").request_fullscreen();
    });
    // landscape phones: the toolbar is an overlay behind the ⋯ button, and
    // closes again after picking an action (not when adjusting volume/slot)
    on_id("btn-menu", "click", |_| {
        body_class("menu-open", None);
    });
    on_id("toolbar", "click", |e| {
        let target = e.target().and_then(|t| t.dyn_into::<Element>().ok());
        if target.and_then(|t| t.closest("button").ok().flatten()).is_some() {
            body_class("menu-open", Some(false));
        }
    });
}

fn settings(app: &Shared) {
    for id in ["btn-settings", "btn-settings-top"] {
        let app = app.clone();
        on_id(id, "click", move |_| {
            App::render_keymap(&app);
            let _ = settings_dialog().show_modal();
        });
    }
    on_app(app, "settings-close", "click", |a| {
        a.listening = None;
        settings_dialog().close();
    });
    on_app(app, "opt-smooth", "change", |a| {
        a.settings.smooth = input("opt-smooth").checked();
        set_class("screen-wrap", "smooth", a.settings.smooth);
        a.settings.save();
    });
    on_app(app, "opt-aspect", "change", |a| {
        a.settings.stretch = select_value("opt-aspect") == "stretch";
        set_class("screen-wrap", "stretch", a.settings.stretch);
        a.settings.save();
    });
    on_app(app, "opt-pad", "change", |a| {
        let v = select_value("opt-pad");
        match v.as_str() {
            "dualshock" | "digital" => {
                a.settings.dualshock = v == "dualshock";
                a.settings.device = "pad".into();
            }
            other => a.settings.device = other.into(),
        }
        a.apply_pad_type();
        a.settings.save();
    });
    on_app(app, "opt-players", "change", |a| {
        a.settings.players = select_value("opt-players").parse().unwrap_or(1);
        a.apply_pad_type();
        a.settings.save();
    });
    on_app(app, "opt-remember", "change", |a| {
        a.settings.remember = input("opt-remember").checked();
        a.settings.save();
        if !a.settings.remember {
            if let Some(db) = a.db.clone() {
                spawn_local(async move { forget_game(&db).await });
            }
            show("continue", false);
        }
    });
    {
        let app = app.clone();
        on_id("keys-reset", "click", move |_| {
            app.borrow_mut().keymap = KeyMap::default();
            if let Some(st) = storage() {
                let _ = st.remove_item(K_KEYS);
            }
            App::render_keymap(&app);
        });
    }
    on_app(app, "forget-bios", "click", |a| {
        if let Some(st) = storage() {
            let _ = st.remove_item(K_BIOS);
            let _ = st.remove_item(K_BIOS_NAME);
        }
        a.bios = None;
        set_class("step-bios", "done", false);
        set_text("bios-status", "Your console's BIOS dump, e.g. SCPH1001.BIN (512 KB) — or the free OpenBIOS");
        a.update_start_buttons();
        toast("BIOS forgotten", "");
    });
}

/// Export / import / format buttons for both memory card slots.
fn memory_cards(app: &Shared) {
    for port in 0..2usize {
        let n = port + 1;
        on_app(app, &format!("mc{}-export", n), "click", move |a| match a.psx.memcard(port) {
            Some(d) => download(&format!("memcard{}.mcr", n), d),
            None => toast("No card in that slot", "bad"),
        });
        on_files(app, &format!("mc{}-import", n), move |app, files| {
            let Some((name, data)) = files.into_iter().next() else { return };
            match logic::import_memcard(&data) {
                Ok(raw) => {
                    let mut a = app.borrow_mut();
                    a.psx.set_memcard(port, raw);
                    a.save_cards(true);
                    toast(&format!("{} imported into slot {}", name, n), "ok");
                }
                Err(e) => toast(&e, "bad"),
            }
        });
        on_app(app, &format!("mc{}-format", n), "click", move |a| {
            let ok = window().confirm_with_message(&format!("Erase everything on memory card {}?", n)).unwrap_or(false);
            if ok {
                a.psx.set_memcard(port, MemCard::formatted().data);
                a.save_cards(true);
                toast(&format!("Memory card {} formatted", n), "");
            }
        });
    }
}

/// On-screen buttons (pointer events: multi-touch, mouse and pen). Shown by
/// default on touch devices; the 🎮 button toggles and remembers the choice.
fn touch_controls(app: &Shared) {
    let shown = match storage().and_then(|s| s.get_item("psx-touch").ok().flatten()).as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => window().navigator().max_touch_points() > 0,
    };
    body_class("touch-on", Some(shown));
    on_id("btn-touch", "click", |_| {
        let shown = body_class("touch-on", None);
        if let Some(st) = storage() {
            let _ = st.set_item("psx-touch", if shown { "1" } else { "0" });
        }
    });

    let buttons = document().query_selector_all("#touch [data-btn]").unwrap();
    for k in 0..buttons.length() {
        let node: Element = buttons.item(k).unwrap().dyn_into().unwrap();
        let bit: u16 = node.get_attribute("data-btn").and_then(|v| v.parse().ok()).unwrap_or(0);
        for (ev, down) in [("pointerdown", true), ("pointerup", false), ("pointercancel", false), ("pointerleave", false)] {
            let (app, button) = (app.clone(), node.clone());
            on(&node, ev, move |e| {
                e.prevent_default();
                if down {
                    // keep receiving this finger's events even if it slides off
                    if let Ok(pe) = e.dyn_into::<web_sys::PointerEvent>() {
                        let _ = button.set_pointer_capture(pe.pointer_id());
                    }
                }
                let _ = button.class_list().toggle_with_force("held", down);
                if let Ok(mut a) = app.try_borrow_mut() {
                    if down {
                        a.touch |= bit;
                    } else {
                        a.touch &= !bit;
                    }
                }
            });
        }
        // no context menu / text selection on long-press
        on(&node, "contextmenu", |e| e.prevent_default());
    }
    touch_sticks(app);
}

/// On-screen analog sticks (shown in analog mode): drag the knob; the value
/// is the offset from the centre, clamped to the circle. Releasing centres.
fn touch_sticks(app: &Shared) {
    let sticks = document().query_selector_all("#touch [data-stick]").unwrap();
    for k in 0..sticks.length() {
        let node: web_sys::HtmlElement = sticks.item(k).unwrap().dyn_into().unwrap();
        let idx: usize = node.get_attribute("data-stick").and_then(|v| v.parse().ok()).unwrap_or(0).min(1);
        for ev in ["pointerdown", "pointermove", "pointerup", "pointercancel"] {
            let (app, stick) = (app.clone(), node.clone());
            on(&node, ev, move |e| {
                e.prevent_default();
                let Ok(pe) = e.dyn_into::<web_sys::PointerEvent>() else { return };
                let held = stick.class_list().contains("held");
                let value = match ev {
                    "pointerdown" => {
                        let _ = stick.set_pointer_capture(pe.pointer_id());
                        true
                    }
                    "pointermove" if held => true,
                    "pointermove" => return,
                    _ => false,
                };
                let r = stick.get_bounding_client_rect();
                let (x, y) = if value {
                    logic::stick_offset(pe.client_x() as f64 - r.left(), pe.client_y() as f64 - r.top(), r.width())
                } else {
                    (0.0, 0.0)
                };
                let _ = stick.class_list().toggle_with_force("held", value);
                let knob = r.width() * 0.3;
                let style = stick.style();
                let _ = style.set_property("--kx", &format!("{:.1}px", x * knob));
                let _ = style.set_property("--ky", &format!("{:.1}px", y * knob));
                if let Ok(mut a) = app.try_borrow_mut() {
                    let (bx, by) = (logic::stick_byte(x), logic::stick_byte(y));
                    a.touch_sticks[idx] = value.then_some((bx, by));
                    if !value {
                        // centre it now (a gamepad may take over next frame)
                        let s = &mut a.psx.bus.sio.ports[0].pad.sticks;
                        let o = if idx == 0 { 2 } else { 0 };
                        (s[o], s[o + 1]) = (0x80, 0x80);
                    }
                }
            });
        }
    }
}

/// Pad keys, hotkeys (F5/F9 save/load, F2 analog, Esc pause, Tab fast
/// forward) and key rebinding in the settings dialog.
fn keyboard(app: &Shared) {
    let app2 = app.clone();
    on(&window(), "keydown", move |e| {
        let app = &app2;
        let e: KeyboardEvent = e.dyn_into().unwrap();
        let code = e.code();
        let listening = app.borrow().listening;
        if let Some(bit) = listening {
            e.prevent_default();
            {
                let mut a = app.borrow_mut();
                a.listening = None;
                if code != "Escape" {
                    a.keymap.bind(bit, &code);
                    if let Some(st) = storage() {
                        let _ = st.set_item(K_KEYS, &a.keymap.serialize());
                    }
                }
            }
            App::render_keymap(app);
            return;
        }
        if settings_dialog().open() {
            return;
        }
        let running = app.borrow().running;
        match code.as_str() {
            "F5" if running => {
                e.prevent_default();
                spawn_local(save_state(app.clone()));
            }
            "F9" if running => {
                e.prevent_default();
                spawn_local(load_state(app.clone()));
            }
            "F2" if running => {
                e.prevent_default();
                let _ = el("btn-analog").dyn_into::<web_sys::HtmlElement>().map(|b| b.click());
            }
            "Escape" if running => {
                let mut a = app.borrow_mut();
                let p = !a.paused;
                a.set_paused(p);
            }
            "Tab" if running => {
                e.prevent_default();
                app.borrow_mut().fast = true;
            }
            _ => {
                let b = app.borrow().keymap.button_for(&code);
                if let Some(b) = b {
                    if running {
                        e.prevent_default();
                    }
                    app.borrow_mut().keys |= b;
                }
            }
        }
    });
    let app2 = app.clone();
    on(&window(), "keyup", move |e| {
        let code = e.dyn_into::<KeyboardEvent>().unwrap().code();
        let mut a = app2.borrow_mut();
        if code == "Tab" {
            a.fast = false;
        }
        if let Some(b) = a.keymap.button_for(&code) {
            a.keys &= !b;
        }
    });
}

/// Drag & drop anywhere, releasing input on blur, and saving memory cards
/// when the tab is hidden or closed.
/// Mouse and lightgun on the screen. The mouse captures the pointer on a
/// click (Esc releases it); the lightgun aims where the pointer is over the
/// picture: left button trigger, right A, middle B.
fn pointer(app: &Shared) {
    use ps1wasm_core::pad::{buttons as k, Device};
    let canvas = app.borrow().canvas.clone();
    let device = |app: &Shared| app.borrow().psx.bus.sio.ports[0].pad.device;
    let bit = |dev: Device, button: i16| match (dev, button) {
        (Device::Mouse, 0) => k::CROSS, // left
        (Device::Mouse, 2) => k::CIRCLE, // right
        (Device::GunCon, 0) => k::CIRCLE, // trigger
        (Device::GunCon, 2) => k::START, // A
        (Device::GunCon, 1) => k::CROSS, // B
        _ => 0,
    };
    {
        let (app, c) = (app.clone(), canvas.clone());
        on(&canvas.clone().into(), "mousemove", move |e| {
            let e: web_sys::MouseEvent = e.dyn_into().unwrap();
            let mut a = app.borrow_mut();
            match a.psx.bus.sio.ports[0].pad.device {
                Device::Mouse if document().pointer_lock_element().is_some() => a.psx.mouse_move(0, e.movement_x(), e.movement_y()),
                Device::GunCon => {
                    // the picture inside the element (letterboxed unless stretched)
                    let r = c.get_bounding_client_rect();
                    let (cw, ch) = (c.width() as f64, c.height() as f64);
                    let stretch = el("screen-wrap").class_list().contains("stretch");
                    let s = (r.width() / cw).min(r.height() / ch);
                    let (w, h) = if stretch { (r.width(), r.height()) } else { (cw * s, ch * s) };
                    let (x0, y0) = (r.left() + (r.width() - w) / 2.0, r.top() + (r.height() - h) / 2.0);
                    let at = ((e.client_x() as f64 - x0) / w, (e.client_y() as f64 - y0) / h);
                    a.psx.aim_gun(0, Some(at));
                }
                _ => {}
            }
        });
    }
    {
        let app = app.clone();
        on(&canvas.clone().into(), "mouseleave", move |_| {
            if device(&app) == Device::GunCon {
                app.borrow_mut().psx.aim_gun(0, None);
            }
        });
    }
    {
        let (app, c) = (app.clone(), canvas.clone());
        on(&canvas.clone().into(), "mousedown", move |e| {
            let e: web_sys::MouseEvent = e.dyn_into().unwrap();
            let dev = device(&app);
            if dev == Device::Mouse && document().pointer_lock_element().is_none() {
                c.request_pointer_lock();
                return;
            }
            app.borrow_mut().mouse_buttons |= bit(dev, e.button());
        });
    }
    {
        let app = app.clone();
        on(&window().into(), "mouseup", move |e| {
            let e: web_sys::MouseEvent = e.dyn_into().unwrap();
            let dev = device(&app);
            app.borrow_mut().mouse_buttons &= !bit(dev, e.button());
        });
    }
    on(&canvas.into(), "contextmenu", move |e| {
        // the right button is a game button for the mouse and lightgun
        e.prevent_default();
    });
}

fn window_events(app: &Shared) {
    let w = window();
    on(&w, "dragover", |e| {
        e.prevent_default();
        show("drop", true);
    });
    on(&w, "dragleave", |e| {
        let e: DragEvent = e.dyn_into().unwrap();
        if e.client_x() <= 0 || e.client_y() <= 0 || e.related_target().is_none() {
            show("drop", false);
        }
    });
    let app2 = app.clone();
    on(&w, "drop", move |e| {
        e.prevent_default();
        show("drop", false);
        let list = e.dyn_into::<DragEvent>().unwrap().data_transfer().and_then(|d| d.files());
        let app = app2.clone();
        spawn_local(async move {
            let files = read_list(list).await;
            if !files.is_empty() {
                handle_files(&app, files, false);
            }
        });
    });
    // iOS Safari still zooms on a quick second tap (its window is longer
    // than 300 ms) and on pinch despite touch-action: swallow those (form
    // fields keep their native behaviour)
    let last_tap = Rc::new(RefCell::new(-1000.0));
    on_active(&document(), "touchend", move |e| {
        let t = e.time_stamp();
        let field = e.target().and_then(|t| t.dyn_into::<Element>().ok()).is_some_and(|el| el.closest("input, select, textarea").ok().flatten().is_some());
        if !field && t - *last_tap.borrow() < 450.0 {
            e.prevent_default();
        }
        *last_tap.borrow_mut() = t;
    });
    on_active(&document(), "gesturestart", |e| e.prevent_default());
    on_active(&document(), "dblclick", |e| e.prevent_default());
    let app2 = app.clone();
    on(&w, "blur", move |_| {
        let mut a = app2.borrow_mut();
        a.keys = 0;
        a.touch = 0;
        a.fast = false;
    });
    let app2 = app.clone();
    on(&w, "beforeunload", move |_| app2.borrow_mut().save_cards(true));
    let app2 = app.clone();
    on(&document(), "visibilitychange", move |_| {
        if document().hidden() {
            app2.borrow_mut().save_cards(false);
        }
    });
}

/// requestAnimationFrame loop driving the emulator.
fn frame_loop(app: Shared) {
    type FrameCb = Closure<dyn FnMut(f64)>;
    let f: Rc<RefCell<Option<FrameCb>>> = Rc::new(RefCell::new(None));
    let g = f.clone();
    *g.borrow_mut() = Some(Closure::new(move |t: f64| {
        // never panic if state is momentarily borrowed: skip this frame
        if let Ok(mut a) = app.try_borrow_mut() {
            a.frame(t);
        }
        let cb = f.borrow();
        let _ = window().request_animation_frame(cb.as_ref().unwrap().as_ref().unchecked_ref());
    }));
    let _ = window().request_animation_frame(g.borrow().as_ref().unwrap().as_ref().unchecked_ref());
}
