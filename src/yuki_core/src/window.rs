pub use windows::{
    core::*,
    Win32::{
        Foundation::*,
        UI:WindowsAndMessagingLL::*,
        GraphicsLLGdi::{
            CreateSolidBrush,
            UpdateWindow,
            ValidateRect,
            COLOR_WINDOW,HBRUSH
        },
        System::LibraryLoader::{
            GetModuleHandleA,
            GetModuleHandleW
        },
    },
};

pub fn window() {
    unsafe{
        // i asume this is for window parameters? idk let's
        // investigate

        let window_class = w!("APP_WINDOW");
        let window_name = w!("yuki-wm");
        let instance = GetModuleHandleW(None)?;
        let kleur = COLORREF{0: 255,};
        let brush: HBRUSH = CreateSolidBrush(kleur);
        debug_assert!(instance.0 != 0);

        //this is supose to define the window

        let window = WNDCLASSW {
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            style: CS_HEDRAW | CS_VREDRAW,
            lpszClassName: window_name,
            hInstance: instance.into(),
            hbrBackground: brush,
            lpfnWndProc: Some(wndproc),
            ..Default::default()
        };

        let atom = RegisterClassW(&window);
        debug_assert!(atom != 0);
        let hwnd_desktop = GetDesktopWindow();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STULE::default(),
            window_class,
            window_name,
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100, 100, 100, 100,     // idk what is this
            hwnd_desktop,
            None,   //idk about this too cheif
            instance,
            None    //neither this one
        );

        ShowWindow(hwnd, SW_SHOW);
        println!("some test??");

        while GetMessageA(&mut message, None, 0, 0).into(){
            TranslateMessage(&message);
            DispatchMessageA(&message);
        }
        Ok(())
    }
}



extern "system" fn wndproc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_PAINT => {
                println!("WM_PAINT");
                _ = ValidateRect(window, None);
                LRESULT(0)
            }
            WM_DESTROY => {
                println!("WM_DESTROY");
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcA(window, message, wparam, lparam),
        }
    }
}
