mod support;

use std::time::Duration;

use sys_geo::detect_with_timeout;

fn main() {
    match support::block_on(detect_with_timeout(Duration::from_secs(1))) {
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
