//! WGS84 coordinate formatting and parsing (DD, DMS, UTM, MGRS) and map scale-bar calculation.

use otak_cot::Vertex;
use std::f64::consts::PI;

const WGS84_A: f64 = 6_378_137.0;
const WGS84_F: f64 = 1.0 / 298.257_223_563;
const WGS84_E2: f64 = WGS84_F * (2.0 - WGS84_F);
const UTM_K0: f64 = 0.9996;
const MAX_LAT: f64 = 85.051_128_779_806_6;

/// Display format for live cursor coordinates and go-to entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoordFormat {
    #[default]
    Dd,
    Dms,
    Utm,
    Mgrs,
}

impl CoordFormat {
    /// Short label for UI buttons.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dd => "DD",
            Self::Dms => "DMS",
            Self::Utm => "UTM",
            Self::Mgrs => "MGRS",
        }
    }

    /// Cycle to the next coordinate display format.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Dd => Self::Dms,
            Self::Dms => Self::Utm,
            Self::Utm => Self::Mgrs,
            Self::Mgrs => Self::Dd,
        }
    }
}

/// Format `(lat, lon)` in `format`.
#[must_use]
pub fn format_coord(lat: f64, lon: f64, format: CoordFormat) -> String {
    match format {
        CoordFormat::Dd => format!("{lat:.5}, {lon:.5}"),
        CoordFormat::Dms => format!("{} {}", to_dms(lat, 'N', 'S'), to_dms(lon, 'E', 'W')),
        CoordFormat::Utm => {
            let (zone, band, easting, northing) = to_utm(lat, lon);
            format!("{zone}{band} {easting:06.0}E {northing:07.0}N")
        }
        CoordFormat::Mgrs => to_mgrs(lat, lon),
    }
}

fn to_dms(deg: f64, pos: char, neg: char) -> String {
    let hemi = if deg < 0.0 { neg } else { pos };
    let abs = deg.abs();
    let d = abs.floor();
    let rem_min = (abs - d) * 60.0;
    let m = rem_min.floor();
    let s = (rem_min - m) * 60.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let di = d as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mi = m as u32;
    format!("{di}°{mi:02}'{s:04.1}\"{hemi}")
}

fn utm_band(lat: f64) -> char {
    const BANDS: &[u8] = b"CDEFGHJKLMNPQRSTUVWX";
    if !(-80.0..=84.0).contains(&lat) {
        return if lat < 0.0 { 'A' } else { 'Z' };
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let idx = (((lat + 80.0) / 8.0).floor() as usize).min(BANDS.len() - 1);
    char::from(BANDS[idx])
}

/// Convert WGS84 `(lat, lon)` to `(zone, band, easting_m, northing_m)`.
#[must_use]
pub fn to_utm(lat: f64, lon: f64) -> (u8, char, f64, f64) {
    let clamped_lat = lat.clamp(-80.0, 84.0);
    let norm_lon = ((lon + 180.0).rem_euclid(360.0)) - 180.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let zone = ((((norm_lon + 180.0) / 6.0).floor() as u8) % 60) + 1;
    let band = utm_band(clamped_lat);

    let lat_rad = clamped_lat.to_radians();
    let lon_rad = norm_lon.to_radians();
    let lon0 = (f64::from(zone - 1) * 6.0 - 180.0 + 3.0).to_radians();

    let e_prime2 = WGS84_E2 / (1.0 - WGS84_E2);
    let sin_lat = lat_rad.sin();
    let cos_lat = lat_rad.cos();
    let tan_lat = lat_rad.tan();

    let radius_n = WGS84_A / (1.0 - WGS84_E2 * sin_lat * sin_lat).sqrt();
    let t_sq = tan_lat * tan_lat;
    let c_val = e_prime2 * cos_lat * cos_lat;
    let a_val = cos_lat * (lon_rad - lon0);

    let e4 = WGS84_E2 * WGS84_E2;
    let e6 = e4 * WGS84_E2;
    let meridian_m = WGS84_A
        * ((1.0 - WGS84_E2 / 4.0 - 3.0 * e4 / 64.0 - 5.0 * e6 / 256.0) * lat_rad
            - (3.0 * WGS84_E2 / 8.0 + 3.0 * e4 / 32.0 + 45.0 * e6 / 1024.0)
                * (2.0 * lat_rad).sin()
            + (15.0 * e4 / 256.0 + 45.0 * e6 / 1024.0) * (4.0 * lat_rad).sin()
            - (35.0 * e6 / 3072.0) * (6.0 * lat_rad).sin());

    let easting = UTM_K0
        * radius_n
        * (a_val
            + (1.0 - t_sq + c_val) * a_val.powi(3) / 6.0
            + (5.0 - 18.0 * t_sq + t_sq * t_sq + 72.0 * c_val - 58.0 * e_prime2) * a_val.powi(5)
                / 120.0)
        + 500_000.0;

    let mut northing = UTM_K0
        * (meridian_m
            + radius_n
                * tan_lat
                * (a_val * a_val / 2.0
                    + (5.0 - t_sq + 9.0 * c_val + 4.0 * c_val * c_val) * a_val.powi(4) / 24.0
                    + (61.0 - 58.0 * t_sq + t_sq * t_sq + 600.0 * c_val - 330.0 * e_prime2)
                        * a_val.powi(6)
                        / 720.0));
    if clamped_lat < 0.0 {
        northing += 10_000_000.0;
    }
    (zone, band, easting, northing)
}

/// Convert WGS84 `(lat, lon)` to a 1-meter precision MGRS grid string (`ZZB SQ EEEEE NNNNN`).
#[must_use]
pub fn to_mgrs(lat: f64, lon: f64) -> String {
    const COL_SETS: [&[u8]; 3] = [b"ABCDEFGH", b"JKLMNPQR", b"STUVWXYZ"];
    const ROW_LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUV";

    let (zone, band, easting, northing) = to_utm(lat, lon);
    let set = usize::from((zone - 1) % 3);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let col_idx = ((easting / 100_000.0).floor() as usize).saturating_sub(1) % 8;
    let col_letter = char::from(COL_SETS[set][col_idx]);

    let row_offset = if zone.is_multiple_of(2) { 5 } else { 0 };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let row_idx = (((northing / 100_000.0).floor() as usize) + row_offset) % 20;
    let row_letter = char::from(ROW_LETTERS[row_idx]);

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let e_rem = (easting.rem_euclid(100_000.0)).floor() as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n_rem = (northing.rem_euclid(100_000.0)).floor() as u32;
    format!("{zone}{band} {col_letter}{row_letter} {e_rem:05} {n_rem:05}")
}

/// Parse a user-entered coordinate string (DD `lat, lon` or `lat lon`).
#[must_use]
pub fn parse_coord(input: &str) -> Option<Vertex> {
    let cleaned = input.replace(',', " ");
    let parts: Vec<&str> = cleaned.split_whitespace().collect();
    if parts.len() == 2
        && let (Ok(lat), Ok(lon)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>())
        && lat.is_finite()
        && lon.is_finite()
        && lat.abs() <= MAX_LAT
        && lon.abs() <= 180.0
    {
        return Some(Vertex { lat, lon });
    }
    None
}

/// Human-readable scale bar distance for `width_px` pixels at `lat` and Web Mercator `zoom`.
#[must_use]
pub fn scale_bar_label(lat: f64, zoom: u8, width_px: f64) -> String {
    let meters_per_px = (2.0 * PI * WGS84_A * lat.to_radians().cos().abs().max(0.05))
        / (256.0 * f64::from(1_u32 << zoom.min(22)));
    let meters = meters_per_px * width_px;
    if meters >= 1000.0 {
        format!("{:.1} km", meters / 1000.0)
    } else {
        format!("{meters:.0} m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_washington_dc_in_dd_dms_utm_and_mgrs() {
        let (lat, lon) = (38.8977, -77.0365);
        assert_eq!(
            format_coord(lat, lon, CoordFormat::Dd),
            "38.89770, -77.03650"
        );
        assert!(format_coord(lat, lon, CoordFormat::Dms).starts_with("38°53'"));
        let utm = format_coord(lat, lon, CoordFormat::Utm);
        assert!(utm.starts_with("18S "), "unexpected UTM: {utm}");
        let mgrs = format_coord(lat, lon, CoordFormat::Mgrs);
        assert!(mgrs.starts_with("18S UJ "), "unexpected MGRS: {mgrs}");
    }

    #[test]
    fn parses_dd_coordinates_and_rejects_out_of_bounds() {
        let v = parse_coord("38.8977, -77.0365").expect("valid");
        assert!((v.lat - 38.8977).abs() < 1e-6);
        assert!((v.lon + 77.0365).abs() < 1e-6);
        assert!(parse_coord("95.0, 0.0").is_none());
        assert!(parse_coord("not a coord").is_none());
    }

    #[test]
    fn computes_scale_bar_label() {
        let z12 = scale_bar_label(38.9, 12, 100.0);
        assert!(z12.ends_with("km"));
        let z18 = scale_bar_label(38.9, 18, 100.0);
        assert!(z18.ends_with(" m"));
    }
}
