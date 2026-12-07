mod window; 
use app_window::application;
use std;

fn main() {
    application::main(||{
        std::thread::spawn(||{
            pollster::block_on(async{
                let _win = window::new_window().await;
                std::future::pending::<()>().await;
            })
        });
    })
}