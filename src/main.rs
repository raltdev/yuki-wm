mod yuki_core;
use std::thread;
use std::time::Duration;
use yuki_core::window::window;

fn main() {
    // println!("Hello, world!");
    window();
    thread::sleep(Duration::from_secs(5));
}
