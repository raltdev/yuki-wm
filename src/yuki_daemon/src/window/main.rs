use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{
        ActiveEventLoop
    },
    window::{
        Window,
        WindowId
    }
};

#[derive(Default)]
pub struct App{
    window: Option<Window>,
}

impl ApplicationHandler for App{
    fn resumed(&mut self, event_loop:&ActiveEventLoop){
        let atributes = Window::default_attributes().with_title("Yuki Daemon");
        self.window = Some(event_loop.create_window(atributes).unwrap());
    }

    fn window_event(
        &mut self, 
        event_loop:&ActiveEventLoop,
        _id: WindowId,
        event: WindowEvent
    ){
        match event{
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => {
                // Handle redraw
            }
            _ => {}

        }
    }
}
pub fn new_window() -> App {
    App::default()
}