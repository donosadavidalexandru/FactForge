//! Country outlines (Natural Earth 1:50m, public domain) and a simple
//! equal-scale projection in kilometres.
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
pub struct Country {
    pub iso: String,
    #[serde(default)]
    pub iso3: Option<String>,
    pub name: String,
    #[serde(default)]
    pub admin: Option<String>,
    pub polys: Vec<Vec<[f64; 2]>>,
}

static DATA: OnceLock<Vec<Country>> = OnceLock::new();

pub fn countries() -> &'static [Country] {
    DATA.get_or_init(|| serde_json::from_str(include_str!("../assets/countries.json")).expect("countries.json"))
}

pub fn find(code: &str) -> Option<&'static Country> {
    let c = code.trim();
    let up = c.to_uppercase();
    countries().iter().find(|k| k.iso == up).or_else(|| {
        countries().iter().find(|k| {
            k.iso3.as_deref() == Some(up.as_str())
                || k.name.eq_ignore_ascii_case(c)
                || k.admin.as_deref().map(|a| a.eq_ignore_ascii_case(c)).unwrap_or(false)
        })
    })
}

pub const KM_PER_DEG_LAT: f64 = 110.57;

/// Equirectangular projection in km around a reference latitude.
#[derive(Clone, Copy, Debug)]
pub struct Proj {
    pub kx: f64,
}

impl Proj {
    pub fn new(lat0: f64) -> Proj {
        Proj { kx: 111.32 * lat0.to_radians().cos() }
    }
    pub fn p(&self, lon: f64, lat: f64) -> (f64, f64) {
        (lon * self.kx, -lat * KM_PER_DEG_LAT)
    }
}

impl Country {
    /// Polygons with antimeridian-crossing parts shifted so the country is contiguous.
    pub fn rings(&self) -> Vec<Vec<[f64; 2]>> {
        let (mut minx, mut maxx) = (f64::MAX, f64::MIN);
        for p in &self.polys {
            for q in p {
                minx = minx.min(q[0]);
                maxx = maxx.max(q[0]);
            }
        }
        if maxx - minx > 180.0 {
            self.polys
                .iter()
                .map(|p| p.iter().map(|q| if q[0] < 0.0 { [q[0] + 360.0, q[1]] } else { *q }).collect())
                .collect()
        } else {
            self.polys.clone()
        }
    }

    /// Bounding box in lon/lat of the rings: (min_lon, min_lat, max_lon, max_lat).
    /// Small far-away islands are ignored so the focus stays on the main land.
    pub fn bbox(&self) -> (f64, f64, f64, f64) {
        let rings = self.rings();
        let main_len = rings.iter().map(|r| r.len()).max().unwrap_or(0);
        let (mut a, mut b, mut c, mut d) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for r in rings.iter().filter(|r| r.len() * 12 >= main_len) {
            for q in r {
                a = a.min(q[0]);
                b = b.min(q[1]);
                c = c.max(q[0]);
                d = d.max(q[1]);
            }
        }
        (a, b, c, d)
    }

    pub fn center(&self) -> (f64, f64) {
        let (a, b, c, d) = self.bbox();
        ((a + c) / 2.0, (b + d) / 2.0)
    }
}
