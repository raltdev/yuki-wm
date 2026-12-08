/*this "mod main" loads main.rs into window subfolder so we can make it
accesible for the project (yuki-daemon) to use the window module*/
mod main;
pub use main::{App, new_window};