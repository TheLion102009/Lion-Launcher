//! Touch Bar der MacBooks: Play/Stop für das aktuelle Profil und die Seiten des Launchers.
//!
//! Die Oberfläche meldet ihren Zustand über [`touch_bar_update`]; Tipps kommen als Ereignis
//! `touch-bar` zurück (`play` oder `page:<name>`). Ohne Touch Bar zeigt macOS einfach nichts an.

#[derive(Debug, Clone, serde::Deserialize)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct TouchBarState {
    /// Profil, das der Play-Knopf startet; leer = noch keins vorhanden
    profile: String,
    running: bool,
    page: String,
}

#[tauri::command]
pub fn touch_bar_update(app: tauri::AppHandle, state: TouchBarState) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return app
        .run_on_main_thread(move || macos::update(&state))
        .map_err(|e| e.to_string());
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, state);
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub use macos::install;

#[cfg(target_os = "macos")]
mod macos {
    use super::TouchBarState;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{define_class, msg_send, sel, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSButton, NSCellImagePosition, NSColor, NSCustomTouchBarItem, NSImage, NSResponder,
        NSSegmentSwitchTracking, NSSegmentedControl, NSTouchBar, NSView,
    };
    use objc2_foundation::{ns_string, NSArray, NSObject, NSString};
    use std::cell::RefCell;
    use tauri::Emitter;

    /// Seite, SF Symbol, Beschriftung für macOS 10.15 (kennt noch keine SF Symbols)
    const PAGES: &[(&str, &str, &str)] = &[
        ("profiles", "house", "Profile"),
        ("servers-hub", "server.rack", "Server"),
        ("mods", "square.grid.2x2", "Mods"),
        ("skins", "person.crop.circle", "Skins"),
        ("utils", "wrench.and.screwdriver", "Tools"),
        ("settings", "gearshape", "Optionen"),
    ];
    const MAX_NAME_LENGTH: usize = 22;

    struct Bar {
        play: Retained<NSButton>,
        pages: Retained<NSSegmentedControl>,
        /// Die Knöpfe halten ihr Ziel nicht fest
        _target: Retained<Target>,
    }

    thread_local! {
        /// Nur im Hauptthread belegt
        static BAR: RefCell<Option<Bar>> = const { RefCell::new(None) };
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = tauri::AppHandle]
        struct Target;

        impl Target {
            #[unsafe(method(play:))]
            fn play(&self, _sender: &AnyObject) {
                self.send("play".to_string());
            }

            #[unsafe(method(showPage:))]
            fn show_page(&self, sender: &NSSegmentedControl) {
                let selected = usize::try_from(sender.selectedSegment()).ok();
                if let Some((page, ..)) = selected.and_then(|index| PAGES.get(index)) {
                    self.send(format!("page:{page}"));
                }
            }
        }
    );

    impl Target {
        fn new(app: tauri::AppHandle, mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(app);
            // SAFETY: `init` von NSObject
            unsafe { msg_send![super(this), init] }
        }

        fn send(&self, action: String) {
            self.ivars().emit("touch-bar", action).ok();
        }
    }

    /// Hängt die Touch Bar an das Hauptfenster. Muss im Hauptthread laufen.
    pub fn install(window: &tauri::WebviewWindow) {
        let (Some(mtm), Ok(ns_window)) = (MainThreadMarker::new(), window.ns_window()) else {
            return;
        };
        let target = Target::new(tauri::Manager::app_handle(window).clone(), mtm);

        // SAFETY: Die Aktionen gibt es in `Target` mit passender Signatur; `Bar` hält es am Leben.
        let (play, pages) = unsafe {
            let play = NSButton::buttonWithTitle_target_action(
                ns_string!("Play"),
                Some(&target),
                Some(sel!(play:)),
                mtm,
            );
            let labels: Vec<_> = PAGES.iter().map(|(.., label)| NSString::from_str(label)).collect();
            let pages = NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                &NSArray::from_retained_slice(&labels),
                NSSegmentSwitchTracking::SelectOne,
                Some(&target),
                Some(sel!(showPage:)),
                mtm,
            );
            (play, pages)
        };
        for (index, (_, icon, label)) in PAGES.iter().enumerate() {
            if let Some(image) = symbol(icon, label) {
                pages.setLabel_forSegment(ns_string!(""), index as isize);
                pages.setImage_forSegment(Some(&image), index as isize);
                pages.setWidth_forSegment(54.0, index as isize);
            }
        }

        let play_id = ns_string!("com.lionlauncher.play");
        let pages_id = ns_string!("com.lionlauncher.pages");
        let bar = NSTouchBar::new(mtm);
        bar.setDefaultItemIdentifiers(&NSArray::from_slice(&[play_id, pages_id]));
        let items = [item(play_id, &play, mtm), item(pages_id, &pages, mtm)];
        bar.setTemplateItems(&objc2_foundation::NSSet::from_retained_slice(
            &items.map(|item| item.into_super()),
        ));

        // SAFETY: tauri liefert ein gültiges NSWindow; das ist ein NSResponder.
        let responder = unsafe { &*ns_window.cast::<NSResponder>() };
        responder.setTouchBar(Some(&bar));
        BAR.set(Some(Bar { play, pages, _target: target }));
        update(&TouchBarState {
            profile: String::new(),
            running: false,
            page: "profiles".to_string(),
        });
    }

    fn item(
        id: &NSString,
        view: &NSView,
        mtm: MainThreadMarker,
    ) -> Retained<NSCustomTouchBarItem> {
        let item = NSCustomTouchBarItem::initWithIdentifier(NSCustomTouchBarItem::alloc(mtm), id);
        item.setView(view);
        item
    }

    fn symbol(name: &str, description: &str) -> Option<Retained<NSImage>> {
        if !NSImage::class().responds_to(sel!(imageWithSystemSymbolName:accessibilityDescription:)) {
            return None;
        }
        NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(name),
            Some(&NSString::from_str(description)),
        )
    }

    pub fn update(state: &TouchBarState) {
        BAR.with_borrow(|bar| {
            let Some(bar) = bar else { return };
            let (action, icon, color) = if state.running {
                ("Stop", "stop.fill", NSColor::systemRedColor())
            } else {
                ("Play", "play.fill", NSColor::systemYellowColor())
            };
            bar.play.setTitle(&NSString::from_str(&title(action, &state.profile)));
            bar.play.setImage(symbol(icon, action).as_deref());
            bar.play.setImagePosition(NSCellImagePosition::ImageLeading);
            bar.play.setBezelColor(Some(&color));
            bar.play.setEnabled(!state.profile.is_empty());
            let page = PAGES.iter().position(|(page, ..)| *page == state.page);
            bar.pages.setSelectedSegment(page.map_or(-1, |index| index as isize));
        });
    }

    fn title(action: &str, profile: &str) -> String {
        if profile.is_empty() {
            return action.to_string();
        }
        let mut name: String = profile.chars().take(MAX_NAME_LENGTH).collect();
        if name.len() < profile.len() {
            name = format!("{}…", name.trim_end());
        }
        format!("{action} · {name}")
    }

    #[cfg(test)]
    mod tests {
        use super::title;

        #[test]
        fn long_names_are_shortened() {
            assert_eq!(title("Play", ""), "Play");
            assert_eq!(title("Play", "Vanilla"), "Play · Vanilla");
            assert_eq!(
                title("Stop", "Ein wirklich langer Profilname"),
                "Stop · Ein wirklich langer Pr…"
            );
        }
    }
}
