use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            DeleteMenu, GWL_STYLE, GetSystemMenu, GetWindowLongPtrW, HTBOTTOM, HTBOTTOMLEFT,
            HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
            MF_BYCOMMAND, MINMAXINFO, SC_MAXIMIZE, SC_MINIMIZE, SWP_FRAMECHANGED, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, SetWindowPos, WINDOWPOS,
            WM_GETMINMAXINFO, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_SYSCOMMAND,
            WM_WINDOWPOSCHANGING, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
        },
    },
};

pub(super) fn configure(hwnd: HWND) {
    // SAFETY: Called on the UI thread for the live main window. The subclass owns no data.
    unsafe {
        if SetWindowSubclass(hwnd, Some(vertical_window), 0, 0) == 0 {
            eprintln!("Could not configure mOTP's vertical window resizing.");
            return;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(
            hwnd,
            GWL_STYLE,
            style & !(WS_MAXIMIZEBOX | WS_MINIMIZEBOX) as isize,
        );
        let menu = GetSystemMenu(hwnd, 0);
        if !menu.is_null() {
            DeleteMenu(menu, SC_MINIMIZE, MF_BYCOMMAND);
            DeleteMenu(menu, SC_MAXIMIZE, MF_BYCOMMAND);
        }
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
}

unsafe extern "system" fn vertical_window(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: Windows supplies the active subclass context and message-specific pointers.
    // The nested query is synchronous and uses a stack-owned MINMAXINFO.
    unsafe {
        match message {
            WM_GETMINMAXINFO => {
                DefSubclassProc(hwnd, message, wparam, lparam);
                let info = &mut *(lparam as *mut MINMAXINFO);
                // GPUI computes the minimum width, including the frame at the current DPI.
                info.ptMaxTrackSize.x = info.ptMinTrackSize.x;
                return 0;
            }
            WM_WINDOWPOSCHANGING => {
                let position = &mut *(lparam as *mut WINDOWPOS);
                if position.flags & SWP_NOSIZE == 0 {
                    let mut limits = MINMAXINFO::default();
                    SendMessageW(
                        hwnd,
                        WM_GETMINMAXINFO,
                        0,
                        (&mut limits as *mut MINMAXINFO) as LPARAM,
                    );
                    position.cx = limits.ptMinTrackSize.x;
                }
            }
            WM_NCHITTEST => {
                let hit = DefSubclassProc(hwnd, message, wparam, lparam);
                return match hit as u32 {
                    HTLEFT | HTRIGHT => HTCLIENT as LRESULT,
                    HTTOPLEFT | HTTOPRIGHT => HTTOP as LRESULT,
                    HTBOTTOMLEFT | HTBOTTOMRIGHT => HTBOTTOM as LRESULT,
                    _ => hit,
                };
            }
            WM_SYSCOMMAND if matches!(wparam as u32 & 0xfff0, SC_MAXIMIZE | SC_MINIMIZE) => {
                return 0;
            }
            WM_NCLBUTTONDBLCLK if wparam as u32 == HTCAPTION => return 0,
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(vertical_window), subclass);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

#[cfg(all(test, feature = "visual-verification"))]
pub fn verify_resize_controls(window: &gpui_kit::Window) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsZoomed},
    };
    let hwnd = super::hwnd(window).context("mOTP did not expose a Win32 window")?;
    let mut rect = RECT::default();
    let mut client = POINT::default();
    // SAFETY: The handle is live and the out-pointers refer to writable local storage.
    unsafe {
        ensure!(GetWindowRect(hwnd, &mut rect) != 0 && ClientToScreen(hwnd, &mut client) != 0);
        let hit = |x: i32, y: i32| {
            let coordinates = (x as u16 as u32) | ((y as u16 as u32) << 16);
            SendMessageW(hwnd, WM_NCHITTEST, 0, coordinates as LPARAM) as u32
        };
        let center_x = (rect.left + rect.right) / 2;
        let center_y = (rect.top + rect.bottom) / 2;
        ensure!(
            hit(center_x, client.y + 1) == HTTOP,
            "Top edge does not resize vertically"
        );
        ensure!(
            hit(center_x, rect.bottom - 1) == HTBOTTOM,
            "Bottom edge does not resize vertically"
        );
        ensure!(
            hit(rect.left + 1, center_y) == HTCLIENT,
            "Left edge still resizes"
        );
        ensure!(
            hit(rect.right - 1, center_y) == HTCLIENT,
            "Right edge still resizes"
        );
        ensure!(
            hit(rect.left + 1, rect.bottom - 1) == HTBOTTOM,
            "Corner still resizes diagonally"
        );
        let mut limits = MINMAXINFO::default();
        SendMessageW(
            hwnd,
            WM_GETMINMAXINFO,
            0,
            (&mut limits as *mut MINMAXINFO) as LPARAM,
        );
        ensure!(
            limits.ptMaxTrackSize.x == limits.ptMinTrackSize.x
                && limits.ptMinTrackSize.x == rect.right - rect.left,
            "The native resize range changes the window width"
        );
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        ensure!(style & (WS_MAXIMIZEBOX | WS_MINIMIZEBOX) == 0);
        SendMessageW(hwnd, WM_SYSCOMMAND, SC_MAXIMIZE as WPARAM, 0);
        SendMessageW(hwnd, WM_SYSCOMMAND, SC_MINIMIZE as WPARAM, 0);
        ensure!(
            IsIconic(hwnd) == 0 && IsZoomed(hwnd) == 0,
            "Win32 still minimizes or maximizes mOTP"
        );
    }
    Ok(())
}
