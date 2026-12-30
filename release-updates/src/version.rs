use std::{cmp::Ordering, fmt};

/// Numbers with dots between: 1.10 comes after 1.9, and 1.4 is 1.4.0.
#[derive(Clone, Debug)]
pub struct Version {
    text: String,
    parts: Vec<u32>,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let parts = text
            .split('.')
            .map(|part| {
                part.bytes()
                    .all(|b| b.is_ascii_digit())
                    .then(|| part.parse().ok())
                    .flatten()
            })
            .collect::<Option<_>>()?;
        Some(Self {
            text: text.into(),
            parts,
        })
    }

    /// The version a release's tag, `release-1.4.0`, names.
    pub(crate) fn of_tag(tag: &str) -> Option<Self> {
        Self::parse(tag.strip_prefix("release-")?)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let part = |v: &Self, at| v.parts.get(at).copied().unwrap_or(0);
        (0..self.parts.len().max(other.parts.len()))
            .map(|at| part(self, at).cmp(&part(other, at)))
            .find(|o| o.is_ne())
            .unwrap_or(Ordering::Equal)
    }
}
impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for Version {}
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[test]
fn versions_compare_as_numbers() {
    let v = |text| Version::parse(text).unwrap();
    assert!(v("1.10") > v("1.9"));
    assert_eq!(v("1.4"), v("1.4.0"));
    for bad in ["", "1.", "1..2", "1.2-beta", "v1", "+1", "99999999999"] {
        assert!(Version::parse(bad).is_none(), "{bad}");
    }
    assert_eq!(Version::of_tag("release-1.2.0"), Some(v("1.2.0")));
    assert!(Version::of_tag("v1.2.0").is_none());
}
