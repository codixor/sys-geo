use sys_geo::permission_status;

fn main() {
    match pollster::block_on(permission_status()) {
        Ok(status) => println!("{status:?}"),
        Err(error) => eprintln!("{error}"),
    }
}
