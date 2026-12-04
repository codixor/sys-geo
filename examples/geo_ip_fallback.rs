#[cfg(not(target_arch = "wasm32"))]
mod support;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rs_geoip::GeoIpResolver;
    use std::{env, net::IpAddr, time::Duration};
    use sys_geo::detect_with_timeout_and_geo_ip_fallback;

    let mut args = env::args().skip(1);
    let usage = "usage: geo_ip_fallback <ip-address> <paged-city-pack> [--boundaries <pack.bin>]";
    let ip: IpAddr = args.next().ok_or(usage)?.parse()?;
    let path = args.next().ok_or(usage)?;
    #[cfg(feature = "country-verification")]
    let boundaries = match args.next().as_deref() {
        Some("--boundaries") => Some(sys_geo::boundaries::Boundaries::open(
            args.next().ok_or(usage)?,
        )?),
        None => None,
        _ => return Err(usage.into()),
    };
    if args.next().is_some() {
        return Err("unexpected argument. Enable country-verification to use --boundaries".into());
    }
    let resolver = GeoIpResolver::from_paged_packed_file(path)?;
    match support::block_on(detect_with_timeout_and_geo_ip_fallback(
        Duration::from_secs(1),
        ip,
        &resolver,
    ))? {
        Some(fix) => {
            println!(
                "{:?} {:?} {} {}",
                fix.source, fix.accuracy, fix.point.latitude, fix.point.longitude
            );
            #[cfg(feature = "country-verification")]
            if let Some(map) = &boundaries {
                use sys_geo::boundaries::CountryPolicy;
                let e = fix.assess_country(map)?;
                println!(
                    "country status={} provider={:?} ids={:?} boundary={:?} verified={:?}",
                    e.status.as_str(),
                    e.provider,
                    e.ids,
                    e.select(CountryPolicy::Boundary),
                    e.select(CountryPolicy::RequireAgreement)
                );
            }
        }
        None => println!("No fix for {ip}"),
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
