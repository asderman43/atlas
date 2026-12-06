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
        app.insert_resource(Workspace { wanted: wanted - 1, tries: 0 }).add_systems(Update, move_to_workspace);
    }
}

#[derive(Resource)]
struct Workspace {
    /// From 0, as EWMH counts.
    wanted: u32,
    /// Frames since the window got its handle: the message is sent a few
    /// times early on, since a window manager may place a window only once
    /// it is mapped.
    tries: u32,
}

fn move_to_workspace(workspace: Option<ResMut<Workspace>>, windows: Query<&RawHandleWrapper, With<bevy::window::PrimaryWindow>>, mut commands: Commands) {
    let (Some(mut workspace), Ok(handle)) = (workspace, windows.single()) else { return };
    workspace.tries += 1;
    if matches!(workspace.tries, 1 | 10 | 60) {
        if let Err(e) = send(handle, workspace.wanted) {
            if workspace.tries == 1 {
                info!("window not moved to workspace {}: {e}", workspace.wanted + 1);
            }
            commands.remove_resource::<Workspace>();
            return;
        }
    }
    if workspace.tries >= 60 {
        commands.remove_resource::<Workspace>();
    }
}

fn send(handle: &RawHandleWrapper, desktop: u32) -> Result<(), String> {
    use raw_window_handle::RawWindowHandle;
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask},
    };
    let window = match handle.get_window_handle() {
        RawWindowHandle::Xlib(h) => h.window as u32,
        RawWindowHandle::Xcb(h) => h.window.get(),
        _ => return Err("not an X11 window (native Wayland can't pick a workspace)".into()),
    };
    let (conn, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
    let root = conn.setup().roots[screen].root;
    let atom = conn.intern_atom(false, b"_NET_WM_DESKTOP").map_err(|e| e.to_string())?.reply().map_err(|e| e.to_string())?.atom;
    // data: desktop, source indication 1 (a normal application).
    let event = ClientMessageEvent::new(32, window, atom, [desktop, 1, 0, 0, 0]);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event).map_err(|e| e.to_string())?;
    conn.flush().map_err(|e| e.to_string())?;
    debug!("asked to move window {window:#x} to workspace {}", desktop + 1);
    Ok(())
}
