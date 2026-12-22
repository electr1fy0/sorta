//! Turns a position into the name of a town, without asking anyone.
//!
//! `places.bin` is made by `scripts/places.py` from GeoNames data.

use std::io::Read;
use std::sync::LazyLock;

/// Further from any town than this, a photo has no place.
const MAX_KM: f32 = 50.0;
const KM_PER_DEGREE: f32 = 111.2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub town: String,
    pub region: String,
    pub country: String,
}

struct Town {
    lat: f32,
    lon: f32,
    /// How far the town reaches.
    radius_km: f32,
    line: u32,
}

struct Towns {
    text: String,
    /// Where each line of `text` starts.
    lines: Vec<u32>,
    towns: Vec<Town>,
}

static TOWNS: LazyLock<Option<Towns>> = LazyLock::new(|| load(include_bytes!("places.bin")));

fn load(packed: &[u8]) -> Option<Towns> {
    let mut data = Vec::new();
    flate2::read::ZlibDecoder::new(packed).read_to_end(&mut data).ok()?;
    let (count, data) = data.split_first_chunk::<4>()?;
    let count = u32::from_le_bytes(*count) as usize;
    let (numbers, text) = data.split_at_checked(count * 5)?;
    let text = std::str::from_utf8(text).ok()?.to_owned();
    let number = |column: usize, i: usize| {
        f32::from(i16::from_le_bytes([numbers[column * count + i], numbers[(column + 1) * count + i]])) / 32767.0
    };
    let mut lines = Vec::new();
    let mut towns = Vec::with_capacity(count);
    let mut start = 0;
    for line in text.split('\n') {
        // Other lines name the region of the towns after them.
        if !line.starts_with('\t') {
            let i = towns.len();
            towns.push(Town {
                lat: number(0, i) * 90.0,
                lon: number(2, i) * 180.0,
                radius_km: f32::from(numbers[4 * count + i]) / 10.0,
                line: lines.len() as u32,
            });
        }
        lines.push(start);
        start += line.len() as u32 + 1;
    }
    Some(Towns { text, lines, towns })
}

impl Towns {
    fn line(&self, i: usize) -> &str {
        self.text[self.lines[i] as usize..].split('\n').next().unwrap_or_default()
    }
}

/// The town at a position, in degrees.
pub(crate) fn nearest(lat: f64, lon: f64) -> Option<Place> {
    // Cameras without a signal write zeros.
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) || (lat == 0.0 && lon == 0.0) {
        return None;
    }
    let (lat, lon) = (lat as f32, lon as f32);
    let towns = TOWNS.as_ref()?;
    let narrowing = lat.to_radians().cos();
    let mut best: Option<(f32, &Town)> = None;
    for town in &towns.towns {
        let north = (town.lat - lat).abs() * KM_PER_DEGREE;
        if north > MAX_KM {
            continue;
        }
        let across = (town.lon - lon).abs();
        let east = across.min(360.0 - across) * narrowing * KM_PER_DEGREE;
        let distance = north.hypot(east);
        let from_edge = distance - town.radius_km;
        if distance <= MAX_KM && best.is_none_or(|(shortest, _)| from_edge < shortest) {
            best = Some((from_edge, town));
        }
    }
    let line = best?.1.line as usize;
    let region = (0..line).rev().map(|i| towns.line(i)).find(|line| line.starts_with('\t'))?;
    let mut region = region[1..].split('\t');
    Some(Place {
        town: towns.line(line).to_owned(),
        country: region.next().unwrap_or_default().to_owned(),
        region: region.next().unwrap_or_default().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(lat: f64, lon: f64) -> (String, String, String) {
        let place = nearest(lat, lon).unwrap();
        (place.town, place.region, place.country)
    }

    #[test]
    fn positions_get_the_name_people_use() {
        let is = |found: (String, String, String), town: &str, region: &str, country: &str| {
            assert_eq!(found, (town.into(), region.into(), country.into()));
        };
        is(place(15.4989, 73.8278), "Panjim", "Goa", "India");
        // The Eiffel Tower, and Sacré-Cœur, which is nearer to the middle of a suburb.
        is(place(48.8584, 2.2945), "Paris", "Ile-de-France", "France");
        is(place(48.8867, 2.3431), "Paris", "Ile-de-France", "France");
        assert_eq!(place(-33.8568, 151.2153).0, "Sydney");
        assert_eq!(place(37.8199, -122.4783).2, "United States");
    }

    #[test]
    fn nowhere_has_no_name() {
        assert_eq!(nearest(0.0, 0.0), None);
        assert_eq!(nearest(30.0, -45.0), None, "the middle of the Atlantic");
        assert_eq!(nearest(f64::NAN, 1.0), None);
        assert_eq!(nearest(91.0, 1.0), None);
    }
}
