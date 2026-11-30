mod support;

use sys_geo::detect;

fn main() {
    match support::block_on(detect()) {
        Ok(Some(point)) => {
            println!("{} {}", point.latitude, point.longitude);
        }
        Ok(None) => {
            println!("no fix available");
        }
        Err(error) => {
            eprintln!("{error}");
        }
    }
}
