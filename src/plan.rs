//! The video plan Claude writes: the verified fact, the script split into
//! segments, and one scene per segment from a small, fixed vocabulary.
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Plan {
    pub title: String,
    pub fact: String,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub hashtags: Vec<String>,
    pub segments: Vec<Segment>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Source {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Segment {
    /// Exactly what the voice says (numbers written out in words).
    pub say: String,
    /// On-screen caption (digits allowed). Defaults to `say`.
    #[serde(default)]
    pub show: String,
    #[serde(default)]
    pub scene: Scene,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CompareItem {
    pub label: String,
    pub value: f64,
    #[serde(default)]
    pub suffix: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Scene {
    /// Map focused on a country (ISO alpha-2 code), highlighted.
    Map {
        country: String,
        #[serde(default)]
        label: String,
    },
    /// Map focused on a country with a pin at lat/lon.
    Pin {
        country: String,
        lat: f64,
        lon: f64,
        #[serde(default)]
        label: String,
    },
    /// Big animated number, drawn over the previous scene.
    Number {
        value: f64,
        #[serde(default)]
        prefix: String,
        #[serde(default)]
        suffix: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        approx: bool,
    },
    /// Two to four values as growing bars.
    Compare { items: Vec<CompareItem> },
    /// True-scale size comparison: a country with another country or a circle on top.
    Overlay {
        country: String,
        #[serde(default)]
        other_country: String,
        #[serde(default)]
        circle_km: f64,
        #[serde(default)]
        circle_label: String,
    },
    /// A short statement card.
    Text { text: String },
    /// Closing "follow" card.
    Outro,
    /// Keep showing the previous scene.
    #[default]
    #[serde(other)]
    Keep,
}

impl Plan {
    pub fn parse_from_text(text: &str) -> Result<Plan> {
        let json = extract_json(text).ok_or_else(|| anyhow!("no JSON object found in Claude's reply"))?;
        let mut plan: Plan = serde_json::from_str(json)?;
        plan.normalise()?;
        Ok(plan)
    }

    fn normalise(&mut self) -> Result<()> {
        if self.segments.is_empty() {
            bail!("plan has no segments");
        }
        for s in &mut self.segments {
            s.say = s.say.trim().to_string();
            if s.show.trim().is_empty() {
                s.show = s.say.clone();
            }
            s.show = s.show.to_uppercase();
        }
        self.segments.retain(|s| !s.say.is_empty());
        Ok(())
    }

    /// Caption + hashtags as they will be posted.
    pub fn post_text(&self) -> String {
        let tags: Vec<String> = self
            .hashtags
            .iter()
            .map(|h| if h.starts_with('#') { h.clone() } else { format!("#{h}") })
            .collect();
        format!("{}\n\n{}", self.caption.trim(), tags.join(" ")).trim().to_string()
    }

    pub fn countries(&self) -> Vec<String> {
        let mut v = Vec::new();
        for s in &self.segments {
            match &s.scene {
                Scene::Map { country, .. } | Scene::Pin { country, .. } => v.push(country.clone()),
                Scene::Overlay { country, other_country, .. } => {
                    v.push(country.clone());
                    if !other_country.is_empty() {
                        v.push(other_country.clone());
                    }
                }
                _ => {}
            }
        }
        v
    }
}

/// Find the outermost JSON object in a reply (tolerates ```json fences and prose).
pub fn extract_json(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let bytes = text.as_bytes();
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[start..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_fenced_json() {
        let t = "Here:\n```json\n{\"title\":\"T\",\"fact\":\"F\",\"segments\":[{\"say\":\"Hi {there}\",\"scene\":{\"type\":\"text\",\"text\":\"x\"}},{\"say\":\"b\",\"scene\":{\"type\":\"weird\"}}]}\n```";
        let p = Plan::parse_from_text(t).unwrap();
        assert_eq!(p.segments.len(), 2);
        assert!(matches!(p.segments[1].scene, Scene::Keep));
        assert_eq!(p.segments[0].show, "HI {THERE}");
    }
}
