pub use app_window::{ 
    coordinates::{Position, Size},
    window::Window
};

pub async fn new_window() -> Window {
    Window::new(
        Position::new(0.0, 0.0),
        Size::new(800.0, 600.0),
        "Yuki Daemon".to_string()
    )
    .await 
}