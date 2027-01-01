use serde::Deserialize;

/// Model-year filter with the same meaning as the source: `from` < `to` is a closed range,
/// `from` > `to` means "up to `to`, or from `from` on", and `years` adds single years.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct YearFilter {
    pub from: Option<i32>,
    pub to: Option<i32>,
    pub years: Vec<i32>,
}

impl YearFilter {
    pub fn matches(&self, year: i32) -> bool {
        let span = match (self.from, self.to) {
            (Some(f), Some(t)) if f <= t => (f..=t).contains(&year),
            (Some(f), Some(t)) => year >= f || year <= t,
            (Some(f), None) => year >= f,
            (None, Some(t)) => year <= t,
            (None, None) => false,
        };
        span || self.years.contains(&year)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_and_gaps() {
        let parse = |s: &str| serde_json::from_str::<YearFilter>(s).unwrap();
        let gap = parse(r#"{"from":2026,"to":2020,"years":[2024]}"#);
        assert_eq!([2019, 2022, 2024, 2026].map(|y| gap.matches(y)), [true, false, true, true]);
        let closed = parse(r#"{"from":2021,"to":2024}"#);
        assert_eq!([2020, 2021, 2024, 2025].map(|y| closed.matches(y)), [false, true, true, false]);
        assert!(parse(r#"{"to":2017}"#).matches(2017) && !parse(r#"{"to":2017}"#).matches(2018));
        assert!(!YearFilter::default().matches(2020));
    }
}
