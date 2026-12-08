mod window; 
use winit::event_loop::{EventLoop, ControlFlow};

fn main() {     

    let event_loop = EventLoop::new().unwrap();
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut new_window = window::new_window();
    event_loop.run_app(&mut new_window).unwrap();  
}
