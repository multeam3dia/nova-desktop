//! Windows: Fenster-Handle des eingebetteten mpv-Videofensters finden und
//! seine Größe setzen, damit unten Platz für Novas Steuerleiste bleibt.

#[cfg(windows)]
mod ffi {
    use std::ffi::c_void;

    pub type Hwnd = *mut c_void;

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
        pub fn SetWindowPos(
            hwnd: Hwnd,
            after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        pub fn EnableWindow(hwnd: Hwnd, enable: i32) -> i32;
        pub fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    }

    #[repr(C)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }
}

#[cfg(windows)]
const SWP_NOZORDER: u32 = 0x0004;
#[cfg(windows)]
const SWP_NOACTIVATE: u32 = 0x0010;
#[cfg(windows)]
const SWP_ASYNCWINDOWPOS: u32 = 0x4000;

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

/// Setzt Größe und Position des mpv-Videofensters im Nova-Fenster.
#[cfg(windows)]
pub fn resize_child(child: u64, width: i32, height: i32) -> bool {
    unsafe {
        ffi::SetWindowPos(
            child as usize as ffi::Hwnd,
            std::ptr::null_mut(),
            0,
            0,
            width.max(1),
            height.max(1),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        ) != 0
    }
}

#[cfg(not(windows))]
pub fn resize_child(_child: u64, _width: i32, _height: i32) -> bool {
    true
}

/// Das mpv-Fenster nimmt keine Eingaben an. So bleiben Maus und Tastatur
/// immer bei Nova, auch wenn auf das Videobild geklickt wird.
#[cfg(windows)]
pub fn disable_child_input(child: u64) {
    unsafe {
        ffi::EnableWindow(child as usize as ffi::Hwnd, 0);
    }
}

#[cfg(not(windows))]
pub fn disable_child_input(_child: u64) {}

/// Aktuelle Größe (Breite, Höhe) eines Fensters in Pixeln.
#[cfg(windows)]
pub fn child_size(child: u64) -> Option<(i32, i32)> {
    let mut rect = ffi::Rect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let ok = unsafe { ffi::GetClientRect(child as usize as ffi::Hwnd, &mut rect) } != 0;
    if !ok {
        return None;
    }
    Some((rect.right - rect.left, rect.bottom - rect.top))
}

#[cfg(not(windows))]
pub fn child_size(_child: u64) -> Option<(i32, i32)> {
    None
}
