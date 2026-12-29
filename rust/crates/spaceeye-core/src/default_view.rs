use crate::config_types::{RootSatelliteConfig, SatelliteView};
use crate::custom_views::is_full_disk_view;

/// Longitude (degrees east) for each active satellite ID in SpaceEye config.
pub fn satellite_longitude(satellite_id: i64) -> Option<f64> {
    match satellite_id {
        0 => Some(-75.2),  // GOES-East
        1 => Some(-137.2), // GOES-West
        2 => Some(140.7),  // Himawari
        4 => Some(0.0),    // Meteosat 0°
        5 => Some(45.5),   // Meteosat Indian Ocean
        _ => None,
    }
}

pub fn estimate_longitude(utc_offset_minutes: i32) -> f64 {
    let lon = (utc_offset_minutes as f64 / 60.0) * 15.0;
    lon.clamp(-180.0, 180.0)
}

pub fn longitude_distance(a: f64, b: f64) -> f64 {
    let diff = (a - b).abs() % 360.0;
    if diff > 180.0 {
        360.0 - diff
    } else {
        diff
    }
}

/// Picks the full disk view of the satellite closest to the user's UTC offset.
pub fn choose_default_view(
    config: &RootSatelliteConfig,
    utc_offset_minutes: i32,
) -> Option<&SatelliteView> {
    let user_lon = estimate_longitude(utc_offset_minutes);
    let mut closest: Option<&SatelliteView> = None;
    let mut closest_dist = f64::INFINITY;

    for sat in &config.satellites {
        let Some(sat_lon) = satellite_longitude(sat.id) else {
            continue;
        };
        let Some(full_disk) = sat.views.iter().find(|v| is_full_disk_view(v)) else {
            continue;
        };
        let dist = longitude_distance(user_lon, sat_lon);
        if dist < closest_dist {
            closest_dist = dist;
            closest = Some(full_disk);
        }
    }

    closest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_types::Satellite;

    #[test]
    fn test_choose_default_view_by_timezone() {
        let config = RootSatelliteConfig {
            satellites: vec![
                Satellite {
                    id: 0,
                    name: "GOES-East".into(),
                    views: vec![SatelliteView {
                        id: 0,
                        name: "Full Disk".into(),
                        image_sources: vec![],
                    }],
                },
                Satellite {
                    id: 2,
                    name: "Himawari".into(),
                    views: vec![SatelliteView {
                        id: 20,
                        name: "Full Disk".into(),
                        image_sources: vec![],
                    }],
                },
            ],
            dns_http_probe_override: None,
        };
        // UTC+8 (480 min) -> ~120°E -> closest to Himawari (140.7°E)
        assert_eq!(choose_default_view(&config, 480).unwrap().id, 20);
        // UTC-5 (-300 min) -> ~-75°E -> closest to GOES-East (-75.2°E)
        assert_eq!(choose_default_view(&config, -300).unwrap().id, 0);
    }
}
