//! Puts the window on a workspace: `BEVY_VERSE_WORKSPACE` (counted from 1,
//! default 1; `off` leaves it where the desktop opens it). X11 only (also
//! Xwayland, as scripted runs with `WAYLAND_DISPLAY=` are): the window asks
//! the window manager with an EWMH `_NET_WM_DESKTOP` message. A native
//! Wayland window can't choose its workspace.

use bevy::{prelude::*, window::RawHandleWrapper};

pub struct WorkspacePlugin;

impl Plugin for WorkspacePlugin {
    fn build(&self, app: &mut App) {
        let wanted = match std::env::var("BEVY_VERSE_WORKSPACE").as_deref() {
            Ok("off") => return,
            Ok(n) => match n.trim().parse::<u32>() {
                Ok(n) if n >= 1 => n,
                _ => {
                    warn!("BEVY_VERSE_WORKSPACE={n}: not a workspace number (1, 2, ...) or off");
                    return;
                }
            },
            Err(_) => 1,
        };
        app.insert_resource(Workspace { wanted: wanted - 1 }).add_systems(Update, move_to_workspace);
    }
}

#[derive(Resource)]
struct Workspace {
    /// From 0, as EWMH counts.
    wanted: u32,
}

/// Once the window has its handle, a thread asks the window manager to move
/// it, then checks the window's `_NET_WM_DESKTOP` and asks again until it
/// is there (a request sent before the window manager has taken the window
/// on is dropped), for up to 10 s. Off the frame: connecting to the X server
/// takes milliseconds.
fn move_to_workspace(workspace: Option<Res<Workspace>>, windows: Query<&RawHandleWrapper, With<bevy::window::PrimaryWindow>>, mut commands: Commands) {
    let (Some(workspace), Ok(handle)) = (workspace, windows.single()) else { return };
    let desktop = workspace.wanted;
    commands.remove_resource::<Workspace>();
    let window = match handle.get_window_handle() {
        raw_window_handle::RawWindowHandle::Xlib(h) => h.window as u32,
        raw_window_handle::RawWindowHandle::Xcb(h) => h.window.get(),
        _ => {
            info!("window not moved to workspace {}: not an X11 window (native Wayland can't pick a workspace)", desktop + 1);
            return;
        }
    };
    std::thread::spawn(move || {
        if let Err(e) = keep_asking(window, desktop) {
            info!("window not moved to workspace {}: {e}", desktop + 1);
        }
    });
}

fn keep_asking(window: u32, desktop: u32) -> Result<(), String> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt, EventMask},
    };
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let (conn, screen) = x11rb::connect(None).map_err(|e| err(&e))?;
    let root = conn.setup().roots[screen].root;
    let atom = conn.intern_atom(false, b"_NET_WM_DESKTOP").map_err(|e| err(&e))?.reply().map_err(|e| err(&e))?.atom;
    for _ in 0..40 {
        let on = conn
            .get_property(false, window, atom, AtomEnum::CARDINAL, 0, 1)
            .map_err(|e| err(&e))?
            .reply()
            .ok()
            .and_then(|r| r.value32().and_then(|mut v| v.next()));
        if on == Some(desktop) {
            debug!("window {window:#x} is on workspace {}", desktop + 1);
            return Ok(());
        }
        // data: desktop, source indication 1 (a normal application).
        let event = ClientMessageEvent::new(32, window, atom, [desktop, 1, 0, 0, 0]);
        conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event).map_err(|e| err(&e))?;
        conn.flush().map_err(|e| err(&e))?;
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err("the window manager didn't move it".into())
}
