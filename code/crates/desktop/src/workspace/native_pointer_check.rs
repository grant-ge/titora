use super::*;

#[cfg(target_os = "macos")]
pub(super) fn native_wheel(position: Point<Pixels>, lines: i32, _: &Window) -> io::Result<()> {
    use objc2::{class, msg_send, runtime::AnyObject, sel};
    use objc2_foundation::{NSPoint, NSRect};
    use std::ffi::c_void;

    // AppKit checks the opaque CGEventRef encoding in debug builds.
    #[repr(C)]
    struct CGEvent {
        _private: [u8; 0],
    }
    unsafe impl objc2::encode::RefEncode for CGEvent {
        const ENCODING_REF: objc2::encode::Encoding =
            objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("__CGEvent", &[]));
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreateScrollWheelEvent(
            source: *const c_void,
            units: u32,
            axes: u32,
            vertical: i32,
            ...
        ) -> *mut c_void;
        fn CGEventGetLocation(event: *const c_void) -> NSPoint;
        fn CGEventSetLocation(event: *mut c_void, location: NSPoint);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(value: *const c_void);
    }
    // Deliver to this window's GPUI responder after its current frame. No global input injection.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let window: *mut AnyObject = msg_send![app, keyWindow];
        if window.is_null() {
            return Err(io::Error::other("缺少活动窗口"));
        }
        let view: *mut AnyObject = msg_send![window, contentView];
        let bounds: NSRect = msg_send![view, bounds];
        let target = NSPoint::new(
            f32::from(position.x) as f64,
            bounds.size.height - f32::from(position.y) as f64,
        );
        let wheel = CGEventCreateScrollWheelEvent(std::ptr::null(), 1, 2, lines, -1i32);
        if wheel.is_null() {
            return Err(io::Error::other("无法创建滚轮事件"));
        }
        let event: *mut AnyObject =
            msg_send![class!(NSEvent), eventWithCGEvent:wheel.cast::<CGEvent>()];
        let local: NSPoint = msg_send![event, locationInWindow];
        let global = CGEventGetLocation(wheel);
        CGEventSetLocation(
            wheel,
            NSPoint::new(global.x + target.x - local.x, global.y - target.y + local.y),
        );
        let positioned: *mut AnyObject =
            msg_send![class!(NSEvent), eventWithCGEvent:wheel.cast::<CGEvent>()];
        let receiver: *mut AnyObject = msg_send![view, hitTest:target];
        let actual: NSPoint = msg_send![positioned, locationInWindow];
        let dx: f64 = msg_send![positioned, scrollingDeltaX];
        let dy: f64 = msg_send![positioned, scrollingDeltaY];
        if receiver.is_null()
            || (actual.x - target.x).abs() > 1.
            || (actual.y - target.y).abs() > 1.
            || (dx, dy) != (-1., f64::from(lines))
        {
            CFRelease(wheel);
            return Err(io::Error::other(format!(
                "滚轮目标 {target:?}，收到 {actual:?}，移动量 ({dx}, {dy})"
            )));
        }
        let _: () = msg_send![receiver, performSelector:sel!(scrollWheel:), withObject:positioned, afterDelay:0.0f64];
        CFRelease(wheel);
    }
    Ok(())
}

// GPUI reads GetKeyState(VK_SHIFT) on mouse-up. Posted mouse messages alone
// do not change the Windows input thread's keyboard table.
#[cfg(windows)]
pub(super) struct HeldShift(u8);

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetKeyboardState(state: *mut u8) -> i32;
    fn SetKeyboardState(state: *const u8) -> i32;
}

#[cfg(windows)]
impl HeldShift {
    fn update(f: impl FnOnce(u8) -> u8) -> io::Result<u8> {
        let mut keys = [0u8; 256];
        if unsafe { GetKeyboardState(keys.as_mut_ptr()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let original = keys[0x10];
        keys[0x10] = f(original);
        if unsafe { SetKeyboardState(keys.as_ptr()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(original)
    }

    pub(super) fn press() -> io::Result<Self> {
        Self::update(|key| key | 0x80).map(Self)
    }
}

#[cfg(windows)]
impl Drop for HeldShift {
    fn drop(&mut self) {
        let _ = Self::update(|_| self.0);
    }
}

#[cfg(windows)]
pub(super) fn native_wheel(position: Point<Pixels>, lines: i32, w: &Window) -> io::Result<()> {
    #[repr(C)]
    struct ScreenPoint {
        x: i32,
        y: i32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetActiveWindow() -> *mut std::ffi::c_void;
        fn ClientToScreen(hwnd: *mut std::ffi::c_void, p: *mut ScreenPoint) -> i32;
        fn PostMessageW(hwnd: *mut std::ffi::c_void, msg: u32, wp: usize, lp: isize) -> i32;
    }
    let mut p = ScreenPoint {
        x: (f32::from(position.x) * w.scale_factor()).round() as i32,
        y: (f32::from(position.y) * w.scale_factor()).round() as i32,
    };
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd.is_null() || ClientToScreen(hwnd, &mut p) == 0 {
            return Err(io::Error::last_os_error());
        }
        let pos = ((usize::from(p.y as u16) << 16) | usize::from(p.x as u16)) as isize;
        let delta = usize::from((lines * 120) as u16) << 16;
        if PostMessageW(hwnd, 0x020a, delta, pos) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
