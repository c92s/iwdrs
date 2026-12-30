use std::fmt::Display;

use strum::EnumString;

#[derive(Debug, Clone, Copy, PartialEq, EnumString)]
#[strum(ascii_case_insensitive)]
pub enum Mode {
    Station,
    Ap,
}

impl Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Mode::Ap => write!(f, "ap"),
            Mode::Station => write!(f, "station"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case("station", Mode::Station)]
    #[case("ap", Mode::Ap)]
    #[case("AP", Mode::Ap)]
    fn mode_from_str(#[case] value: &str, #[case] expected: Mode) {
        assert_eq!(Mode::from_str(value).unwrap(), expected);
    }

    #[rstest]
    #[case(Mode::Station, "station")]
    #[case(Mode::Ap, "ap")]
    fn mode_display(#[case] mode: Mode, #[case] expected: &str) {
        assert_eq!(mode.to_string(), expected);
    }

    #[test]
    fn mode_from_invalid_str() {
        assert!(Mode::from_str("ad-hoc").is_err());
    }
}
