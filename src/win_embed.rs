//! Windows: Eingaben an das eingebettete mpv-Fenster weiterleiten.
//!
//! mpv legt sein Videofenster beim Einbetten als Kindfenster an und bekommt
//! dann keine Maus- oder Tastatureingaben. Nova fängt die Eingaben mit egui
//! ab und schickt sie als Windows-Nachrichten an das mpv-Fenster. So
//! funktionieren Steuerleiste, Pause, Spulen und Beenden mit `q` oder `Esc`.

use eframe::egui::{self, Key};

#[cfg(windows)]
const WM_MOUSEMOVE: u32 = 0x0200;
#[cfg(windows)]
const WM_LBUTTONDOWN: u32 = 0x0201;
#[cfg(windows)]
const WM_LBUTTONUP: u32 = 0x0202;
#[cfg(windows)]
const WM_RBUTTONDOWN: u32 = 0x0204;
#[cfg(windows)]
const WM_RBUTTONUP: u32 = 0x0205;
#[cfg(windows)]
const WM_MBUTTONDOWN: u32 = 0x0207;
#[cfg(windows)]
const WM_MBUTTONUP: u32 = 0x0208;
#[cfg(windows)]
const WM_MOUSEWHEEL: u32 = 0x020A;
#[cfg(windows)]
const WM_KEYDOWN: u32 = 0x0100;
#[cfg(windows)]
const WM_KEYUP: u32 = 0x0101;

#[cfg(windows)]
const MK_LBUTTON: usize = 0x0001;
#[cfg(windows)]
const MK_RBUTTON: usize = 0x0002;
#[cfg(windows)]
const MK_MBUTTON: usize = 0x0010;

/// Virtueller Tastencode (VK_*) für die Tasten, die mpv braucht.
pub fn vk_for(key: Key) -> Option<u32> {
    use Key::*;
    Some(match key {
        ArrowLeft => 0x25,
        ArrowUp => 0x26,
        ArrowRight => 0x27,
        ArrowDown => 0x28,
        Escape => 0x1B,
        Tab => 0x09,
        Backspace => 0x08,
        Enter => 0x0D,
        Space => 0x20,
        Insert => 0x2D,
        Delete => 0x2E,
        Home => 0x24,
        End => 0x23,
        PageUp => 0x21,
        PageDown => 0x22,
        Num0 => 0x30,
        Num1 => 0x31,
        Num2 => 0x32,
        Num3 => 0x33,
        Num4 => 0x34,
        Num5 => 0x35,
        Num6 => 0x36,
        Num7 => 0x37,
        Num8 => 0x38,
        Num9 => 0x39,
        A => 0x41,
        B => 0x42,
        C => 0x43,
        D => 0x44,
        E => 0x45,
        F => 0x46,
        G => 0x47,
        H => 0x48,
        I => 0x49,
        J => 0x4A,
        K => 0x4B,
        L => 0x4C,
        M => 0x4D,
        N => 0x4E,
        O => 0x4F,
        P => 0x50,
        Q => 0x51,
        R => 0x52,
        S => 0x53,
        T => 0x54,
        U => 0x55,
        V => 0x56,
        W => 0x57,
        X => 0x58,
        Y => 0x59,
        Z => 0x5A,
        F1 => 0x70,
        F2 => 0x71,
        F3 => 0x72,
        F4 => 0x73,
        F5 => 0x74,
        F6 => 0x75,
        F7 => 0x76,
        F8 => 0x77,
        F9 => 0x78,
        F10 => 0x79,
        F11 => 0x7A,
        F12 => 0x7B,
        _ => return None,
    })
}

#[cfg(any(windows, test))]
fn lparam_xy(pos: egui::Pos2, ppp: f32) -> isize {
    let x = (pos.x * ppp).round() as i32;
    let y = (pos.y * ppp).round() as i32;
    ((((y & 0xffff) << 16) | (x & 0xffff)) as u32) as isize
}

#[cfg(windows)]
mod ffi {
    use std::ffi::c_void;

    pub type Hwnd = *mut c_void;

    #[repr(C)]
    pub struct Point {
        pub x: i32,
        pub y: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn FindWindowExW(
            parent: Hwnd,
            child_after: Hwnd,
            class: *const u16,
            title: *const u16,
        ) -> Hwnd;
        pub fn GetClassNameW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
        pub fn IsWindow(hwnd: Hwnd) -> i32;
        pub fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
        pub fn MapVirtualKeyW(code: u32, map_type: u32) -> u32;
        pub fn ClientToScreen(hwnd: Hwnd, point: *mut Point) -> i32;
    }
}

/// Sucht das mpv-Kindfenster (Klasse `mpv`) im Nova-Fenster. Es wird erst
/// beim Laden des Videos angelegt; deshalb bei jedem Aufruf neu suchen.
#[cfg(windows)]
pub fn find_child(parent: u64) -> Option<u64> {
    let parent = parent as usize as ffi::Hwnd;
    let mut after: ffi::Hwnd = std::ptr::null_mut();
    loop {
        let child = unsafe {
            ffi::FindWindowExW(parent, after, std::ptr::null(), std::ptr::null())
        };
        if child.is_null() {
            break;
        }
        let mut buf = [0u16; 32];
        let n = unsafe { ffi::GetClassNameW(child, buf.as_mut_ptr(), buf.len() as i32) };
        if n > 0 && String::from_utf16_lossy(&buf[..n as usize]) == "mpv" {
            return Some(child as usize as u64);
        }
        after = child;
    }
    None
}

#[cfg(not(windows))]
pub fn find_child(_parent: u64) -> Option<u64> {
    None
}

/// True, wenn das Fenster-Handle noch zu einem Fenster gehört.
#[cfg(windows)]
pub fn is_window(hwnd: u64) -> bool {
    unsafe { ffi::IsWindow(hwnd as usize as ffi::Hwnd) != 0 }
}

#[cfg(not(windows))]
pub fn is_window(_hwnd: u64) -> bool {
    false
}

/// Leitet die Eingaben des Frames an mpv weiter. False, wenn das Senden
/// fehlschlägt (dann ist das Fenster-Handle veraltet).
#[cfg(windows)]
pub fn forward_input(child: u64, ctx: &egui::Context) -> bool {
    let hwnd = child as usize as ffi::Hwnd;
    let ppp = ctx.pixels_per_point();
    let mut msgs: Vec<(u32, usize, isize)> = Vec::new();
    ctx.input(|i| {
        let hover = i.pointer.hover_pos();
        for event in &i.events {
            match event {
                egui::Event::PointerMoved(pos) => {
                    msgs.push((WM_MOUSEMOVE, 0, lparam_xy(*pos, ppp)));
                }
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    msgs.push((WM_MOUSEMOVE, 0, lparam_xy(*pos, ppp)));
                    let (name, down, up, mask) = match button {
                        egui::PointerButton::Primary => {
                            ("links", WM_LBUTTONDOWN, WM_LBUTTONUP, MK_LBUTTON)
                        }
                        egui::PointerButton::Secondary => {
                            ("rechts", WM_RBUTTONDOWN, WM_RBUTTONUP, MK_RBUTTON)
                        }
                        egui::PointerButton::Middle => {
                            ("Mitte", WM_MBUTTONDOWN, WM_MBUTTONUP, MK_MBUTTON)
                        }
                        _ => continue,
                    };
                    crate::data::diagnose::set_last_action(&format!(
                        "Mausklick {name} {}",
                        if *pressed { "gedrückt" } else { "losgelassen" }
                    ));
                    let (msg, wp) = if *pressed { (down, mask) } else { (up, 0) };
                    msgs.push((msg, wp, lparam_xy(*pos, ppp)));
                }
                egui::Event::MouseWheel { unit, delta, .. } => {
                    let lines = match unit {
                        egui::MouseWheelUnit::Line => delta.y,
                        egui::MouseWheelUnit::Page => delta.y * 5.0,
                        egui::MouseWheelUnit::Point => delta.y / 40.0,
                    };
                    let notches = lines.round() as i32;
                    if notches != 0 {
                        crate::data::diagnose::set_last_action(&format!("Mausrad {notches}"));
                        if let Some(pos) = hover {
                            let mut pt = ffi::Point {
                                x: (pos.x * ppp).round() as i32,
                                y: (pos.y * ppp).round() as i32,
                            };
                            unsafe {
                                ffi::ClientToScreen(hwnd, &mut pt);
                            }
                            let lp = ((((pt.y & 0xffff) << 16) | (pt.x & 0xffff)) as u32) as isize;
                            let delta = (notches * 120) as i16 as u16;
                            msgs.push((WM_MOUSEWHEEL, (delta as usize) << 16, lp));
                        }
                    }
                }
                egui::Event::Key { key, pressed, .. } => {
                    if let Some(vk) = vk_for(*key) {
                        crate::data::diagnose::set_last_action(&format!(
                            "Taste {key:?} {}",
                            if *pressed { "gedrückt" } else { "losgelassen" }
                        ));
                        let scan = unsafe { ffi::MapVirtualKeyW(vk, 0) } & 0xff;
                        let extended = matches!(
                            key,
                            Key::ArrowLeft
                                | Key::ArrowRight
                                | Key::ArrowUp
                                | Key::ArrowDown
                                | Key::Home
                                | Key::End
                                | Key::PageUp
                                | Key::PageDown
                                | Key::Insert
                                | Key::Delete
                        );
                        let mut lp = 1isize | ((scan as isize) << 16);
                        if extended {
                            lp |= 1 << 24;
                        }
                        let msg = if *pressed {
                            WM_KEYDOWN
                        } else {
                            lp |= (1 << 30) | (1 << 31);
                            WM_KEYUP
                        };
                        msgs.push((msg, vk as usize, lp));
                    }
                }
                _ => {}
            }
        }
    });
    let mut ok = true;
    for (msg, wp, lp) in msgs {
        if unsafe { ffi::PostMessageW(hwnd, msg, wp, lp) } == 0 {
            ok = false;
        }
    }
    ok
}

#[cfg(not(windows))]
pub fn forward_input(_child: u64, _ctx: &egui::Context) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_keys_mpv_uses() {
        assert_eq!(vk_for(Key::Space), Some(0x20));
        assert_eq!(vk_for(Key::ArrowLeft), Some(0x25));
        assert_eq!(vk_for(Key::ArrowRight), Some(0x27));
        assert_eq!(vk_for(Key::Escape), Some(0x1B));
        assert_eq!(vk_for(Key::Q), Some(0x51));
        assert_eq!(vk_for(Key::F), Some(0x46));
        assert_eq!(vk_for(Key::Num9), Some(0x39));
        assert_eq!(vk_for(Key::Num0), Some(0x30));
        assert_eq!(vk_for(Key::F11), Some(0x7A));
        assert_eq!(vk_for(Key::Copy), None);
    }

    #[test]
    fn mouse_coordinates_are_scaled() {
        let lp = lparam_xy(egui::pos2(100.0, 50.0), 2.0);
        let x = (lp & 0xffff) as i32;
        let y = ((lp >> 16) & 0xffff) as i32;
        assert_eq!((x, y), (200, 100));
    }
}
